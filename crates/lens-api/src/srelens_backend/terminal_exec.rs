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
use crate::terminal::{ExecRequest, TermInput, TermIo};
use futures::channel::mpsc::Sender;
use lens_core::{QueryError, QueryErrorKind, Target};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::k8s_openapi::api::core::v1::Pod;
use srelens_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::Status;
use srelens_kube::kube::Api;
use srelens_kube::kube::api::{AttachParams, AttachedProcess, TerminalSize};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
    Some(
        said(&status.message)
            .or_else(|| said(&status.reason))
            .unwrap_or_else(|| "the command failed".to_owned()),
    )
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

/// How the pump stopped.
enum Stop {
    /// The command's output ended: it exited or the connection closed.
    Output,
    /// The session was closed by its owner.
    Closed,
}

async fn pump(
    attached: &mut AttachedProcess,
    mut size_tx: Option<Sender<TerminalSize>>,
    io: &mut TermIo,
    shown: &Target,
) -> Result<Stop, QueryError> {
    let mut stdout = attached
        .stdout()
        .ok_or_else(|| failure(shown, "the exec returned no output stream"))?;
    let mut stdin = attached
        .stdin()
        .ok_or_else(|| failure(shown, "the exec returned no input stream"))?;
    let mut buf = vec![0_u8; READ_CHUNK];
    loop {
        tokio::select! {
            read = stdout.read(&mut buf) => match read {
                Ok(0) | Err(_) => return Ok(Stop::Output),
                Ok(n) => io.output.bytes(buf.get(..n).unwrap_or_default()),
            },
            input = io.input.recv() => match input {
                None => return Ok(Stop::Closed),
                Some(TermInput::Bytes(bytes)) => {
                    if stdin.write_all(&bytes).await.is_err() || stdin.flush().await.is_err() {
                        return Ok(Stop::Output);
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

async fn run(
    cache: Arc<ClientCache>,
    request: ExecRequest,
    mut io: TermIo,
) -> Result<(), QueryError> {
    let shown = target_of(&request.target);
    let Some(namespace) = request.target.namespace.as_deref() else {
        return Err(failure(&shown, "a pod needs a namespace"));
    };
    if request.command.is_empty() {
        return Err(failure(&shown, "no command was given to run"));
    }
    let client = cache
        .get(&request.target.context.0)
        .await
        .map_err(|m| query_error(&shown, &m))?;
    let api: Api<Pod> = Api::namespaced(client, namespace);
    let name = request.target.name.as_str();
    wait_for_running(&api, name, &request.container, &shown).await?;
    let params = attach_params(&request.container);
    let mut attached = call(api.exec(name, request.command.clone(), &params))
        .await
        .map_err(|e| describe(&e, &shown))?;
    let mut size_tx = attached.terminal_size();
    if let Some(tx) = size_tx.as_mut() {
        let _ = tx.try_send(TerminalSize {
            width: request.size.cols,
            height: request.size.rows,
        });
    }
    let status = attached.take_status();
    io.output.opened();
    match pump(&mut attached, size_tx, &mut io, &shown).await? {
        // Dropping `attached` aborts the connection.
        Stop::Closed => Ok(()),
        Stop::Output => {
            // Join first: it lets the connection task finish and post its status.
            let _ended = attached.join().await;
            let status = match status {
                Some(status) => status.await,
                None => None,
            };
            let reason = match exit_reason(status.as_ref()) {
                Some(reason) => Some(reason),
                None => reason_without_status(&api, name).await,
            };
            if let Some(reason) = reason {
                io.output.ended(reason);
            }
            Ok(())
        }
    }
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
    use srelens_kube::k8s_openapi::serde_json::{self, json};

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
}
