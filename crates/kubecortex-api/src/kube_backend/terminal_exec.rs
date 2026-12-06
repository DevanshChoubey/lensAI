//! Pod exec with a TTY over kube's WebSocket support (rules D1, D2, D4, D5).
//!
//! Output goes to the session's byte ring as raw bytes, never decoded or interpreted here (D5).
//! Input is written as bytes. Dropping the future drops the attached process, which aborts its
//! connection (kube-client's `AttachedProcess::drop`), so closing a tab closes the exec.
//!
//! An ended session says why: the exit code from the exec status channel, the container's or
//! the pod's absence, or nothing at all, in which case `Api` says "the connection closed".
//! Nothing is guessed.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once and the error is returned as is"
)]

use super::classify::query_error;
use super::kube_error::call;
use super::write_error::describe;
use crate::actions::target_of;
use crate::backend::BoxFuture;
use crate::terminal::{
    Attempt, ExecCommand, ExecError, ExecFailure, ExecRequest, Selection, TermInput, TermIo,
    classify, first_shell, no_shell_state, tidy,
};
use futures::channel::mpsc::Sender;
use kubecortex_core::{QueryError, QueryErrorKind, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::Status;
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::{AttachParams, AttachedProcess, TerminalSize};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// How long a container may take to start before the exec gives up. A debug pod on a node that
/// has to pull its image is the slow case.
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// How often the container's state is read while waiting for it to run.
const START_POLL: Duration = Duration::from_millis(700);
/// The size of one read of the container's output.
const READ_CHUNK: usize = 8192;

fn failure(target: &Target, message: impl Into<String>) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target.clone(),
        message: message.into(),
    }
}

/// Whether a container can be attached to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Readiness {
    /// The container is running.
    Running,
    /// It has not started yet; the kubelet's reason when it gave one (`ContainerCreating`,
    /// `ImagePullBackOff`).
    Waiting(Option<String>),
    /// It never will: the pod ended or is being deleted, or the container exited.
    Gone(String),
}

/// What the pod's status says about `container`. A pod whose status does not list the container
/// yet is `Waiting`, never `Running`.
pub(super) fn readiness(pod: &Pod, container: &str) -> Readiness {
    if pod.metadata.deletion_timestamp.is_some() {
        return Readiness::Gone("the pod is being deleted".to_owned());
    }
    let Some(status) = pod.status.as_ref() else {
        return Readiness::Waiting(None);
    };
    if let Some(phase @ ("Succeeded" | "Failed")) = status.phase.as_deref() {
        return Readiness::Gone(format!("the pod has ended ({phase})"));
    }
    // Regular, init (sidecar) and ephemeral containers all take an exec.
    let listed = [
        &status.container_statuses,
        &status.init_container_statuses,
        &status.ephemeral_container_statuses,
    ]
    .into_iter()
    .flat_map(|statuses| statuses.iter().flatten())
    .find(|c| c.name == container);
    let Some(state) = listed.and_then(|c| c.state.as_ref()) else {
        return Readiness::Waiting(None);
    };
    if state.running.is_some() {
        return Readiness::Running;
    }
    if let Some(terminated) = &state.terminated {
        let why = terminated.reason.as_deref().unwrap_or("no reason given");
        return Readiness::Gone(format!(
            "the container {container} has exited ({why}, code {})",
            terminated.exit_code
        ));
    }
    Readiness::Waiting(
        state
            .waiting
            .as_ref()
            .and_then(|w| w.reason.clone())
            .filter(|r| !r.is_empty()),
    )
}

/// Waits until the container runs, the pod is gone or the budget is spent.
async fn wait_for_running(
    api: &Api<Pod>,
    pod: &str,
    container: &str,
    shown: &Target,
) -> Result<(), QueryError> {
    let deadline = tokio::time::Instant::now() + START_TIMEOUT;
    loop {
        let read = call(api.get(pod)).await.map_err(|e| describe(&e, shown))?;
        match readiness(&read, container) {
            Readiness::Running => return Ok(()),
            Readiness::Gone(why) => return Err(failure(shown, why)),
            Readiness::Waiting(why) => {
                if tokio::time::Instant::now() >= deadline {
                    let detail = why.map_or_else(String::new, |w| format!(" (waiting: {w})"));
                    return Err(failure(
                        shown,
                        format!(
                            "the container {container} did not start within {} seconds{detail}",
                            START_TIMEOUT.as_secs()
                        ),
                    ));
                }
            }
        }
        tokio::time::sleep(START_POLL).await;
    }
}

