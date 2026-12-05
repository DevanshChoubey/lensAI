//! A pod as the API server returned it, converted exactly into [`PodDetail`] (rules A1, A7, A8).
//!
//! The list row inside the detail comes from the same KubeCortex summary and the same converter as
//! the pods list, so the two cannot disagree (rule C5). Only the app containers
//! (`spec.containers`) are listed: `ContainerDetail` has no field that tells an init container
//! from an app one, and the row's ready count counts app containers only.

use super::convert::{RowError, pod_row, system_time};
use kubecortex_core::{
    ConditionStatus, ContainerDetail, ContainerState, OwnerRef, PodCondition, PodDetail,
};
use kubecortex_kube::k8s_openapi::api::core::v1::{
    ContainerState as KubeState, ContainerStatus, Pod, PodCondition as KubeCondition,
};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use kubecortex_kube::workloads::summarise_pod;
use std::time::SystemTime;

/// Converts `pod`. An unreadable restart count or time fails the whole read, naming the pod: a
/// guessed value would be a wrong number on screen (rule A1).
pub(super) fn pod_detail(pod: &Pod) -> Result<PodDetail, RowError> {
    let name = pod.metadata.name.clone().unwrap_or_default();
    let namespace = pod.metadata.namespace.clone().unwrap_or_default();
    let bad = |problem: String| RowError {
        kind: "Pod",
        name: format!("{namespace}/{name}"),
        problem,
    };
    let row = pod_row(&summarise_pod(pod.clone()))?;
    let statuses: &[ContainerStatus] = pod
        .status
        .as_ref()
        .and_then(|s| s.container_statuses.as_deref())
        .unwrap_or_default();
    let containers = pod
        .spec
        .iter()
        .flat_map(|spec| spec.containers.iter())
        .map(|c| {
            let status = statuses.iter().find(|s| s.name == c.name);
            container_detail(&c.name, c.image.as_deref().unwrap_or_default(), status)
        })
        .collect::<Result<Vec<_>, String>>()
        .map_err(&bad)?;
    let conditions = pod
        .status
        .iter()
        .flat_map(|s| s.conditions.iter().flatten())
        .map(condition)
        .collect();
    Ok(PodDetail {
        row,
        labels: pod.metadata.labels.clone().unwrap_or_default(),
        annotations: pod.metadata.annotations.clone().unwrap_or_default(),
        containers,
        conditions,
        owner: pod
            .metadata
            .owner_references
            .iter()
            .flatten()
            .find(|o| o.controller == Some(true))
            .map(|o| OwnerRef {
                kind: o.kind.clone(),
                name: o.name.clone(),
            }),
        pod_ip: pod
            .status
            .as_ref()
            .and_then(|s| s.pod_ip.clone())
            .filter(|ip| !ip.is_empty()),
        qos_class: pod.status.as_ref().and_then(|s| s.qos_class.clone()),
        service_account: pod
            .spec
            .as_ref()
            .and_then(|s| s.service_account_name.clone()),
    })
}

fn container_detail(
    name: &str,
    image: &str,
    status: Option<&ContainerStatus>,
) -> Result<ContainerDetail, String> {
    let Some(status) = status else {
        // The kubelet has not reported this container yet: its state is not known.
        return Ok(ContainerDetail {
            name: name.to_owned(),
            image: image.to_owned(),
            ready: false,
            restarts: 0,
            state: ContainerState::Unknown,
            last_termination: None,
        });
    };
    let restarts = u32::try_from(status.restart_count).map_err(|_| {
        format!(
            "container {name}: restart count {} is negative",
            status.restart_count
        )
    })?;
    let state = match &status.state {
        Some(state) => container_state(state).map_err(|e| format!("container {name}: {e}"))?,
        None => ContainerState::Unknown,
    };
    let last_termination = match &status.last_state {
        Some(last) => Some(container_state(last).map_err(|e| format!("container {name}: {e}"))?)
            .filter(|known| *known != ContainerState::Unknown),
        None => None,
    };
    Ok(ContainerDetail {
        name: name.to_owned(),
        image: image.to_owned(),
        ready: status.ready,
        restarts,
        state,
        last_termination,
    })
}

/// The one set member of a `ContainerState` union. Nothing set is [`ContainerState::Unknown`].
fn container_state(state: &KubeState) -> Result<ContainerState, String> {
    if let Some(running) = &state.running {
        return Ok(ContainerState::Running {
            started: time(running.started_at.as_ref(), "start time")?,
        });
    }
    if let Some(waiting) = &state.waiting {
        return Ok(ContainerState::Waiting {
            reason: waiting.reason.clone().unwrap_or_default(),
            message: waiting.message.clone().unwrap_or_default(),
        });
    }
    if let Some(done) = &state.terminated {
        return Ok(ContainerState::Terminated {
            reason: done.reason.clone().unwrap_or_default(),
            exit_code: done.exit_code,
            finished: time(done.finished_at.as_ref(), "finish time")?,
        });
    }
    Ok(ContainerState::Unknown)
}

