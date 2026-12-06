//! Copying into a container: what would be sent, found before the confirmation, and the sending.

use super::download::{complaints, read_errors};
use super::pipe::{CHUNKS, ChunkWriter};
use crate::ops::{ExecEnd, ExecPipe};
use crate::terminal::{ExecFailure, classify};
use kubecortex_core::{ActionOutcome, ObjectRef};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

/// The most files one copy sends.
const MAX_FILES: usize = 100_000;
/// `tar` reads a pipe in records of this size and waits for a whole one.
const RECORD: u64 = 10_240;
/// How long to wait for `tar` to finish writing after everything was sent.
const END_WAIT: Duration = Duration::from_mins(2);

/// What to copy into a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadRequest {
    /// The pod.
    pub pod: ObjectRef,
    /// The container to run `tar` in.
    pub container: String,
    /// The file or folder on this computer.
    pub from: PathBuf,
    /// The folder in the container it goes into, as a full path. It must exist.
    pub into: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Item {
    path: PathBuf,
    name: String,
    /// `None` for a folder.
    size: Option<u64>,
}

/// A request and the files it was found to mean.
#[derive(Debug)]
pub(crate) struct Upload {
    pub(crate) request: UploadRequest,
    /// The pod's uid when the plan was made: the copy goes to this pod or to none.
    pub(crate) uid: String,
    pub(crate) found: Found,
}

/// What a local path holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Found {
    items: Vec<Item>,
    /// How many files.
    pub(crate) files: u64,
    /// Their size in bytes.
    pub(crate) bytes: u64,
    /// Links and special files, which are not sent.
    pub(crate) left_out: u64,
}

/// `48 KiB`, `12.4 MiB`: rounded down to a tenth, with integers (rule A8).
pub fn size_words(bytes: u64) -> String {
    let units = [("GiB", 1_u64 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)];
    for (unit, one) in units {
        if bytes >= one {
            let tenths = u128::from(bytes) * 10 / u128::from(one);
            return match tenths % 10 {
                0 => format!("{} {unit}", tenths / 10),
                t => format!("{}.{t} {unit}", tenths / 10),
            };
        }
    }
    format!("{bytes} bytes")
}

/// Lists what is at `from`, without following links. Blocking.
pub(crate) fn scan(from: &Path) -> Result<Found, String> {
    let name = from
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Choose a file or folder by its name".to_owned())?;
    let mut found = Found::default();
    let mut open = vec![(from.to_owned(), name.to_owned())];
    while let Some((path, name)) = open.pop() {
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if found.items.len() >= MAX_FILES {
            return Err(format!("That is more than {MAX_FILES} files"));
        }
        if meta.is_file() {
            found.files = found.files.saturating_add(1);
            found.bytes = found.bytes.saturating_add(meta.len());
            let size = Some(meta.len());
            found.items.push(Item { path, name, size });
        } else if meta.is_dir() {
            let entries = fs::read_dir(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            for entry in entries {
                let entry = entry.map_err(|e| format!("{}: {e}", path.display()))?;
                match entry.file_name().to_str() {
                    Some(child) => open.push((entry.path(), format!("{name}/{child}"))),
                    None => found.left_out = found.left_out.saturating_add(1),
                }
            }
            let size = None;
            found.items.push(Item { path, name, size });
        } else {
            found.left_out = found.left_out.saturating_add(1);
        }
    }
    // Deterministic (rule A7), and a folder comes before what is in it.
    found.items.sort_by(|a, b| a.name.cmp(&b.name));
    if found.files == 0 && found.left_out > 0 && found.items.is_empty() {
        return Err("That is a link or a special file; only files and folders are copied".into());
    }
    Ok(found)
}

struct Counted<W> {
    to: W,
    sent: u64,
}

impl<W: Write> Write for Counted<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.to.write(buf)?;
        self.sent = self
            .sent
            .saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

/// Writes the archive. A file that no longer has the size that was shown stops the copy: the
/// user confirmed something else.
fn pack(found: &Found, to: impl Write) -> io::Result<()> {
    let changed = |item: &Item| {
        io::Error::other(format!(
            "{} changed after it was shown",
            item.path.display()
        ))
    };
    let mut builder = tar::Builder::new(Counted { to, sent: 0 });
    for item in &found.items {
        let mut header = tar::Header::new_gnu();
        match item.size {
            None => {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_mode(0o755);
                header.set_size(0);
                builder.append_data(&mut header, &item.name, io::empty())?;
            }
            Some(size) => {
                let file = File::open(&item.path)?;
                let meta = file.metadata()?;
                if !meta.is_file() || meta.len() != size {
                    return Err(changed(item));
                }
                header.set_mode(mode_of(&meta));
                header.set_size(size);
                let mut exact = Exact { file, left: size };
                builder.append_data(&mut header, &item.name, &mut exact)?;
            }
        }
    }
    let mut to = builder.into_inner()?;
    let over = to.sent % RECORD;
    if over > 0 {
        let pad = usize::try_from(RECORD.saturating_sub(over)).unwrap_or(0);
        to.write_all(&vec![0_u8; pad])?;
    }
    to.flush()
}

/// A file that must give exactly the bytes its header promised.
struct Exact {
    file: File,
    left: u64,
}

impl Read for Exact {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Ok(0);
        }
        let n = (&mut self.file).take(self.left).read(buf)?;
        if n == 0 {
            return Err(io::Error::other(
                "a file became shorter while it was copied",
            ));
        }
        self.left = self
            .left
            .saturating_sub(u64::try_from(n).unwrap_or(u64::MAX));
        Ok(n)
    }
}

