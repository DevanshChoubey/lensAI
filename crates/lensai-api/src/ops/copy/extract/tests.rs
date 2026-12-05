//! provenance: derived from the approved Wave 24 mock (rows F1, F2) and the task's rule that a
//! copy is safe against path traversal and links. The archives are built byte by byte after the
//! ustar layout (POSIX pax, "ustar Interchange Format"), since `tar::Builder` refuses the paths a
//! hostile container would send.
use super::*;
use std::collections::VecDeque;
use tempfile::TempDir;

/// One entry, with the name written as it is.
fn entry(kind: EntryType, name: &str, data: &[u8], link: &str) -> Vec<u8> {
    let mut header = tar::Header::new_ustar();
    let old = header.as_old_mut();
    for (to, from) in old.name.iter_mut().zip(name.bytes()) {
        *to = from;
    }
    for (to, from) in old.linkname.iter_mut().zip(link.bytes()) {
        *to = from;
    }
    header.set_entry_type(kind);
    header.set_mode(0o4777);
    header.set_size(u64::try_from(data.len()).unwrap());
    header.set_cksum();
    let mut out = header.as_bytes().to_vec();
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(512), 0);
    out
}

fn file(name: &str, data: &str) -> Vec<u8> {
    entry(EntryType::Regular, name, data.as_bytes(), "")
}

fn link(name: &str, to: &str) -> Vec<u8> {
    entry(EntryType::Symlink, name, b"", to)
}

fn archive(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut all = entries.concat();
    all.extend([0; 1024]);
    all
}

#[derive(Default)]
struct Log {
    answers: VecDeque<Option<ClashAnswer>>,
    asked: Vec<Clash>,
    skipped: Vec<(String, String)>,
    count: u64,
    files: u64,
    stop: bool,
}

impl Progress for Log {
    fn file(&mut self, _path: &str) {}
    fn bytes(&mut self, _count: u64) {}
    fn done(&mut self) {
        self.files += 1;
    }
    fn skipped(&mut self, skipped: Option<Skipped>) {
        self.count += 1;
        self.skipped.extend(skipped.map(|s| (s.path, s.why)));
    }
    fn ask(&mut self, clash: Clash) -> Option<ClashAnswer> {
        self.asked.push(clash);
        self.answers.pop_front().flatten()
    }
    fn stopped(&self) -> bool {
        self.stop
    }
}

struct Copy {
    root: TempDir,
    log: Log,
}

impl Copy {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        fs::create_dir(root.path().join("into")).unwrap();
        Self {
            root,
            log: Log::default(),
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.path().join("into").join(path)
    }

    fn run(&mut self, bytes: &[u8]) -> Result<(), Broken> {
        let into = self.root.path().join("into");
        extract(bytes, &into, "logs", &mut self.log)
    }

    /// Every path below the test's own folder, so nothing can appear beside `into` unseen.
    fn everything(&self) -> Vec<String> {
        let mut open = vec![self.root.path().to_owned()];
        let mut all = Vec::new();
        while let Some(folder) = open.pop() {
            for found in fs::read_dir(folder).unwrap() {
                let found = found.unwrap();
                let path = found.path();
                let short = path.strip_prefix(self.root.path()).unwrap();
                let short = short.to_str().unwrap();
                all.push(short.replace(std::path::MAIN_SEPARATOR, "/"));
                if found.file_type().unwrap().is_dir() {
                    open.push(path);
                }
            }
        }
        all.sort();
        all
    }
}

#[test]
fn files_and_folders_are_written_below_the_chosen_folder() {
    let mut copy = Copy::new();
    let bytes = archive(&[
        entry(EntryType::Directory, "./logs/", b"", ""),
        file("./logs/a.log", "one"),
        // No entry for the folder itself.
        file("./logs/deep/er/b.log", "two"),
    ]);
    copy.run(&bytes).unwrap();
    assert_eq!(fs::read_to_string(copy.at("logs/a.log")).unwrap(), "one");
    assert_eq!(
        fs::read_to_string(copy.at("logs/deep/er/b.log")).unwrap(),
        "two"
    );
    assert_eq!((copy.log.files, copy.log.count), (2, 0));
    assert_eq!(
        copy.everything(),
        [
            "into",
            "into/logs",
            "into/logs/a.log",
            "into/logs/deep",
            "into/logs/deep/er",
            "into/logs/deep/er/b.log"
        ]
    );
}

