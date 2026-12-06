//! Writing the files of a tar stream that a container sent, below one local folder.
//!
//! The stream is untrusted. A file is written only when its path stays below the chosen folder
//! and below the name that was asked for, through folders that are real folders (never links).
//! Links, devices, sockets and sparse files are not written; they are listed. The archive's
//! owners and modes are ignored. A file is written beside its destination under a temporary name
//! and moved into place when it is complete, so a dropped connection leaves nothing half written.

use std::cell::Cell;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;
use tar::{Archive, Entry, EntryType};

/// The longest file name record accepted. Longer is not a name (Linux paths end at 4096 bytes).
const MAX_NAME: u64 = 16 * 1024;
/// How many skipped entries are listed by name; the rest are only counted.
const MAX_SKIPPED: usize = 200;

/// An entry that was not written, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// Its path in the archive, made safe to show.
    pub path: String,
    /// Why, in words for the user.
    pub why: String,
}

/// A file that is already on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    /// The local file.
    pub path: PathBuf,
    /// Its size in bytes.
    pub here: u64,
    /// When it changed, where the system says.
    pub changed: Option<SystemTime>,
    /// The size of the pod's file in bytes.
    pub there: u64,
}

/// What to do about a [`Clash`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClashAnswer {
    /// Write the pod's file beside it, with a number in its name.
    KeepBoth,
    /// Leave the local file alone.
    Skip,
    /// Replace the local file.
    Replace,
}

/// Who is told about the copy, and asked.
pub(super) trait Progress {
    /// A file is being written.
    fn file(&mut self, path: &str);
    /// This many more bytes were written.
    fn bytes(&mut self, count: u64);
    /// A file is complete.
    fn done(&mut self);
    /// An entry was not written.
    fn skipped(&mut self, skipped: Option<Skipped>);
    /// A local file is in the way. `None` stops the copy.
    fn ask(&mut self, clash: Clash) -> Option<ClashAnswer>;
    /// Whether the user stopped the copy.
    fn stopped(&self) -> bool;
}

/// Why the extraction ended before the archive did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Broken {
    /// The stream ended before the archive did, inside this file (which was removed) if it names
    /// one.
    Cut { file: Option<String> },
    /// This computer could not write.
    Local(String),
    /// What arrived is not a tar archive this can read.
    NotTar(String),
    /// The user stopped it.
    Stopped,
}

/// A path from the archive for the screen: control characters out, length bounded.
fn shown(raw: &[u8]) -> String {
    let text: String = String::from_utf8_lossy(raw)
        .chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .take(300)
        .collect();
    text.trim_start_matches("./").to_owned()
}

/// The archive path as steps below the chosen folder, or why it may not be written.
fn safe_steps(raw: &[u8], asked: &str) -> Result<Vec<String>, &'static str> {
    const OUTSIDE: &str = "points outside the folder you chose";
    let text = std::str::from_utf8(raw).map_err(|_| "has a name that is not text")?;
    if text.contains('\0') {
        return Err("has a name this computer cannot store");
    }
    let mut steps = Vec::new();
    for part in Path::new(text).components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) => {
                let name = name.to_str().ok_or("has a name that is not text")?;
                if cfg!(windows) && name.contains([':', '\\', '<', '>', '|', '?', '*', '"']) {
                    return Err("has a name this computer cannot store");
                }
                steps.push(name.to_owned());
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(OUTSIDE);
            }
        }
    }
    match steps.first() {
        Some(first) if first == asked => Ok(steps),
        Some(_) => Err("was not asked for"),
        None => Err(OUTSIDE),
    }
}

/// Reads a name record whole, refusing one longer than [`MAX_NAME`].
fn name_record<R: Read>(entry: &mut Entry<'_, R>) -> Result<Vec<u8>, Broken> {
    let size = entry.header().entry_size().unwrap_or(u64::MAX);
    if size > MAX_NAME {
        return Err(Broken::NotTar("a file name in it is too long".to_owned()));
    }
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|e| Broken::NotTar(e.to_string()))?;
    Ok(bytes)
}

/// The path in a pax header, if it sets one. A pax size means the entry is larger than its own
/// header says, which this does not read.
fn pax_path(bytes: &[u8]) -> Result<Option<Vec<u8>>, Broken> {
    let mut path = None;
    for record in tar::PaxExtensions::new(bytes) {
        let record = record.map_err(|e| Broken::NotTar(e.to_string()))?;
        match record.key_bytes() {
            b"path" => path = Some(record.value_bytes().to_vec()),
            b"size" => {
                return Err(Broken::NotTar(
                    "it holds a file too large for this copy (over 8 GiB)".to_owned(),
                ));
            }
            _ => {}
        }
    }
    Ok(path)
}