/// The exec options: stdin and stdout on a TTY. With a TTY the server merges stderr into stdout
/// and refuses a separate stderr stream, so it is off.
pub(super) fn attach_params(container: &str) -> AttachParams {
    AttachParams::default()
        .container(container)
        .stdin(true)
        .stdout(true)
        .stderr(false)
        .tty(true)
}

/// Why the command ended, from the exec protocol's status channel. `None` when the server sent
/// no status (the connection dropped): then nothing is claimed.
///
/// A clean exit is `Status: Success`. A non-zero exit is `Failure` with reason `NonZeroExitCode`
/// and the code in the cause whose reason is `ExitCode`. Any other failure is the server's own
/// message.
pub(super) fn exit_reason(status: Option<&Status>) -> Option<String> {
    let status = status?;
    if status
        .status
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("Success"))
    {
        return Some("the shell exited with code 0".to_owned());
    }
    let code = status
        .details
        .iter()
        .flat_map(|d| d.causes.iter().flatten())
        .find(|c| c.reason.as_deref() == Some("ExitCode"))
        .and_then(|c| c.message.as_deref())
        .and_then(|m| m.trim().parse::<i32>().ok());
    if let Some(code) = code {
        return Some(format!("the shell exited with code {code}"));
    }
    let said = |field: &Option<String>| field.clone().filter(|s| !s.is_empty());
    Some(tidy(
        &said(&status.message)
            .or_else(|| said(&status.reason))
            .unwrap_or_else(|| "the command failed".to_owned()),
    ))
}

/// Why a session whose output ended sent no status: the pod is gone, when the cluster says so.
async fn reason_without_status(api: &Api<Pod>, pod: &str) -> Option<String> {
    match call(api.get_opt(pod)).await {
        Ok(None) => Some("the pod was deleted".to_owned()),
        Ok(Some(found)) if found.metadata.deletion_timestamp.is_some() => {
            Some("the pod is being deleted".to_owned())
        }
        Ok(Some(_)) | Err(_) => None,
    }
}

type Stdout = Box<dyn AsyncRead + Send + Unpin>;
type Stdin = Box<dyn AsyncWrite + Send + Unpin>;
type StatusFuture = Pin<Box<dyn Future<Output = Option<Status>> + Send>>;

/// How long a shell may stay silent before it counts as running. A shell that does not exist
/// fails at once; one that starts prints a prompt on a TTY.
const PROBE: Duration = Duration::from_secs(3);
/// How long to wait for output that was already on its way when the status arrived.
const DRAIN: Duration = Duration::from_millis(50);

/// An exec that is connected: its streams, its status and the first output read.
struct Started {
    attached: AttachedProcess,
    status: Option<StatusFuture>,
    size_tx: Option<Sender<TerminalSize>>,
    stdout: Stdout,
    stdin: Stdin,
    /// Output read while finding out whether the command started; shown first.
    first: Vec<u8>,
}

/// What one start of a command came to, once it is known not to be a missing program.
enum Outcome {
    /// It is running.
    Live(Started),
    /// It ended before showing anything: the reason when the exec says one, and any output.
    Over {
        reason: Option<String>,
        tail: Vec<u8>,
    },
}

fn clean(mut error: QueryError) -> QueryError {
    error.message = tidy(&error.message);
    error
}

/// Connects the exec and takes its streams. Sends the first size.
async fn connect(
    api: &Api<Pod>,
    request: &ExecRequest,
    command: Vec<String>,
    shown: &Target,
) -> Result<Started, QueryError> {
    let params = attach_params(&request.container);
    let mut attached = call(api.exec(&request.target.name, command, &params))
        .await
        .map_err(|e| clean(describe(&e, shown)))?;
    let mut size_tx = attached.terminal_size();
    if let Some(tx) = size_tx.as_mut() {
        let _ = tx.try_send(TerminalSize {
            width: request.size.cols,
            height: request.size.rows,
        });
    }
    let status = attached
        .take_status()
        .map(|f| -> StatusFuture { Box::pin(f) });
    let stdout: Stdout = Box::new(
        attached
            .stdout()
            .ok_or_else(|| failure(shown, "the exec returned no output stream"))?,
    );
    let stdin: Stdin = Box::new(
        attached
            .stdin()
            .ok_or_else(|| failure(shown, "the exec returned no input stream"))?,
    );
    Ok(Started {
        attached,
        status,
        size_tx,
        stdout,
        stdin,
        first: Vec::new(),
    })
}

