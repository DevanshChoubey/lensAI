//! A pod's containers, commands run in one without a terminal, and debug containers.

use super::super::classify::query_error;
use super::super::kube_error::call;
use super::super::patch_actions::{FIELD_MANAGER, patch_outcome};
use super::super::terminal_exec::{Readiness, readiness};
use super::super::write_error::describe;
use crate::actions::target_of;
use crate::backend::BoxFuture;
use crate::ops::{DebugRequest, DebugStart, ExecEnd, ExecPipe, PodContainer, PodNow};
use crate::terminal::tidy;
use kubecortex_core::{ActionOutcome, ObjectRef, QueryError, QueryErrorKind, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::debug::ephemeral_patch;
use kubecortex_kube::k8s_openapi::api::core::v1::{ContainerStatus, Pod};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::Status;
use kubecortex_kube::k8s_openapi::serde_json::{Value, json};
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::{AttachParams, Patch, PatchParams};
use std::sync::Arc;
use std::time::Duration;

/// How long a debug container may take to start: its node may have to pull the image.
const DEBUG_START: Duration = Duration::from_mins(5);
/// How often its state is read meanwhile.
const DEBUG_POLL: Duration = Duration::from_secs(1);

fn failure(shown: &Target, message: &str) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: shown.clone(),
        message: message.to_owned(),
    }
}

async fn pods(cache: &ClientCache, pod: &ObjectRef) -> Result<Api<Pod>, Box<QueryError>> {
    let shown = target_of(pod);
    let namespace = pod
        .namespace
        .as_deref()
        .ok_or_else(|| Box::new(failure(&shown, "a pod needs a namespace")))?;
    let client = cache
        .get(&pod.context.0)
        .await
        .map_err(|m| Box::new(query_error(&shown, &m)))?;
    Ok(Api::namespaced(client, namespace))
}

/// A pod's containers: the main ones in order, then its sidecars.
pub(in super::super) fn containers_of(pod: &Pod) -> Vec<PodContainer> {
    let status = pod.status.as_ref();
    let runs = |statuses: Option<&Vec<ContainerStatus>>, name: &str| {
        statuses
            .into_iter()
            .flatten()
            .find(|s| s.name == name)
            .and_then(|s| s.state.as_ref())
            .is_some_and(|s| s.running.is_some())
    };
    let spec = pod.spec.as_ref();
    let main = spec
        .into_iter()
        .flat_map(|s| &s.containers)
        .map(|c| PodContainer {
            running: runs(status.and_then(|s| s.container_statuses.as_ref()), &c.name),
            name: c.name.clone(),
        });
    let sidecars = spec
        .into_iter()
        .flat_map(|s| s.init_containers.iter().flatten())
        .filter(|c| c.restart_policy.as_deref() == Some("Always"))
        .map(|c| PodContainer {
            running: runs(
                status.and_then(|s| s.init_container_statuses.as_ref()),
                &c.name,
            ),
            name: c.name.clone(),
        });
    main.chain(sidecars).collect()
}

/// The parts of a pod the copy and debug dialogs need.
pub(super) fn now_of(pod: &Pod) -> PodNow {
    PodNow {
        uid: pod.metadata.uid.clone().unwrap_or_default(),
        resource_version: pod.metadata.resource_version.clone().unwrap_or_default(),
        containers: containers_of(pod),
        debug_containers: pod
            .spec
            .as_ref()
            .into_iter()
            .flat_map(|s| s.ephemeral_containers.iter().flatten())
            .map(|c| c.name.clone())
            .collect(),
    }
}

pub(in super::super) fn pod_now(
    cache: Arc<ClientCache>,
    pod: &ObjectRef,
) -> BoxFuture<Result<PodNow, QueryError>> {
    let pod = pod.clone();
    Box::pin(async move {
        let api = pods(&cache, &pod).await.map_err(|e| *e)?;
        let shown = target_of(&pod);
        let found = call(api.get(&pod.name))
            .await
            .map_err(|e| e.to_query_error(&shown))?;
        let now = now_of(&found);
        if now.uid.is_empty() || now.resource_version.is_empty() {
            let text = "the server returned the pod without a uid or version";
            return Err(failure(&shown, text));
        }
        Ok(now)
    })
}

/// How a command ended, from the exec protocol's status channel.
pub(super) fn end_of(status: Option<&Status>) -> ExecEnd {
    let Some(status) = status else {
        return ExecEnd::Lost;
    };
    if status.status.as_deref() == Some("Success") {
        return ExecEnd::Exited(0);
    }
    let code = status
        .details
        .iter()
        .flat_map(|d| d.causes.iter().flatten())
        .find(|c| c.reason.as_deref() == Some("ExitCode"))
        .and_then(|c| c.message.as_deref())
        .and_then(|m| m.trim().parse().ok());
    let said = status.message.clone().or_else(|| status.reason.clone());
    code.map_or_else(
        || {
            ExecEnd::NotStarted(tidy(
                &said.unwrap_or_else(|| "the command failed".to_owned()),
            ))
        },
        ExecEnd::Exited,
    )
}