/// A timestamp, or an error naming `what` when it is before 1970 and so cannot be shown.
fn time(value: Option<&Time>, what: &str) -> Result<Option<SystemTime>, String> {
    match value {
        None => Ok(None),
        Some(Time(ts)) => system_time(*ts)
            .map(Some)
            .ok_or_else(|| format!("{what} {ts} is not a usable time")),
    }
}

fn condition(c: &KubeCondition) -> PodCondition {
    PodCondition {
        kind: c.type_.clone(),
        status: match c.status.as_str() {
            "True" => ConditionStatus::True,
            "False" => ConditionStatus::False,
            "Unknown" => ConditionStatus::Unknown,
            other => ConditionStatus::Other(other.to_owned()),
        },
        reason: c.reason.clone().unwrap_or_default(),
        message: c.message.clone().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{PodPhase, ReadyCount};
    use kubecortex_kube::k8s_openapi::serde_json::{Value, from_value, json};
    use std::time::{Duration, UNIX_EPOCH};

    // provenance of every fixture here: derived from the Kubernetes API reference (Pod v1,
    // https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/), read
    // 2026-11-29. Names, addresses and ids are fictional. Times: 2026-01-02T03:04:05Z is
    // 1_767_323_045 s after the epoch (hand derivation in `convert.rs`), and 03:05:05 is 60 s
    // later.
    fn pod_json() -> Value {
        json!({
            "apiVersion": "v1",
            "kind": "Pod",
            "metadata": {
                "name": "checkout-api-7d9f8-x2k4p",
                "namespace": "shop",
                "uid": "00000000-0000-4000-8000-000000000001",
                "resourceVersion": "48213",
                "creationTimestamp": "2026-01-02T03:04:05Z",
                "labels": {"tier": "backend", "app": "checkout-api"},
                "annotations": {"example.com/note": "canary"},
                "ownerReferences": [
                    {"apiVersion": "v1", "kind": "ConfigMap", "name": "not-the-controller",
                     "uid": "00000000-0000-4000-8000-000000000002"},
                    {"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": "checkout-api-7d9f8",
                     "uid": "00000000-0000-4000-8000-000000000003", "controller": true}
                ]
            },
            "spec": {
                "nodeName": "node-a",
                "serviceAccountName": "checkout",
                "containers": [
                    {"name": "api", "image": "registry.example.com/checkout-api:1.4.2"},
                    {"name": "proxy", "image": "registry.example.com/proxy:0.9"},
                    {"name": "late", "image": "registry.example.com/late:1"}
                ]
            },
            "status": {
                "phase": "Running",
                "podIP": "10.0.1.7",
                "qosClass": "Burstable",
                "conditions": [
                    {"type": "Ready", "status": "False", "reason": "ContainersNotReady",
                     "message": "containers with unready status: [api]"},
                    {"type": "PodScheduled", "status": "True"},
                    {"type": "Odd", "status": "Maybe"}
                ],
                "containerStatuses": [
                    {"name": "api", "image": "registry.example.com/checkout-api:1.4.2",
                     "imageID": "", "ready": false, "restartCount": 3,
                     "state": {"waiting": {"reason": "CrashLoopBackOff",
                                           "message": "back-off 40s restarting failed container"}},
                     "lastState": {"terminated": {"exitCode": 137, "reason": "OOMKilled",
                                                  "startedAt": "2026-01-02T03:04:05Z",
                                                  "finishedAt": "2026-01-02T03:05:05Z"}}},
                    {"name": "proxy", "image": "registry.example.com/proxy:0.9",
                     "imageID": "", "ready": true, "restartCount": 0,
                     "state": {"running": {"startedAt": "1970-01-01T00:01:00Z"}}}
                ]
            }
        })
    }

    fn detail(json: Value) -> Result<PodDetail, RowError> {
        pod_detail(&from_value::<Pod>(json).expect("fixture is a Pod"))
    }

    #[test]
    fn the_row_comes_from_the_same_converter_as_the_list() {
        let d = detail(pod_json()).expect("detail");
        assert_eq!(d.row.namespace, "shop");
        assert_eq!(d.row.name, "checkout-api-7d9f8-x2k4p");
        assert_eq!(d.row.phase, PodPhase::Running);
        assert_eq!(d.row.node.as_deref(), Some("node-a"));
        assert_eq!(d.row.restarts, 3);
        // One of the three spec containers is ready: the total is the spec's, as kubectl's.
        assert_eq!(d.row.ready, ReadyCount { ready: 1, total: 3 });
        assert_eq!(
            d.row.created,
            Some(UNIX_EPOCH + Duration::from_secs(1_767_323_045))
        );
    }

    #[test]
    fn metadata_and_status_scalars_are_copied() {
        let d = detail(pod_json()).expect("detail");
        let labels: Vec<(&str, &str)> = d
            .labels
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        // BTreeMap order (rule A7): "app" before "tier".
        assert_eq!(labels, [("app", "checkout-api"), ("tier", "backend")]);
        assert_eq!(
            d.annotations.get("example.com/note").map(String::as_str),
            Some("canary")
        );
        assert_eq!(d.pod_ip.as_deref(), Some("10.0.1.7"));
        assert_eq!(d.qos_class.as_deref(), Some("Burstable"));
        assert_eq!(d.service_account.as_deref(), Some("checkout"));
    }

    #[test]
    fn the_owner_is_the_controller_not_the_first_reference() {
        // provenance: OwnerReference.controller ("If true, this reference points to the managing
        // controller") in the Pod v1 / ObjectMeta reference.
        let d = detail(pod_json()).expect("detail");
        assert_eq!(
            d.owner,
            Some(OwnerRef {
                kind: "ReplicaSet".to_owned(),
                name: "checkout-api-7d9f8".to_owned()
            })
        );
        let mut no_controller = pod_json();
        no_controller["metadata"]["ownerReferences"][1]["controller"] = json!(false);
        assert_eq!(detail(no_controller).expect("detail").owner, None);
    }

    #[test]
    fn containers_carry_state_last_termination_and_restarts() {
        let d = detail(pod_json()).expect("detail");
        let names: Vec<&str> = d.containers.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["api", "proxy", "late"]);
        let api = &d.containers[0];
        assert_eq!(api.image, "registry.example.com/checkout-api:1.4.2");
        assert!(!api.ready);
        assert_eq!(api.restarts, 3);
        assert_eq!(
            api.state,
            ContainerState::Waiting {
                reason: "CrashLoopBackOff".to_owned(),
                message: "back-off 40s restarting failed container".to_owned()
            }
        );
        assert_eq!(
            api.last_termination,
            Some(ContainerState::Terminated {
                reason: "OOMKilled".to_owned(),
                exit_code: 137,
                finished: Some(UNIX_EPOCH + Duration::from_secs(1_767_323_105)),
            })
        );
        let proxy = &d.containers[1];
        assert!(proxy.ready);
        assert_eq!(
            proxy.state,
            ContainerState::Running {
                started: Some(UNIX_EPOCH + Duration::from_secs(60))
            }
        );
        assert_eq!(proxy.last_termination, None);
    }

    #[test]
    fn a_container_the_kubelet_has_not_reported_is_unknown_not_waiting() {
        // provenance: derived from rule A1: no status means no known state.
        let d = detail(pod_json()).expect("detail");
        let late = &d.containers[2];
        assert_eq!(late.state, ContainerState::Unknown);
        assert!(!late.ready);
        assert_eq!(late.restarts, 0);
    }

    #[test]
    fn conditions_keep_unknown_status_text() {
        // provenance: PodCondition.status is "True", "False" or "Unknown" in the reference; any
        // other text is kept in the open variant.
        let d = detail(pod_json()).expect("detail");
        let summary: Vec<(&str, &ConditionStatus)> = d
            .conditions
            .iter()
            .map(|c| (c.kind.as_str(), &c.status))
            .collect();
        assert_eq!(
            summary,
            [
                ("Ready", &ConditionStatus::False),
                ("PodScheduled", &ConditionStatus::True),
                ("Odd", &ConditionStatus::Other("Maybe".to_owned())),
            ]
        );
        assert_eq!(d.conditions[0].reason, "ContainersNotReady");
        assert_eq!(d.conditions[1].reason, "");
    }

    #[test]
    fn a_negative_restart_count_fails_the_read_naming_the_pod() {
        // provenance: derived from rule A1: restartCount is int32 in the reference, and a
        // negative count cannot be shown.
        let mut bad = pod_json();
        bad["status"]["containerStatuses"][0]["restartCount"] = json!(-1);
        let error = detail(bad).expect_err("negative");
        assert!(
            error.to_string().contains("shop/checkout-api-7d9f8-x2k4p"),
            "{error}"
        );
    }

    #[test]
    fn a_time_before_1970_fails_the_read() {
        // provenance: derived from rule A1, as for list rows: no container started in 1969.
        let mut bad = pod_json();
        bad["status"]["containerStatuses"][1]["state"]["running"]["startedAt"] =
            json!("1969-12-31T23:59:59Z");
        assert!(detail(bad).is_err());
    }

    #[test]
    fn a_minimal_pending_pod_has_no_optional_parts() {
        // provenance: derived from the Pod v1 reference: every field below is optional.
        let d = detail(json!({
            "apiVersion": "v1", "kind": "Pod",
            "metadata": {"name": "p", "namespace": "shop"},
            "spec": {"containers": [{"name": "c", "image": "registry.example.com/c:1"}]}
        }))
        .expect("detail");
        assert!(d.labels.is_empty() && d.annotations.is_empty());
        assert_eq!(d.owner, None);
        assert_eq!(d.pod_ip, None);
        assert_eq!(d.qos_class, None);
        assert_eq!(d.service_account, None);
        assert_eq!(d.conditions.len(), 0);
        assert_eq!(d.containers.len(), 1);
        assert_eq!(d.containers[0].state, ContainerState::Unknown);
    }
}
