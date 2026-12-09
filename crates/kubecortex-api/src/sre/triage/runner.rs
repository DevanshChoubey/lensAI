//! One contained run of the triage command (design section 3, rules D1 and D4).
//!
//! The child gets: an empty working directory made for this run and removed after it (also its
//! `TMPDIR`), an environment that is exactly what the caller built (cleared first), the brief on
//! stdin and nothing else, a timeout, and a cancel. Its stdout and stderr are read up to a cap.
//! Killing the child (timeout, cancel, drop) does not kill programs it started itself: that would
//! need a process-group kill, which this crate cannot do without `unsafe`.

use super::text::one_line;
use futures::future::pending;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::watch;

/// The most bytes of stdout kept.
pub const STDOUT_MAX: usize = 64 * 1024;
const STDERR_MAX: usize = 8 * 1024;
/// How much of a failing command's own stderr line reaches the reason.
const STDERR_LINE_MAX: usize = 160;

/// What to run.
#[derive(Debug, Clone)]
pub struct RunSpec {
    /// The program, already looked up.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
    /// Its whole environment (the scratch directory is added as `TMPDIR`, `TEMP` and `TMP`).
    pub env: Vec<(String, String)>,
    /// How long it may run.
    pub timeout: Duration,
}

/// What a finished run printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    /// Stdout, lossily decoded.
    pub stdout: String,
}

/// Why a run produced no answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunFailure {
    /// The run directory could not be made.
    #[error("a working directory for the command could not be made ({kind})")]
    Scratch {
        /// The kind of I/O error.
        kind: String,
    },
    /// The program could not be started.
    #[error("the command could not be started ({kind})")]
    Spawn {
        /// The kind of I/O error.
        kind: String,
    },
    /// It ran past the timeout and was stopped.
    #[error("the command ran longer than {limit} and was stopped")]
    TimedOut {
        /// The limit, in words ("120 s", "300 ms").
        limit: String,
    },
    /// The user cancelled it.
    #[error("cancelled")]
    Cancelled,
    /// It exited with a failure.
    #[error("the command exited with {code}{detail}")]
    Exited {
        /// "code N" or "no code (a signal)".
        code: String,
        /// `: ` and its own first stderr line (masked), or a limit phrase, or empty.
        detail: String,
    },
    /// It printed more than the cap.
    #[error("the command printed more than {limit} bytes")]
    TooMuchOutput {
        /// The cap.
        limit: usize,
    },
    /// The command could not be waited for.
    #[error("the command could not be waited for ({kind})")]
    Wait {
        /// The kind of I/O error.
        kind: String,
    },
}

/// A directory made for one run, removed when dropped. Mode 0700 on Unix.
#[derive(Debug)]
pub struct Scratch {
    path: PathBuf,
}

impl Scratch {
    /// Makes `base/kubecortex-sre-<pid>-<seq>`; it must not exist yet (`create_dir` fails if it
    /// does, so the directory is always empty).
    ///
    /// # Errors
    ///
    /// The I/O error from creating it.
    pub fn create(base: &Path, seq: u64) -> std::io::Result<Self> {
        let path = base.join(format!("kubecortex-sre-{}-{seq}", std::process::id()));
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut b = std::fs::DirBuilder::new();
            b.mode(0o700);
            b
        };
        #[cfg(not(unix))]
        let builder = std::fs::DirBuilder::new();
        builder.create(&path)?;
        Ok(Self { path })
    }

    /// The directory.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Nothing to do when it is already gone; the child is reaped before this runs.
        let _gone = std::fs::remove_dir_all(&self.path);
    }
}

/// Phrases a command prints when the vendor's rate or usage limit was hit. `pending`: recalled,
/// not read from any vendor's output.
const LIMIT_PHRASES: [&str; 6] = [
    "rate limit",
    "rate_limit",
    "usage limit",
    "too many requests",
    "quota",
    "429",
];

fn limit_words(limit: Duration) -> String {
    if limit.as_millis().is_multiple_of(1000) {
        format!("{} s", limit.as_secs())
    } else {
        format!("{} ms", limit.as_millis())
    }
}