/// Waits for the first output or the end of the exec. The failure a missing program causes
/// arrives on the status channel after the connection is up, with no output.
async fn probe(mut started: Started) -> (Outcome, Option<Status>) {
    let mut buf = vec![0_u8; READ_CHUNK];
    let mut status = started.status.take();
    let ended = tokio::select! {
        read = started.stdout.read(&mut buf) => match read {
            Ok(n) if n > 0 => {
                started.first = buf.get(..n).unwrap_or_default().to_vec();
                started.status = status;
                return (Outcome::Live(started), None);
            }
            Ok(_) | Err(_) => None,
        },
        done = async { match status.as_mut() { Some(f) => f.await, None => std::future::pending().await } } => Some(done),
        () = tokio::time::sleep(PROBE) => {
            started.status = status;
            return (Outcome::Live(started), None);
        }
    };
    let mut tail = Vec::new();
    while let Ok(Ok(n)) = tokio::time::timeout(DRAIN, started.stdout.read(&mut buf)).await {
        if n == 0 {
            break;
        }
        tail.extend_from_slice(buf.get(..n).unwrap_or_default());
    }
    let _ended = started.attached.join().await;
    let final_status = match ended {
        Some(done) => done,
        None => match status {
            Some(f) => f.await,
            None => None,
        },
    };
    (Outcome::Over { reason: None, tail }, final_status)
}

/// Starts `program` as a shell and says whether the runtime found it.
async fn attempt(
    api: &Api<Pod>,
    request: &ExecRequest,
    program: &'static str,
    shown: &Target,
) -> Result<Attempt<Outcome>, QueryError> {
    let started = connect(api, request, vec![program.to_owned()], shown).await?;
    let (outcome, status) = probe(started).await;
    let Outcome::Over { tail, .. } = outcome else {
        return Ok(Attempt::Ran(outcome));
    };
    let reason = exit_reason(status.as_ref());
    if let Some(text) = &reason
        && classify(program, text) == ExecFailure::ExecutableNotFound
    {
        return Ok(Attempt::Missing);
    }
    let reason = match reason {
        Some(reason) => Some(reason),
        None => reason_without_status(api, &request.target.name).await,
    };
    Ok(Attempt::Ran(Outcome::Over { reason, tail }))
}

/// How the pump stopped.
enum Stop {
    /// The command's output ended: it exited or the connection closed.
    Output,
    /// The session was closed by its owner.
    Closed,
}

async fn pump(
    stdout: &mut Stdout,
    stdin: &mut Stdin,
    mut size_tx: Option<Sender<TerminalSize>>,
    io: &mut TermIo,
) -> Stop {
    let mut buf = vec![0_u8; READ_CHUNK];
    loop {
        tokio::select! {
            read = stdout.read(&mut buf) => match read {
                Ok(0) | Err(_) => return Stop::Output,
                Ok(n) => io.output.bytes(buf.get(..n).unwrap_or_default()),
            },
            input = io.input.recv() => match input {
                None => return Stop::Closed,
                Some(TermInput::Bytes(bytes)) => {
                    if stdin.write_all(&bytes).await.is_err() || stdin.flush().await.is_err() {
                        return Stop::Output;
                    }
                }
                Some(TermInput::Resize(size)) => {
                    if let Some(tx) = size_tx.as_mut() {
                        // Best effort: a full resize queue only means the next one wins.
                        let _ = tx.try_send(TerminalSize { width: size.cols, height: size.rows });
                    }
                }
            },
        }
    }
}

/// Shows what a started command does until it ends or the session is closed.
async fn serve(
    api: &Api<Pod>,
    name: &str,
    outcome: Outcome,
    mut io: TermIo,
) -> Result<(), QueryError> {
    let mut started = match outcome {
        Outcome::Live(started) => started,
        Outcome::Over { reason, tail } => {
            io.output.bytes(&tail);
            if let Some(reason) = reason {
                io.output.ended(tidy(&reason));
            }
            return Ok(());
        }
    };
    io.output.bytes(&started.first);
    io.output.opened();
    let size_tx = started.size_tx.take();
    let stop = pump(&mut started.stdout, &mut started.stdin, size_tx, &mut io).await;
    match stop {
        // Dropping `started` aborts the connection.
        Stop::Closed => Ok(()),
        Stop::Output => {
            // Join first: it lets the connection task finish and post its status.
            let _ended = started.attached.join().await;
            let status = match started.status.take() {
                Some(status) => status.await,
                None => None,
            };
            let reason = match exit_reason(status.as_ref()) {
                Some(reason) => Some(reason),
                None => reason_without_status(api, name).await,
            };
            if let Some(reason) = reason {
                io.output.ended(reason);
            }
            Ok(())
        }
    }
}