#[test]
fn nothing_is_written_outside_or_beside_what_was_asked_for() {
    let mut copy = Copy::new();
    let bytes = archive(&[
        file("../evil", "x"),
        file("./logs/../../evil", "x"),
        file("/evil", "x"),
        file("./.bashrc", "x"),
        file("logs2/a", "x"),
        file("", "x"),
        file("./logs/fine", "x"),
    ]);
    copy.run(&bytes).unwrap();
    assert_eq!(copy.everything(), ["into", "into/logs", "into/logs/fine"]);
    assert_eq!((copy.log.files, copy.log.count), (1, 6));
    let why: Vec<&str> = copy
        .log
        .skipped
        .iter()
        .map(|(_, why)| why.as_str())
        .collect();
    let outside = "points outside the folder you chose";
    assert_eq!(
        why,
        [
            outside,
            outside,
            outside,
            "was not asked for",
            "was not asked for",
            outside
        ]
    );
}

#[test]
fn a_link_is_never_made_and_never_followed() {
    let mut copy = Copy::new();
    let bytes = archive(&[
        link("./logs/out", "/etc"),
        // With the link in place this would land in /etc.
        file("./logs/out/passwd", "x"),
        entry(EntryType::Link, "./logs/hard", b"", "/etc/passwd"),
        entry(EntryType::Fifo, "./logs/pipe", b"", ""),
        entry(EntryType::Char, "./logs/null", b"", ""),
        entry(EntryType::Block, "./logs/disk", b"", ""),
    ]);
    copy.run(&bytes).unwrap();
    assert_eq!(
        copy.everything(),
        ["into", "into/logs", "into/logs/out", "into/logs/out/passwd"]
    );
    assert!(fs::symlink_metadata(copy.at("logs/out")).unwrap().is_dir());
    assert_eq!(copy.log.count, 5);
}

#[cfg(unix)]
#[test]
fn a_local_link_in_the_way_is_not_followed_either() {
    let mut copy = Copy::new();
    let outside = copy.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("kept"), "mine").unwrap();
    fs::create_dir(copy.at("logs")).unwrap();
    std::os::unix::fs::symlink(&outside, copy.at("logs/dir")).unwrap();
    std::os::unix::fs::symlink(outside.join("kept"), copy.at("logs/file")).unwrap();
    let bytes = archive(&[file("./logs/dir/new", "x"), file("./logs/file", "x")]);
    copy.run(&bytes).unwrap();
    assert_eq!(fs::read_to_string(outside.join("kept")).unwrap(), "mine");
    assert!(!outside.join("new").exists());
    assert_eq!((copy.log.files, copy.log.count), (0, 2));
}

#[cfg(unix)]
#[test]
fn the_archives_modes_are_ignored() {
    use std::os::unix::fs::PermissionsExt;
    let mut copy = Copy::new();
    copy.run(&archive(&[file("./logs", "x")])).unwrap();
    // `entry` asks for set-user-id and write for everyone.
    let mode = fs::metadata(copy.at("logs")).unwrap().permissions().mode();
    assert_eq!(mode & 0o6111, 0, "{mode:o}");
}