fn failure_detail(stderr: &str, stdout: &str) -> String {
    let both = format!("{stderr}\n{stdout}").to_ascii_lowercase();
    if LIMIT_PHRASES.iter().any(|p| both.contains(p)) {
        return ": it reported a rate or usage limit".to_owned();
    }
    let first = stderr.lines().map(str::trim).find(|l| !l.is_empty());
    match first {
        Some(line) => format!(
            ": {}",
            one_line(&crate::reads::mask_text(line), STDERR_LINE_MAX)
        ),
        None => String::new(),
    }
}

async fn read_capped<R: AsyncRead + Unpin>(mut r: R, cap: usize) -> (Vec<u8>, bool) {
    let mut kept = Vec::new();
    let mut over = false;
    let mut chunk = vec![0_u8; 8192];
    loop {
        match r.read(&mut chunk).await {
            Ok(0) | Err(_) => return (kept, over),
            Ok(n) => {
                let room = cap.saturating_sub(kept.len());
                let take = n.min(room);
                if let Some(part) = chunk.get(..take) {
                    kept.extend_from_slice(part);
                }
                if take < n {
                    over = true;
                }
            }
        }
    }
}

enum Ended {
    Done(
        Result<std::process::ExitStatus, std::io::Error>,
        (Vec<u8>, bool),
        (Vec<u8>, bool),
    ),
    TimedOut,
    Cancelled,
}

fn spawn(spec: &RunSpec, scratch: &Scratch) -> Result<tokio::process::Child, RunFailure> {
    let dir = scratch.path().to_string_lossy().into_owned();
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .env_clear()
        .envs(spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .env("TMPDIR", &dir)
        .env("TEMP", &dir)
        .env("TMP", &dir)
        .current_dir(scratch.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd.spawn().map_err(|e| RunFailure::Spawn {
        kind: e.kind().to_string(),
    })
}

/// Runs `spec` with `brief` on stdin in `scratch`. `cancel` becoming `true` stops it; a dropped
/// sender never cancels.
///
/// # Errors
///
/// A [`RunFailure`]: the child could not be started or ended badly. Its stdout is returned only
/// for a clean exit.
pub async fn run(
    spec: &RunSpec,
    brief: &str,
    scratch: &Scratch,
    mut cancel: watch::Receiver<bool>,
) -> Result<RunOutput, RunFailure> {
    if *cancel.borrow() {
        return Err(RunFailure::Cancelled);
    }
    let mut child = spawn(spec, scratch)?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let ended = {
        let work = async {
            let feed = async {
                if let Some(mut s) = stdin {
                    // A command that exits before reading everything closes the pipe: not an error here.
                    let _ignored = s.write_all(brief.as_bytes()).await;
                    let _ignored = s.shutdown().await;
                }
            };
            let out = async {
                match stdout {
                    Some(r) => read_capped(r, STDOUT_MAX).await,
                    None => (Vec::new(), false),
                }
            };
            let err = async {
                match stderr {
                    Some(r) => read_capped(r, STDERR_MAX).await,
                    None => (Vec::new(), false),
                }
            };
            let ((), o, e) = tokio::join!(feed, out, err);
            Ended::Done(child.wait().await, o, e)
        };
        let cancelled = async {
            if cancel.wait_for(|c| *c).await.is_err() {
                pending::<()>().await;
            }
        };
        tokio::select! {
            ended = work => ended,
            () = tokio::time::sleep(spec.timeout) => Ended::TimedOut,
            () = cancelled => Ended::Cancelled,
        }
    };
    match ended {
        Ended::Done(status, (out, out_over), (err, _)) => {
            let status = status.map_err(|e| RunFailure::Wait {
                kind: e.kind().to_string(),
            })?;
            let stdout = String::from_utf8_lossy(&out).into_owned();
            if !status.success() {
                return Err(RunFailure::Exited {
                    code: status
                        .code()
                        .map_or_else(|| "no code (a signal)".to_owned(), |c| format!("code {c}")),
                    detail: failure_detail(&String::from_utf8_lossy(&err), &stdout),
                });
            }
            if out_over {
                return Err(RunFailure::TooMuchOutput { limit: STDOUT_MAX });
            }
            Ok(RunOutput { stdout })
        }
        Ended::TimedOut => {
            // Killed and reaped before the scratch directory goes.
            let _killed = child.kill().await;
            Err(RunFailure::TimedOut {
                limit: limit_words(spec.timeout),
            })
        }
        Ended::Cancelled => {
            let _killed = child.kill().await;
            Err(RunFailure::Cancelled)
        }
    }
}
