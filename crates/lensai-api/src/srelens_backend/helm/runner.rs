//! Starting `helm` so that it can outlive the app (owner decision, `docs/plans/decisions.md`,
//! Wave 6: "Quit while a Helm rollback or uninstall runs").
//!
//! A rollback or uninstall killed half way can leave the release in a `pending-*` status that
//! nothing in the app can clear. So a confirmed run:
//! - is not `kill_on_drop` (when `detached`; a dry run is the other way, so it can be cancelled): dropping the runner (the app quitting, a runtime shutting down) leaves
//!   the child running;
//! - is in its own process group (Unix `setpgid(0, 0)` through `process_group(0)`; on Windows a new
//!   process group), so the signal the terminal or the session sends the app at exit does not
//!   reach it;
//! - has no pipe on stdout or stderr. A Go program writing to a pipe whose reader has gone dies
//!   of SIGPIPE on its first write, which is the half-done state this exists to prevent. Both go
//!   to files that are already unlinked (0600), read, bounded, once the child has exited;
//! - is not stopped by the timeout: when the time is up the caller is told it is still running,
//!   and the release is read again.
//!
//! The scoped kubeconfig (a credential, 0600) is removed when the child has exited. If the app
//! quits first it stays in the temp directory and `sweep_stale_temp_files` removes it at a later
//! start (see `SrelensBackend::new_with_clock`).

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::process::{Child, Command};

/// How much of the child's stderr is read: Helm can quote manifest text, so only a bounded head
/// is looked at, and less than that is shown.
const READ_LIMIT: u64 = 65_536;

/// The error text shown is cut to this many bytes (on a character boundary).
pub(super) const SHOWN_BYTES: usize = 2048;

/// Environment variables that would send `helm` somewhere other than the context and driver the
/// app read the release from.
pub(super) fn retargets(name: &str) -> bool {
    name.starts_with("HELM_KUBE")
        || matches!(
            name,
            "HELM_NAMESPACE" | "HELM_DRIVER" | "HELM_DRIVER_SQL_CONNECTION_STRING" | "KUBECONFIG"
        )
}

/// What to start.
pub(super) struct Invocation<'a> {
    pub(super) program: &'a Path,
    pub(super) args: &'a [String],
    /// The single-context kubeconfig `helm` is pointed at; removed after a normal exit.
    pub(super) kubeconfig: Option<&'a Path>,
    /// `true` for a confirmed run: the child outlives this process. `false` for a dry run, which
    /// is killed when the runner is dropped so that it can be cancelled.
    pub(super) detached: bool,
}

/// A started child. Dropping it does not stop the child.
pub(super) struct Running {
    child: Child,
    stderr: File,
    kubeconfig: Option<PathBuf>,
}

/// How a started child ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Finished {
    /// It exited. `code` is `None` when a signal ended it. `stderr` is cut to [`SHOWN_BYTES`].
    Exited { code: Option<i32>, stderr: String },
    /// The time was up and the child was left running, not stopped.
    StillRunning,
    /// Waiting for it failed; nothing is known about it.
    Lost,
}

static SEQ: AtomicU64 = AtomicU64::new(0);

/// A 0600 scratch file with its name already removed: only the open handle reaches it.
fn scratch_file() -> std::io::Result<File> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let path = std::env::temp_dir().join(format!(
        "lens-helm-{}-{nanos}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(&path)?;
    // Windows refuses to remove an open file: the file then stays until the temp directory is
    // cleaned, holding at most what helm wrote to stdout and stderr.
    let _ = std::fs::remove_file(&path);
    Ok(file)
}

/// Starts the child detached from this process (see the module comment).
pub(super) fn start(invocation: &Invocation<'_>) -> std::io::Result<Running> {
    let stdout = scratch_file()?;
    let stderr = scratch_file()?;
    let mut command = Command::new(invocation.program);
    command
        .args(invocation.args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?))
        .kill_on_drop(!invocation.detached);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(retargets) {
            command.env_remove(&name);
        }
    }
    if let Some(path) = invocation.kubeconfig {
        command.env("KUBECONFIG", path);
    }
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(0x0000_0200); // CREATE_NEW_PROCESS_GROUP
    let child = command.spawn()?;
    Ok(Running {
        child,
        stderr,
        kubeconfig: invocation.kubeconfig.map(Path::to_path_buf),
    })
}

/// The head of a scratch file, as text.
fn read_head(file: &mut File) -> String {
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(0)).is_err()
        || file.take(READ_LIMIT).read_to_end(&mut bytes).is_err()
    {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `text` cut to at most `max` bytes on a character boundary, with a note when it was cut.
pub(super) fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = 0_usize;
    for (at, c) in text.char_indices() {
        let next = at.saturating_add(c.len_utf8());
        if next > max {
            break;
        }
        end = next;
    }
    format!(
        "{} [cut at {max} bytes]",
        text.get(..end).unwrap_or_default()
    )
}

impl Running {
    /// The child's process id, while it has one. Only the Unix tests ask.
    #[cfg(all(test, unix))]
    pub(super) fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    /// Waits up to `limit` for the child. On a normal exit the kubeconfig is removed and stderr
    /// is read; when the time is up the child is left alone.
    pub(super) async fn finish(mut self, limit: Duration) -> Finished {
        let status = match tokio::time::timeout(limit, self.child.wait()).await {
            Ok(Ok(status)) => status,
            Ok(Err(_)) => return Finished::Lost,
            Err(_elapsed) => return Finished::StillRunning,
        };
        if let Some(path) = self.kubeconfig.take() {
            let _ = std::fs::remove_file(path);
        }
        let stderr = cut(read_head(&mut self.stderr).trim(), SHOWN_BYTES);
        Finished::Exited {
            code: status.code(),
            stderr,
        }
    }
}