async fn run(cache: Arc<ClientCache>, request: ExecRequest, io: TermIo) -> Result<(), QueryError> {
    let shown = target_of(&request.target);
    let Some(namespace) = request.target.namespace.as_deref() else {
        return Err(failure(&shown, "a pod needs a namespace"));
    };
    if matches!(&request.command, ExecCommand::Explicit(c) if c.is_empty()) {
        return Err(failure(&shown, "no command was given to run"));
    }
    let client = cache
        .get(&request.target.context.0)
        .await
        .map_err(|m| query_error(&shown, &m))?;
    let api: Api<Pod> = Api::namespaced(client, namespace);
    let name = request.target.name.as_str();
    wait_for_running(&api, name, &request.container, &shown).await?;
    let outcome = match &request.command {
        ExecCommand::Explicit(command) => {
            let started = connect(&api, &request, command.clone(), &shown).await?;
            Outcome::Live(started)
        }
        ExecCommand::Shell => {
            let walk = first_shell(&request.container, |program| {
                attempt(&api, &request, program, &shown)
            })
            .await?;
            match walk {
                Selection::Running(outcome) => outcome,
                Selection::NoShell(ExecError::NoShell { container, tried }) => {
                    io.output
                        .no_shell(no_shell_state(&request.target, &container, tried));
                    return Ok(());
                }
            }
        }
    };
    serve(&api, name, outcome, io).await
}

