//! Debug (ephemeral) containers: what the user asks for, and how the start went.

use super::PodNow;
use kubecortex_core::ObjectRef;

/// The image the dialog suggests.
pub const DEFAULT_DEBUG_IMAGE: &str = "busybox:1.36";

/// A debug container to add to a running pod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugRequest {
    /// The pod.
    pub pod: ObjectRef,
    /// The image to run.
    pub image: String,
    /// The container whose processes it sees; `None` for its own only.
    pub sees: Option<String>,
}

/// How the start of an added debug container went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebugStart {
    /// It runs: a shell can be opened in it.
    Running,
    /// The node cannot pull the image; the kubelet's reason.
    CannotPull(String),
    /// It did not start, and why.
    Failed(String),
}

/// What is wrong with a request, found before any change.
pub(crate) fn check_request(request: &DebugRequest, pod: &PodNow) -> Option<String> {
    let image = request.image.as_str();
    if image.is_empty() || image.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Some("Write an image name without spaces, for example busybox:1.36".to_owned());
    }
    let sees = request.sees.as_deref()?;
    match pod.containers.iter().find(|c| c.name == sees) {
        None => Some(format!("the pod has no container called {sees}")),
        Some(c) if !c.running => Some(format!(
            "the container {sees} is not running, so it has no processes to see"
        )),
        Some(_) => None,
    }
}

/// The first free name `debugger-N`. Worked out from the pod, not from the clock (rule A7); a
/// debug container's name is never free again.
pub(crate) fn next_name(pod: &PodNow) -> String {
    let taken = |name: &str| {
        pod.debug_containers.iter().any(|n| n == name)
            || pod.containers.iter().any(|c| c.name == name)
    };
    // One more than the names there are, so one is always free.
    let names = pod
        .debug_containers
        .len()
        .saturating_add(pod.containers.len());
    (1..=names.saturating_add(1))
        .map(|n| format!("debugger-{n}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| "debugger".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::PodContainer;
    use kubecortex_core::{ContextId, ResourceKind};

    fn pod() -> PodNow {
        PodNow {
            uid: "u-1".into(),
            resource_version: "7".into(),
            containers: vec![
                PodContainer {
                    name: "api".into(),
                    running: true,
                },
                PodContainer {
                    name: "warmup".into(),
                    running: false,
                },
            ],
            debug_containers: vec!["debugger-1".into(), "debugger-3".into()],
        }
    }

    fn request(image: &str, sees: Option<&str>) -> DebugRequest {
        DebugRequest {
            pod: ObjectRef {
                context: ContextId("staging-eu".into()),
                namespace: Some("checkout".into()),
                kind: ResourceKind::Pod,
                name: "api-1".into(),
            },
            image: image.into(),
            sees: sees.map(str::to_owned),
        }
    }

    #[test]
    fn the_name_is_the_first_one_the_pod_has_not_used() {
        // derived: kubernetes.io/docs/concepts/workloads/pods/ephemeral-containers (read
        // 2026-12-05): an ephemeral container cannot be changed or removed, so its name stays
        // taken.
        assert_eq!(next_name(&pod()), "debugger-2");
    }

    #[test]
    fn a_bad_image_or_container_is_refused_before_any_call() {
        // derived: an image reference holds no white space; processes can only be shared with a
        // container that runs.
        assert_eq!(
            check_request(&request("busybox:1.36", Some("api")), &pod()),
            None
        );
        assert_eq!(check_request(&request("busybox:1.36", None), &pod()), None);
        for (image, sees) in [
            ("", None),
            ("busy box", None),
            ("b", Some("gone")),
            ("b", Some("warmup")),
        ] {
            assert!(
                check_request(&request(image, sees), &pod()).is_some(),
                "{image:?} {sees:?}"
            );
        }
    }
}