#[cfg(unix)]
fn mode_of(meta: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    // Readable and, where it was, executable. Never set-user-id or sticky.
    if meta.permissions().mode() & 0o100 == 0 {
        0o644
    } else {
        0o755
    }
}

#[cfg(not(unix))]
fn mode_of(_meta: &fs::Metadata) -> u32 {
    0o644
}

/// Sends the files through a running `tar -x`.
pub(crate) async fn send(upload: Upload, pipe: ExecPipe) -> ActionOutcome {
    let Upload { request, found, .. } = upload;
    let fail =
        |message: String| ActionOutcome::Failed(crate::unscripted_error(&request.pod, &message));
    let ExecPipe {
        mut stdout,
        stderr,
        stdin,
        end,
        guard,
    } = pipe;
    let Some(mut stdin) = stdin else {
        return fail("the container gave no input stream, so nothing was copied".to_owned());
    };
    let (files, bytes) = (found.files, found.bytes);
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(CHUNKS);
    let packing = tokio::task::spawn_blocking(move || pack(&found, ChunkWriter::new(tx)));
    let input = async move {
        while let Some(chunk) = rx.recv().await {
            if stdin.write_all(&chunk).await.is_err() {
                break;
            }
        }
        // Dropping the receiver fails the packer's next write, so it never waits for nobody.
        drop(rx);
        let written = packing
            .await
            .unwrap_or_else(|e| Err(io::Error::other(e.to_string())));
        if written.is_ok() {
            let _closed = stdin.shutdown().await;
        }
        drop(stdin);
        written
    };
    let quiet = async move {
        let mut buf = [0_u8; 1024];
        while matches!(stdout.read(&mut buf).await, Ok(n) if n > 0) {}
    };
    let (written, rest) = {
        let outputs = async { tokio::join!(quiet, read_errors(stderr)).1 };
        tokio::pin!(outputs);
        tokio::pin!(input);
        tokio::select! {
            written = &mut input => {
                let rest = match &written {
                    Ok(()) => tokio::time::timeout(END_WAIT, outputs).await.unwrap_or_default(),
                    Err(_) => String::new(),
                };
                (written, rest)
            }
            // The command is over before everything was sent: its status says why. Dropping
            // `input` also stops the reading of local files.
            errors = &mut outputs => (Err(io::Error::from(io::ErrorKind::BrokenPipe)), errors),
        }
    };
    let local = written
        .err()
        .filter(|e| e.kind() != io::ErrorKind::BrokenPipe);
    if let Some(error) = local {
        drop(guard);
        return fail(format!(
            "The copy stopped: {error}. What was already sent may be in the container."
        ));
    }
    let end = tokio::time::timeout(END_WAIT, end)
        .await
        .unwrap_or(ExecEnd::Lost);
    drop(guard);
    outcome(&request, end, &rest, files, bytes)
}

fn outcome(
    request: &UploadRequest,
    end: ExecEnd,
    stderr: &str,
    files: u64,
    bytes: u64,
) -> ActionOutcome {
    let fail =
        |message: String| ActionOutcome::Failed(crate::unscripted_error(&request.pod, &message));
    match end {
        ExecEnd::Exited(0) => ActionOutcome::Done {
            summary: format!(
                "Copied {} into {} in {}",
                amount(files, bytes),
                request.into,
                request.container
            ),
        },
        ExecEnd::Exited(code) => {
            let mut said = complaints(stderr);
            if said.is_empty() {
                said.push(format!("tar ended with code {code}"));
            }
            fail(format!(
                "tar could not write everything: {}. Some files may be in the container.",
                said.join("; ")
            ))
        }
        ExecEnd::NotStarted(message)
            if classify("tar", &message) == ExecFailure::ExecutableNotFound =>
        {
            fail(super::NO_TAR.to_owned())
        }
        ExecEnd::NotStarted(message) => fail(message),
        ExecEnd::Lost => fail(
            "The connection dropped before the container said it was done. Some files may be in \
             the container, and one may be incomplete."
                .to_owned(),
        ),
    }
}

/// `1 file, 48 KiB`.
pub(crate) fn amount(files: u64, bytes: u64) -> String {
    let noun = if files == 1 { "file" } else { "files" };
    format!("{files} {noun}, {}", size_words(bytes))
}

#[cfg(test)]
mod tests;
