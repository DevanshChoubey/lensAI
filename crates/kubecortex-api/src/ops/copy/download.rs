//! Copying from a container: the exec, the bounded bridge to the writer, and what the dialog
//! reads while it runs.

use super::extract::{Broken, Clash, ClashAnswer, Progress, Skipped, extract};
use super::pipe::{CHUNK, CHUNKS, ChunkReader};
use super::split_remote;
use crate::backend::{ClusterBackend, Repaint};
use crate::ops::{ExecEnd, ExecPipe};
use crate::terminal::{ExecFailure, classify};
use kubecortex_core::{ObjectRef, QueryError};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// How much of the command's error output is kept.
const MAX_STDERR: usize = 8 * 1024;
/// How long to wait for the command's status after its output ended.
const END_WAIT: Duration = Duration::from_secs(10);

/// What to copy from a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyRequest {
    /// The pod.
    pub pod: ObjectRef,
    /// The container to run `tar` in.
    pub container: String,
    /// The file or folder, as a full path in the container.
    pub path: String,
    /// The folder on this computer it is saved in. It must exist.
    pub into: PathBuf,
}

/// How a copy ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyEnd {
    /// The container sent everything. `unread` is what `tar` could not read there, if it said so.
    Complete {
        /// The local path of the file or folder.
        saved: PathBuf,
        /// `tar`'s own complaints, one per line.
        unread: Vec<String>,
    },
    /// The container has no `tar`.
    NoTar,
    /// It stopped part way: the files counted so far are complete.
    Stopped {
        /// Why.
        reason: String,
        /// The file that was half copied and has been removed.
        removed: Option<String>,
    },
    /// Nothing could be copied.
    Failed(QueryError),
}

/// What the dialog shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CopyView {
    /// Files written so far.
    pub files: u64,
    /// Bytes written so far. The total is not known until the container has sent everything.
    pub bytes: u64,
    /// The file being written.
    pub current: Option<String>,
    /// Entries that were not written. The list is bounded; `skipped_count` counts them all.
    pub skipped: Vec<Skipped>,
    /// How many entries were not written.
    pub skipped_count: u64,
    /// A local file in the way: the copy waits for [`Transfer::answer`].
    pub asking: Option<Clash>,
    /// How it ended, once it has.
    pub end: Option<CopyEnd>,
}

#[derive(Default)]
struct Inner {
    view: CopyView,
    answer: Option<ClashAnswer>,
    /// The answer for every later clash.
    always: Option<ClashAnswer>,
    stopped: bool,
}

/// What the copy and the dialog share.
pub(crate) struct Shared {
    inner: Mutex<Inner>,
    answered: Condvar,
    repaint: Repaint,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, edit: impl FnOnce(&mut CopyView)) {
        edit(&mut self.lock().view);
        (self.repaint)();
    }

    fn stop(&self) {
        self.lock().stopped = true;
        self.answered.notify_all();
    }
}

struct Reporter(Arc<Shared>);

impl Progress for Reporter {
    fn file(&mut self, path: &str) {
        self.0.change(|v| v.current = Some(path.to_owned()));
    }

    fn bytes(&mut self, count: u64) {
        self.0.change(|v| v.bytes = v.bytes.saturating_add(count));
    }

    fn done(&mut self) {
        self.0.change(|v| {
            v.files = v.files.saturating_add(1);
            v.current = None;
        });
    }

    fn skipped(&mut self, skipped: Option<Skipped>) {
        self.0.change(|v| {
            v.skipped_count = v.skipped_count.saturating_add(1);
            v.skipped.extend(skipped);
        });
    }