pub(in super::super) fn exec_pipe(
    cache: Arc<ClientCache>,
    pod: &ObjectRef,
    container: &str,
    argv: Vec<String>,
    stdin: bool,
) -> BoxFuture<Result<ExecPipe, QueryError>> {
    let (pod, container) = (pod.clone(), container.to_owned());
    Box::pin(async move {
        let api = pods(&cache, &pod).await.map_err(|e| *e)?;
        let shown = target_of(&pod);
        let params = AttachParams::default()
            .container(container)
            .stdin(stdin)
            .stdout(true)
            .stderr(true)
            .tty(false);
        let mut attached = call(api.exec(&pod.name, argv, &params))
            .await
            .map_err(|e| describe(&e, &shown))?;
        let none = || failure(&shown, "the exec returned no output stream");
        let stdout = attached.stdout().ok_or_else(none)?;
        let stderr = attached.stderr().ok_or_else(none)?;
        let input = attached
            .stdin()
            .map(|w| -> Box<dyn tokio::io::AsyncWrite + Send + Unpin> { Box::new(w) });
        let status = attached.take_status();
        Ok(ExecPipe {
            stdout: Box::new(stdout),
            stderr: Box::new(stderr),
            stdin: input,
            end: Box::pin(async move {
                match status {
                    Some(status) => end_of(status.await.as_ref()),
                    None => ExecEnd::Lost,
                }
            }),
            guard: Box::new(attached),
        })
    })
}

/// The patch that adds the container, bound to the pod's version (rule A5).
pub(super) fn debug_body(request: &DebugRequest, name: &str, version: &str) -> Value {
    let mut body = ephemeral_patch(name, &request.image, request.sees.as_deref());
    if let Some(body) = body.as_object_mut() {
        body.insert("metadata".to_owned(), json!({"resourceVersion": version}));
    }
    body
}

pub(in super::super) fn add_debug_container(
    cache: Arc<ClientCache>,
    request: &DebugRequest,
    name: &str,
    resource_version: &str,
    dry_run: bool,
) -> BoxFuture<ActionOutcome> {
    let body = debug_body(request, name, resource_version);
    let (pod, name) = (request.pod.clone(), name.to_owned());
    let version = resource_version.to_owned();
    Box::pin(async move {
        let shown = target_of(&pod);
        if version.is_empty() {
            let text = "no resource version was confirmed, so nothing was changed";
            return ActionOutcome::Failed(failure(&shown, text));
        }
        let api = match pods(&cache, &pod).await {
            Ok(api) => api,
            Err(error) => return ActionOutcome::Failed(*error),
        };
        let params = PatchParams {
            dry_run,
            field_manager: Some(FIELD_MANAGER.to_owned()),
            ..PatchParams::default()
        };
        let patch = Patch::Strategic(&body);
        let answer = call(api.patch_ephemeral_containers(&pod.name, &params, &patch))
            .await
            .map(|_| ());
        let done = if dry_run {
            "the server accepts the container".to_owned()
        } else {
            format!("Debug container {name} was added to {}", pod.name)
        };
        patch_outcome(&shown, "pod", &pod.name, &version, answer, done)
    })
}

/// What a debug container's state means for the start. `None` is "not yet".
pub(super) fn start_of(pod: &Pod, container: &str) -> Option<DebugStart> {
    match readiness(pod, container) {
        Readiness::Running => Some(DebugStart::Running),
        Readiness::Gone(why) => Some(DebugStart::Failed(why)),
        Readiness::Waiting(Some(why))
            if [
                "ImagePullBackOff",
                "ErrImagePull",
                "InvalidImageName",
                "ErrImageNeverPull",
            ]
            .contains(&why.as_str()) =>
        {
            Some(DebugStart::CannotPull(why))
        }
        Readiness::Waiting(_) => None,
    }
}

pub(in super::super) fn debug_started(
    cache: Arc<ClientCache>,
    pod: &ObjectRef,
    container: &str,
) -> BoxFuture<DebugStart> {
    let (pod, container) = (pod.clone(), container.to_owned());
    Box::pin(async move {
        let api = match pods(&cache, &pod).await {
            Ok(api) => api,
            Err(error) => return DebugStart::Failed(error.message),
        };
        let wait = async {
            loop {
                match call(api.get(&pod.name)).await {
                    Ok(found) => {
                        if let Some(start) = start_of(&found, &container) {
                            return start;
                        }
                    }
                    Err(e) => {
                        return DebugStart::Failed(e.to_query_error(&target_of(&pod)).message);
                    }
                }
                tokio::time::sleep(DEBUG_POLL).await;
            }
        };
        tokio::time::timeout(DEBUG_START, wait)
            .await
            .unwrap_or_else(|_| {
                let minutes = DEBUG_START.as_secs() / 60;
                DebugStart::Failed(format!("It did not start within {minutes} minutes."))
            })
    })
}