#[test]
fn a_file_that_is_here_is_never_replaced_without_an_answer() {
    let mut copy = Copy::new();
    fs::create_dir(copy.at("logs")).unwrap();
    for name in ["keep.log", "skip.log", "replace.log", "last.log"] {
        fs::write(copy.at("logs").join(name), "mine").unwrap();
    }
    copy.log.answers = [
        Some(ClashAnswer::KeepBoth),
        Some(ClashAnswer::Skip),
        Some(ClashAnswer::Replace),
        None,
    ]
    .into();
    let bytes = archive(&[
        file("./logs/keep.log", "theirs"),
        file("./logs/skip.log", "theirs"),
        file("./logs/replace.log", "theirs"),
        file("./logs/last.log", "theirs"),
    ]);
    // No answer stops the copy.
    assert_eq!(copy.run(&bytes), Err(Broken::Stopped));
    let read = |name: &str| fs::read_to_string(copy.at("logs").join(name)).unwrap();
    assert_eq!(read("keep.log"), "mine");
    assert_eq!(read("keep (1).log"), "theirs");
    assert_eq!(read("skip.log"), "mine");
    assert_eq!(read("replace.log"), "theirs");
    assert_eq!(read("last.log"), "mine");
    assert_eq!((copy.log.asked[0].here, copy.log.asked[0].there), (4, 6));
}

#[test]
fn a_cut_stream_leaves_whole_files_only() {
    let whole = archive(&[file("./logs/a", "one"), file("./logs/b", &"x".repeat(2000))]);
    for (length, cut) in [
        // Inside the second file's data, then inside its header.
        (512 + 512 + 512 + 700, Some("logs/b".to_owned())),
        (512 + 512 + 100, None),
    ] {
        let mut copy = Copy::new();
        assert_eq!(copy.run(&whole[..length]), Err(Broken::Cut { file: cut }));
        assert_eq!(copy.everything(), ["into", "into/logs", "into/logs/a"]);
    }
}

#[test]
fn long_names_work_and_cannot_smuggle_a_path() {
    let long = format!("./logs/{}", "n".repeat(150));
    let gnu = |name: &str| entry(EntryType::GNULongName, "././@LongLink", name.as_bytes(), "");
    let record = |text: &str| {
        // A pax record counts its own length: two digits, a space and a newline.
        format!("{} {text}\n", text.len() + 4)
    };
    let pax = |text: &str| entry(EntryType::XHeader, "x", record(text).as_bytes(), "");
    let mut copy = Copy::new();
    let bytes = archive(&[
        gnu(&format!("{long}\0")),
        file("./logs/short", "gnu"),
        gnu("../../evil"),
        file("./logs/ok", "x"),
        pax("path=./logs/pax-name"),
        file("./logs/other", "pax"),
        pax("path=../../../evil"),
        file("./logs/ok", "x"),
    ]);
    copy.run(&bytes).unwrap();
    assert_eq!(fs::read_to_string(copy.at(&long)).unwrap(), "gnu");
    assert_eq!(fs::read_to_string(copy.at("logs/pax-name")).unwrap(), "pax");
    assert_eq!((copy.log.files, copy.log.count), (2, 2));
    // A name record is read whole, so its size is bounded.
    let huge = entry(EntryType::GNULongName, "x", &vec![b'n'; 20_000], "");
    assert!(matches!(
        Copy::new().run(&archive(&[huge])),
        Err(Broken::NotTar(_))
    ));
}

#[test]
fn what_is_not_tar_says_so() {
    let mut copy = Copy::new();
    let bytes = "permission denied\n".repeat(100);
    assert!(matches!(copy.run(bytes.as_bytes()), Err(Broken::NotTar(_))));
    assert_eq!(copy.everything(), ["into"]);
}

#[test]
fn a_name_is_safe_to_show_and_the_list_is_bounded() {
    let mut copy = Copy::new();
    let mut entries = vec![link("./logs/\u{1b}[31mred", "x")];
    entries.extend((0..300).map(|n| link(&format!("./logs/l{n}"), "x")));
    copy.run(&archive(&entries)).unwrap();
    assert_eq!(copy.log.skipped[0].0, "logs/\u{fffd}[31mred");
    assert_eq!((copy.log.skipped.len(), copy.log.count), (200, 301));
}