/// Runs `request.command` in the container with a TTY until it ends or the future is dropped.
pub(super) fn exec(
    cache: Arc<ClientCache>,
    request: ExecRequest,
    io: TermIo,
) -> BoxFuture<Result<(), QueryError>> {
    Box::pin(run(cache, request, io))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_kube::k8s_openapi::serde_json::{self, json};

    fn pod(value: serde_json::Value) -> Pod {
        serde_json::from_value(value).expect("a pod")
    }

    fn status(value: serde_json::Value) -> Status {
        serde_json::from_value(value).expect("a status")
    }

    #[test]
    fn a_container_is_ready_to_attach_only_when_its_status_says_running() {
        // provenance: derived from the Kubernetes API reference, Pod v1 `status.containerStatuses
        // [].state` (exactly one of `running`, `waiting`, `terminated`) and `status.phase`
        // (https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/
        // #PodStatus, page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it). Names are fictional.
        let running = pod(json!({"status": {"phase": "Running", "containerStatuses": [
            {"name": "shell", "image": "i", "imageID": "", "ready": true, "restartCount": 0,
             "state": {"running": {}}}]}}));
        assert_eq!(readiness(&running, "shell"), Readiness::Running);
        // A container the status does not list is not running, and neither is a sibling.
        assert_eq!(readiness(&running, "other"), Readiness::Waiting(None));
        assert_eq!(
            readiness(&pod(json!({})), "shell"),
            Readiness::Waiting(None)
        );
    }

    #[test]
    fn init_and_ephemeral_containers_are_found_too() {
        // provenance: derived from the Kubernetes API reference, PodStatus v1:
        // `initContainerStatuses` and `ephemeralContainerStatuses` are lists of ContainerStatus
        // like `containerStatuses` (k8s-openapi 0.28.0 `PodStatus` doc comments), and a running
        // sidecar or debug container takes an exec.
        let running = |list: &str| {
            pod(json!({"status": {"phase": "Running", list: [
                {"name": "dbg", "image": "i", "imageID": "", "ready": true, "restartCount": 0,
                 "state": {"running": {}}}]}}))
        };
        assert_eq!(
            readiness(&running("initContainerStatuses"), "dbg"),
            Readiness::Running
        );
        assert_eq!(
            readiness(&running("ephemeralContainerStatuses"), "dbg"),
            Readiness::Running
        );
    }

    #[test]
    fn a_waiting_container_gives_the_kubelets_reason() {
        // provenance: derived from the same API reference (`state.waiting.reason`, for example
        // `ContainerCreating` or `ImagePullBackOff`).
        let waiting = pod(json!({"status": {"phase": "Pending", "containerStatuses": [
            {"name": "shell", "image": "i", "imageID": "", "ready": false, "restartCount": 0,
             "state": {"waiting": {"reason": "ImagePullBackOff"}}}]}}));
        assert_eq!(
            readiness(&waiting, "shell"),
            Readiness::Waiting(Some("ImagePullBackOff".to_owned()))
        );
    }

    #[test]
    fn an_ended_or_deleted_pod_never_starts() {
        // provenance: derived from the same API reference (`status.phase` Succeeded or Failed,
        // `metadata.deletionTimestamp` set while the pod is terminating, container `terminated`
        // with `exitCode` and `reason`).
        let done = pod(json!({"status": {"phase": "Failed"}}));
        assert!(matches!(readiness(&done, "shell"), Readiness::Gone(w) if w.contains("Failed")));
        let deleting = pod(
            json!({"metadata": {"name": "p", "deletionTimestamp": "2026-11-29T10:00:00Z"},
            "status": {"phase": "Running"}}),
        );
        assert!(
            matches!(readiness(&deleting, "shell"), Readiness::Gone(w) if w.contains("being deleted"))
        );
        let exited = pod(json!({"status": {"phase": "Running", "containerStatuses": [
            {"name": "shell", "image": "i", "imageID": "", "ready": false, "restartCount": 0,
             "state": {"terminated": {"exitCode": 137, "reason": "OOMKilled"}}}]}}));
        assert!(matches!(
            readiness(&exited, "shell"),
            Readiness::Gone(w) if w.contains("OOMKilled") && w.contains("137")
        ));
    }

    #[test]
    fn the_exec_asks_for_stdin_and_stdout_on_a_tty_and_no_stderr() {
        // provenance: derived from the Kubernetes API reference, "connect POST /api/v1/
        // namespaces/{namespace}/pods/{name}/exec": query parameters `container`, `stdin`,
        // `stdout`, `stderr`, `tty`; with `tty=true` stderr is merged into stdout, so
        // `stderr=false` (https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/
        // pod-v1/#exec-connect-exec-to-a-pod, page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it).
        let params = attach_params("shell");
        assert_eq!(params.container.as_deref(), Some("shell"));
        assert!(params.stdin && params.stdout && params.tty);
        assert!(!params.stderr);
    }

    #[test]
    fn the_exit_code_comes_from_the_status_channel() {
        // provenance: derived from client-go `tools/remotecommand/v4.go` (`errorDecoderV4`): a
        // status of `Success` is exit 0, and a non-zero exit is `Failure` with reason
        // `NonZeroExitCode` and `details.causes[]` holding `{reason: ExitCode, message: "<n>"}`
        // (https://github.com/kubernetes/client-go/blob/master/tools/remotecommand/v4.go).
        // Wording not yet observed on a live cluster (pending).
        assert_eq!(
            exit_reason(Some(&status(json!({"status": "Success"})))).as_deref(),
            Some("the shell exited with code 0")
        );
        let non_zero = status(json!({"status": "Failure", "reason": "NonZeroExitCode",
            "message": "command terminated with non-zero exit code: exit status 2",
            "details": {"causes": [{"reason": "ExitCode", "message": "2"}]}}));
        assert_eq!(
            exit_reason(Some(&non_zero)).as_deref(),
            Some("the shell exited with code 2")
        );
    }

    #[test]
    fn another_failure_is_the_servers_message_and_no_status_claims_nothing() {
        // provenance: derived from rule A1 (a missing shell is reported with the runtime's own
        // words) and rule A2 (no status means nothing is known).
        let missing = status(json!({"status": "Failure",
            "message": "OCI runtime exec failed: exec: \"bash\": executable file not found"}));
        assert_eq!(
            exit_reason(Some(&missing)).as_deref(),
            Some("OCI runtime exec failed: exec: \"bash\": executable file not found")
        );
        assert_eq!(
            exit_reason(Some(&status(json!({"status": "Failure"})))).as_deref(),
            Some("the command failed")
        );
        assert_eq!(exit_reason(None), None);
    }

    #[test]
    fn a_failure_with_a_doubled_prefix_is_shown_with_one() {
        // observed: the owner's report of 2026-11-29 and `kubectl exec` on a kind node the same
        // day show "Internal error occurred: Internal error occurred: " at the start of the
        // server's message. Expected: derived by hand, a single prefix and the cause untouched.
        let doubled = status(json!({"status": "Failure", "message":
            "Internal error occurred: Internal error occurred: error executing command in container: exec: \"sh\": executable file not found in $PATH"}));
        assert_eq!(
            exit_reason(Some(&doubled)).as_deref(),
            Some(
                "Internal error occurred: error executing command in container: exec: \"sh\": executable file not found in $PATH"
            )
        );
    }
}