/// Writes the archive's files below `into`, which must be a folder. Only paths below `asked` are
/// written.
pub(super) fn extract<R: Read>(
    from: R,
    into: &Path,
    asked: &str,
    progress: &mut dyn Progress,
) -> Result<(), Broken> {
    let mut writer = Writer {
        into,
        asked,
        listed: 0,
        temp: 0,
    };
    let over = Cell::new(false);
    let mut archive = Archive::new(Watched { from, over: &over });
    // An error after the stream's end is the end; before it, the archive's own.
    let bad = |why: String| {
        if over.get() {
            Broken::Cut { file: None }
        } else {
            Broken::NotTar(why)
        }
    };
    let entries = archive.entries().map_err(|e| bad(e.to_string()))?.raw(true);
    let mut long_name: Option<Vec<u8>> = None;
    for entry in entries {
        if progress.stopped() {
            return Err(Broken::Stopped);
        }
        let mut entry = entry.map_err(|e| bad(e.to_string()))?;
        let kind = entry.header().entry_type();
        if kind.is_gnu_longname() {
            let mut name = name_record(&mut entry)?;
            while name.last() == Some(&0) {
                name.pop();
            }
            long_name = Some(name);
        } else if kind.is_pax_local_extensions() {
            let bytes = name_record(&mut entry)?;
            if let Some(path) = pax_path(&bytes)? {
                long_name = Some(path);
            }
        } else if !kind.is_gnu_longlink() && !kind.is_pax_global_extensions() {
            let path = long_name
                .take()
                .unwrap_or_else(|| entry.path_bytes().into_owned());
            writer.entry(kind, &path, &mut entry, progress)?;
        }
    }
    Ok(())
}

/// Remembers whether the stream reached its end.
struct Watched<'a, R> {
    from: R,
    over: &'a Cell<bool>,
}

impl<R: Read> Read for Watched<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.from.read(buf)?;
        if n == 0 && !buf.is_empty() {
            self.over.set(true);
        }
        Ok(n)
    }
}

struct Writer<'a> {
    into: &'a Path,
    asked: &'a str,
    listed: usize,
    temp: u64,
}

fn local(path: &Path, error: &io::Error) -> Broken {
    Broken::Local(format!("{}: {error}", path.display()))
}

