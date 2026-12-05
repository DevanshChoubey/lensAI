//! Writing a program a test is about to run.

use std::path::Path;
use std::process::Command;

/// Writes `text` to `path` as an executable.
///
/// A child process writes it, so this process never has the file open for writing. If it did, a
/// child that another test starts at that moment would hold a copy of the descriptor until its
/// own `exec`, and running the program meanwhile fails with `ETXTBSY` (execve(2), "Text file
/// busy").
pub(crate) fn write(path: &Path, text: &str) {
    let status = Command::new("/bin/sh")
        .args(["-c", r#"printf %s "$2" > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .arg(text)
        .status();
    assert!(
        status.as_ref().is_ok_and(std::process::ExitStatus::success),
        "could not write {}: {status:?}",
        path.display()
    );
}