    fn ask(&mut self, clash: Clash) -> Option<ClashAnswer> {
        let mut inner = self.0.lock();
        if inner.always.is_some() {
            return inner.always;
        }
        inner.view.asking = Some(clash);
        inner.answer = None;
        (self.0.repaint)();
        loop {
            if inner.stopped {
                return None;
            }
            if let Some(answer) = inner.answer.take() {
                inner.view.asking = None;
                return Some(answer);
            }
            inner = self
                .0
                .answered
                .wait(inner)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn stopped(&self) -> bool {
        self.0.lock().stopped
    }
}

/// A copy from a container, running. Dropping it stops the copy and closes the connection
/// (rule D4); a half-written file is removed.
pub struct Transfer {
    shared: Arc<Shared>,
    task: Option<JoinHandle<()>>,
}

impl Transfer {
    /// How far it is.
    pub fn view(&self) -> CopyView {
        self.shared.lock().view.clone()
    }

    /// Answers the question in [`CopyView::asking`]; with `all`, every later one too.
    pub fn answer(&self, answer: ClashAnswer, all: bool) {
        let mut inner = self.shared.lock();
        if inner.view.asking.is_none() {
            return;
        }
        inner.answer = Some(answer);
        if all {
            inner.always = Some(answer);
        }
        drop(inner);
        self.shared.answered.notify_all();
    }

    /// Stops the copy. What is complete stays.
    pub fn stop(&self) {
        self.shared.stop();
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        self.shared.stop();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// Starts a copy on `handle`. `refused` ends it at once with that error (rule A11).
pub(crate) fn download(
    handle: Option<&tokio::runtime::Handle>,
    backend: Arc<dyn ClusterBackend>,
    repaint: Repaint,
    request: CopyRequest,
    refused: Option<QueryError>,
) -> Transfer {
    let shared = Arc::new(Shared {
        inner: Mutex::new(Inner::default()),
        answered: Condvar::new(),
        repaint,
    });
    let task = handle.map(|handle| {
        let shared = Arc::clone(&shared);
        handle.spawn(async move {
            let end = match refused {
                Some(error) => CopyEnd::Failed(error),
                None => run(backend, request, &shared).await,
            };
            shared.change(|v| {
                v.current = None;
                v.asking = None;
                v.end = Some(end);
            });
        })
    });
    Transfer { shared, task }
}

fn failed(request: &CopyRequest, message: impl Into<String>) -> CopyEnd {
    CopyEnd::Failed(crate::unscripted_error(&request.pod, &message.into()))
}

async fn run(
    backend: Arc<dyn ClusterBackend>,
    request: CopyRequest,
    shared: &Arc<Shared>,
) -> CopyEnd {
    let (folder, name) = match split_remote(&request.path) {
        Ok(parts) => parts,
        Err(why) => return failed(&request, why),
    };
    match tokio::fs::metadata(&request.into).await {
        Ok(found) if found.is_dir() => {}
        Ok(_) => {
            let text = format!("{} is not a folder", request.into.display());
            return failed(&request, text);
        }
        Err(e) => {
            let text = format!("{} cannot be used: {e}", request.into.display());
            return failed(&request, text);
        }
    }
    let argv = ["tar", "-cf", "-", "-C", &folder, &format!("./{name}")]
        .map(str::to_owned)
        .to_vec();
    let pipe = match backend
        .exec_pipe(&request.pod, &request.container, argv, false)
        .await
    {
        Ok(pipe) => pipe,
        Err(error) if classify("tar", &error.message) == ExecFailure::ExecutableNotFound => {
            return CopyEnd::NoTar;
        }
        Err(error) => return CopyEnd::Failed(error),
    };
    let (tx, rx) = mpsc::channel(CHUNKS);
    let into = request.into.clone();
    let asked = name.clone();
    let mut reporter = Reporter(Arc::clone(shared));
    let broken = Arc::new(AtomicBool::new(false));
    let broke = Arc::clone(&broken);
    let writer = tokio::task::spawn_blocking(move || {
        let written = extract(ChunkReader::new(rx), &into, &asked, &mut reporter);
        // A cut stream has nothing more to send, and its end says why.
        let gave_up = matches!(&written, Err(e) if !matches!(e, Broken::Cut { .. }));
        broke.store(gave_up, Ordering::SeqCst);
        written
    });
    let (end, stderr) = pump(pipe, tx, &broken).await;
    let written = writer
        .await
        .unwrap_or_else(|e| Err(Broken::Local(e.to_string())));
    let files = shared.lock().view.files;
    ended(&request, &name, written, &end, &stderr, files)
}

/// Sends the command's output to the writer. When the writer gave up (`broken`) the connection is
/// closed at once; when the archive is merely over, the padding after it is read so `tar` can exit.
async fn pump(pipe: ExecPipe, tx: mpsc::Sender<Vec<u8>>, broken: &AtomicBool) -> (ExecEnd, String) {
    let ExecPipe {
        mut stdout,
        stderr,
        stdin,
        end,
        guard,
    } = pipe;
    drop(stdin);
    let errors = tokio::spawn(read_errors(stderr));
    let mut buf = vec![0_u8; CHUNK];
    while let Ok(n) = stdout.read(&mut buf).await {
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n).unwrap_or_default().to_vec();
        if tx.send(chunk).await.is_err() {
            if !broken.load(Ordering::SeqCst) {
                let _rest = tokio::time::timeout(END_WAIT, drain(&mut stdout)).await;
            }
            break;
        }
    }
    drop(tx);
    if broken.load(Ordering::SeqCst) {
        drop(guard);
        return (ExecEnd::Lost, String::new());
    }
    let end = tokio::time::timeout(END_WAIT, end)
        .await
        .unwrap_or(ExecEnd::Lost);
    // Closing the connection ends the error stream, whatever the container does.
    drop(guard);
    let errors = tokio::time::timeout(END_WAIT, errors).await;
    (end, errors.ok().and_then(Result::ok).unwrap_or_default())
}

async fn drain(from: &mut (dyn AsyncRead + Send + Unpin)) {
    let mut buf = vec![0_u8; CHUNK];
    while matches!(from.read(&mut buf).await, Ok(n) if n > 0) {}
}

/// Reads a command's output to its end, dropping it, and returns how it ended.
pub(crate) async fn finish(pipe: ExecPipe) -> ExecEnd {
    let ExecPipe {
        mut stdout,
        stderr,
        stdin,
        end,
        guard,
    } = pipe;
    drop(stdin);
    let quiet = async { tokio::join!(drain(&mut stdout), read_errors(stderr)).0 };
    let _rest = tokio::time::timeout(END_WAIT, quiet).await;
    let end = tokio::time::timeout(END_WAIT, end).await;
    drop(guard);
    end.unwrap_or(ExecEnd::Lost)
}

/// The start of the command's error output; the rest is read and dropped (rule D3).
pub(super) async fn read_errors(mut from: Box<dyn AsyncRead + Send + Unpin>) -> String {
    let mut kept = Vec::new();
    let mut buf = vec![0_u8; 4096];
    while let Ok(n) = from.read(&mut buf).await {
        if n == 0 {
            break;
        }
        let room = MAX_STDERR.saturating_sub(kept.len());
        kept.extend_from_slice(buf.get(..n.min(room)).unwrap_or_default());
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// The lines of `tar`'s error output worth showing, made safe to show (rule D5).
pub(super) fn complaints(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .map(|l| l.trim().trim_start_matches("tar: "))
        .filter(|l| !l.is_empty() && !l.starts_with("Exiting with failure status"))
        .map(|l| kubecortex_core::sanitize_log_text(l.to_owned()))
        .take(20)
        .collect()
}

fn ended(
    request: &CopyRequest,
    name: &str,
    written: Result<(), Broken>,
    end: &ExecEnd,
    stderr: &str,
    files: u64,
) -> CopyEnd {
    let stopped = |reason: String, removed| CopyEnd::Stopped { reason, removed };
    // A command that never ran says so in its status, whatever the empty stream looked like.
    if let ExecEnd::NotStarted(message) = end {
        return if classify("tar", message) == ExecFailure::ExecutableNotFound {
            CopyEnd::NoTar
        } else {
            failed(request, message.clone())
        };
    }
    let removed = match written {
        Ok(()) => None,
        Err(Broken::Stopped) => return stopped("You stopped it.".to_owned(), None),
        Err(Broken::Local(why)) => return stopped(format!("This computer said: {why}"), None),
        Err(Broken::NotTar(why)) => {
            let text = format!("The container sent something that cannot be read as tar: {why}");
            return stopped(text, None);
        }
        Err(Broken::Cut { file }) => Some(file),
    };
    let mut unread = complaints(stderr);
    match end {
        ExecEnd::Exited(0) if removed.is_none() => CopyEnd::Complete {
            saved: request.into.join(name),
            unread,
        },
        // tar's exit 1 means "some files differ" and 2 "fatal error": both can come after files
        // that are complete.
        ExecEnd::Exited(code) if removed.is_none() && files > 0 => {
            if unread.is_empty() {
                unread.push(format!("tar ended with code {code}"));
            }
            CopyEnd::Complete {
                saved: request.into.join(name),
                unread,
            }
        }
        ExecEnd::Exited(code) if removed.is_none() => failed(
            request,
            unread
                .first()
                .cloned()
                .unwrap_or_else(|| format!("tar ended with code {code} and sent nothing")),
        ),
        ExecEnd::Exited(_) => stopped(
            "tar ended in the middle of a file.".to_owned(),
            removed.flatten(),
        ),
        ExecEnd::Lost | ExecEnd::NotStarted(_) => {
            stopped("The connection dropped.".to_owned(), removed.flatten())
        }
    }
}