impl Writer<'_> {
    fn skip(&mut self, path: &[u8], why: &str, progress: &mut dyn Progress) {
        self.listed = self.listed.saturating_add(1);
        progress.skipped((self.listed <= MAX_SKIPPED).then(|| Skipped {
            path: shown(path),
            why: why.to_owned(),
        }));
    }

    fn entry<R: Read>(
        &mut self,
        kind: EntryType,
        path: &[u8],
        entry: &mut Entry<'_, R>,
        progress: &mut dyn Progress,
    ) -> Result<(), Broken> {
        let steps = match safe_steps(path, self.asked) {
            Ok(steps) => steps,
            Err(why) => {
                self.skip(path, why, progress);
                return Ok(());
            }
        };
        if kind.is_symlink() || kind.is_hard_link() {
            self.skip(path, "a link; links are not copied", progress);
        } else if kind.is_dir() {
            if !self.folders(&steps)? {
                self.skip(path, "a link or a file is in the way", progress);
            }
        } else if kind.is_file() || kind.is_contiguous() {
            let Some((name, parents)) = steps.split_last() else {
                return Ok(());
            };
            if self.folders(parents)? {
                let folder = parents
                    .iter()
                    .fold(self.into.to_owned(), |at, s| at.join(s));
                self.file(path, &folder, name, entry, progress)?;
            } else {
                self.skip(path, "a link or a file is in the way", progress);
            }
        } else if kind.is_gnu_sparse() {
            self.skip(path, "a sparse file; these are not copied", progress);
        } else {
            self.skip(path, "not a file or folder", progress);
        }
        Ok(())
    }

    /// Makes the folders below `into`, one step at a time. `false` when a step exists and is not
    /// a real folder: a link is never followed.
    fn folders(&self, steps: &[String]) -> Result<bool, Broken> {
        let mut at = self.into.to_owned();
        for step in steps {
            at.push(step);
            match fs::symlink_metadata(&at) {
                Ok(found) if found.is_dir() => {}
                Ok(_) => return Ok(false),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    fs::create_dir(&at).map_err(|e| local(&at, &e))?;
                }
                Err(e) => return Err(local(&at, &e)),
            }
        }
        Ok(true)
    }

    fn file<R: Read>(
        &mut self,
        path: &[u8],
        folder: &Path,
        name: &str,
        entry: &mut Entry<'_, R>,
        progress: &mut dyn Progress,
    ) -> Result<(), Broken> {
        let size = entry
            .header()
            .entry_size()
            .map_err(|e| Broken::NotTar(e.to_string()))?;
        let mut to = folder.join(name);
        let mut replace = false;
        match fs::symlink_metadata(&to) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(local(&to, &e)),
            Ok(found) if found.is_file() => {
                let answer = progress.ask(Clash {
                    path: to.clone(),
                    here: found.len(),
                    changed: found.modified().ok(),
                    there: size,
                });
                match answer.ok_or(Broken::Stopped)? {
                    ClashAnswer::Replace => replace = true,
                    ClashAnswer::KeepBoth => to = free_name(folder, name)?,
                    ClashAnswer::Skip => {
                        self.skip(path, "already on this computer", progress);
                        return Ok(());
                    }
                }
            }
            Ok(_) => {
                self.skip(path, "a link or a folder is in the way", progress);
                return Ok(());
            }
        }
        progress.file(&shown(path));
        let (temp, mut out) = self.temp_file(folder)?;
        let written = copy_bytes(entry, &mut out, size, progress);
        drop(out);
        let result = written.and_then(|()| put_in_place(&temp, &to, replace));
        if result.is_err() {
            // Best effort: the error below is what the user needs to know.
            let _gone = fs::remove_file(&temp);
        }
        match result {
            Ok(()) => {
                progress.done();
                Ok(())
            }
            Err(Failed::Cut) => Err(Broken::Cut {
                file: Some(shown(path)),
            }),
            Err(Failed::Stopped) => Err(Broken::Stopped),
            Err(Failed::Io(e)) => Err(local(&to, &e)),
        }
    }

    /// A new file beside the destination that nothing else has open.
    fn temp_file(&mut self, folder: &Path) -> Result<(PathBuf, File), Broken> {
        loop {
            self.temp = self.temp.saturating_add(1);
            let path = folder.join(format!(
                ".kubecortex-copy-{}-{}",
                std::process::id(),
                self.temp
            ));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((path, file)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(local(&path, &e)),
            }
        }
    }
}

enum Failed {
    Cut,
    Stopped,
    Io(io::Error),
}

fn copy_bytes(
    from: &mut dyn Read,
    to: &mut dyn Write,
    size: u64,
    progress: &mut dyn Progress,
) -> Result<(), Failed> {
    let mut buf = vec![0_u8; super::pipe::CHUNK];
    let mut left = size;
    while left > 0 {
        if progress.stopped() {
            return Err(Failed::Stopped);
        }
        // A read error is the stream's: the local write below has its own.
        let n = from.read(&mut buf).map_err(|_| Failed::Cut)?;
        if n == 0 {
            return Err(if progress.stopped() {
                Failed::Stopped
            } else {
                Failed::Cut
            });
        }
        to.write_all(buf.get(..n).unwrap_or_default())
            .map_err(Failed::Io)?;
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        left = left.saturating_sub(n);
        progress.bytes(n);
    }
    to.flush().map_err(Failed::Io)
}

/// Moves a complete file to its name. A name that must be free is taken first with `create_new`,
/// so a file that appeared meanwhile is never replaced.
fn put_in_place(temp: &Path, to: &Path, replace: bool) -> Result<(), Failed> {
    if !replace {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)
            .map_err(Failed::Io)?;
    }
    let moved = fs::rename(temp, to);
    if moved.is_err() && !replace {
        // The empty file that kept the name free.
        let _gone = fs::remove_file(to);
    }
    moved.map_err(Failed::Io)
}

/// `name (1).ext`, with the first number that is free.
fn free_name(folder: &Path, name: &str) -> Result<PathBuf, Broken> {
    let (stem, end) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        Some(_) | None => (name, String::new()),
    };
    for n in 1_u32..10_000 {
        let path = folder.join(format!("{stem} ({n}){end}"));
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(path),
            Err(e) => return Err(local(&path, &e)),
            Ok(_) => {}
        }
    }
    Err(Broken::Local(format!("{name}: no free name is left")))
}

#[cfg(test)]
mod tests;
