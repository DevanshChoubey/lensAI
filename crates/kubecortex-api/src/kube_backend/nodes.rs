//! The node watch: raw `core/v1` Nodes as [`NodeRow`]s (rules A1, A7, A8).
//!
//! KubeCortex's `NodeSummary` flattens roles into text, drops the cordon taint, reads the pod
//! count through a float and carries no conditions or zone, so this module watches the objects
//! themselves (see `raw_watch`).

use super::convert::{RowError, system_time};
use super::raw_watch::{Converted, Key, run};
use crate::backend::{BoxFuture, WatchSink};
use kubecortex_core::{
    ConditionStatus, ContextId, NodeCondition, NodePressure, NodeReady, NodeRow, NodeTaint,
    TaintEffect, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::{Node, NodeCondition as KubeCondition};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use kubecortex_kube::kube::Api;
use std::sync::Arc;
use std::time::SystemTime;

const ROLE_PREFIX: &str = "node-role.kubernetes.io/";
const ZONE_LABEL: &str = "topology.kubernetes.io/zone";

pub(super) fn watch_nodes(
    cache: Arc<ClientCache>,
    context: ContextId,
    sink: WatchSink<NodeRow>,
) -> BoxFuture {
    let target = Target {
        context: context.clone(),
        namespace: None,
        kind: "Node".to_owned(),
        name: None,
    };
    Box::pin(async move {
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => {
                sink.failed(super::classify::query_error(&target, &message));
                return;
            }
        };
        run(Api::<Node>::all(client), convert, target, sink).await;
    })
}

/// A node's key and row; a node that cannot be converted exactly carries its error.
pub(super) fn convert(node: &Node) -> Converted<NodeRow> {
    let name = node.metadata.name.clone().unwrap_or_default();
    let key: Key = (String::new(), name.clone());
    let row = node_row(node).map_err(|problem| RowError {
        kind: "Node",
        name,
        problem,
    });
    (key, row)
}

fn time(value: Option<&Time>, what: &str) -> Result<Option<SystemTime>, String> {
    match value {
        None => Ok(None),
        Some(Time(ts)) => system_time(*ts)
            .map(Some)
            .ok_or_else(|| format!("{what} {ts} is not a usable time")),
    }
}

fn condition(c: &KubeCondition) -> Result<NodeCondition, String> {
    Ok(NodeCondition {
        kind: c.type_.clone(),
        status: match c.status.as_str() {
            "True" => ConditionStatus::True,
            "False" => ConditionStatus::False,
            "Unknown" => ConditionStatus::Unknown,
            other => ConditionStatus::Other(other.to_owned()),
        },
        reason: c.reason.clone().unwrap_or_default(),
        message: c.message.clone().unwrap_or_default(),
        last_transition: time(c.last_transition_time.as_ref(), "condition transition time")?,
    })
}

fn taint_effect(text: &str) -> TaintEffect {
    match text {
        "NoSchedule" => TaintEffect::NoSchedule,
        "PreferNoSchedule" => TaintEffect::PreferNoSchedule,
        "NoExecute" => TaintEffect::NoExecute,
        other => TaintEffect::Other(other.to_owned()),
    }
}

/// `status.allocatable.pods` is a plain integer quantity (a pod count). Anything else, such as
/// a fraction or a suffix, is refused rather than rounded. Absent is `None`: the kubelet has not
/// reported allocatable yet.
fn allocatable_pods(node: &Node) -> Result<Option<u32>, String> {
    let quantity = node
        .status
        .as_ref()
        .and_then(|s| s.allocatable.as_ref())
        .and_then(|a| a.get("pods"));
    match quantity {
        None => Ok(None),
        Some(q) => {
            q.0.parse::<u32>()
                .map(Some)
                .map_err(|_| format!("allocatable pods {:?} is not a whole number", q.0))
        }
    }
}

/// `status.allocatable.<resource>` as an exact integer through `parse`, rounded up (rule A8).
/// Absent is `None`; a quantity that is not exact is refused rather than guessed.
fn allocatable_quantity(
    node: &Node,
    resource: &str,
    parse: fn(&str) -> Result<u64, kubecortex_core::QuantityError>,
) -> Result<Option<u64>, String> {
    let quantity = node
        .status
        .as_ref()
        .and_then(|s| s.allocatable.as_ref())
        .and_then(|a| a.get(resource));
    match quantity {
        None => Ok(None),
        Some(q) => parse(&q.0)
            .map(Some)
            .map_err(|e| format!("allocatable {resource} {:?}: {e}", q.0)),
    }
}

/// The row for one node. The error is the problem, without the node's name (the caller adds
/// it).
pub(super) fn node_row(node: &Node) -> Result<NodeRow, String> {
    let name = node.metadata.name.clone().ok_or("it has no name")?;
    let status = node.status.as_ref();
    let conditions = status
        .and_then(|s| s.conditions.as_ref())
        .map(|list| list.iter().map(condition).collect::<Result<Vec<_>, _>>())
        .transpose()?
        .unwrap_or_default();
    let labels = node.metadata.labels.as_ref();
    // Labels are a sorted map, so roles come out sorted (rule A7).
    let roles = labels.map_or_default(|l| {
        l.keys()
            .filter_map(|k| k.strip_prefix(ROLE_PREFIX))
            .filter(|role| !role.is_empty())
            .map(str::to_owned)
            .collect()
    });
    let spec = node.spec.as_ref();
    let taints = spec.and_then(|s| s.taints.as_ref()).map_or_default(|list| {
        list.iter()
            .map(|t| NodeTaint {
                key: t.key.clone(),
                value: t.value.clone().unwrap_or_default(),
                effect: taint_effect(&t.effect),
            })
            .collect()
    });
    Ok(NodeRow {
        name,
        ready: NodeReady::from_conditions(&conditions),
        roles,
        unschedulable: spec.and_then(|s| s.unschedulable).unwrap_or(false),
        // `None` until the kubelet has reported `status.nodeInfo`.
        kubelet_version: status
            .and_then(|s| s.node_info.as_ref())
            .map(|i| i.kubelet_version.clone()),
        internal_ip: status
            .and_then(|s| s.addresses.as_ref())
            .and_then(|a| a.iter().find(|a| a.type_ == "InternalIP"))
            .map(|a| a.address.clone()),
        zone: labels.and_then(|l| l.get(ZONE_LABEL)).cloned(),
        allocatable_pods: allocatable_pods(node)?,
        allocatable_cpu_millis: allocatable_quantity(
            node,
            "cpu",
            kubecortex_core::parse_cpu_millis,
        )?,
        allocatable_memory_bytes: allocatable_quantity(
            node,
            "memory",
            kubecortex_core::parse_bytes,
        )?,
        taints,
        pressures: NodePressure::active(&conditions),
        conditions,
        created: time(node.metadata.creation_timestamp.as_ref(), "creation time")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_kube::k8s_openapi::serde_json::{Value, from_value, json};
    use std::time::{Duration, UNIX_EPOCH};

    // provenance of every fixture here: derived from the Kubernetes API reference for core/v1
    // Node (https://kubernetes.io/docs/reference/kubernetes-api/cluster-resources/node-v1/) and
    // the well-known labels page (topology.kubernetes.io/zone, node-role.kubernetes.io/*), via
    // the field docs of k8s-openapi 0.28 (read offline 2026-11-29; the web pages were not
    // re-fetched). Names and addresses are fictional (10.0.0.0/8). Time 2026-01-02T03:04:05Z is
    // 1_767_323_045 s after the epoch.
    fn node_json() -> Value {
        json!({
            "apiVersion": "v1",
            "kind": "Node",
            "metadata": {
                "name": "node-a",
                "creationTimestamp": "2026-01-02T03:04:05Z",
                "labels": {
                    "node-role.kubernetes.io/worker": "",
                    "node-role.kubernetes.io/control-plane": "",
                    "node-role.kubernetes.io/": "",
                    "topology.kubernetes.io/zone": "zone-1",
                    "kubernetes.io/hostname": "node-a"
                }
            },
            "spec": {
                "unschedulable": true,
                "taints": [
                    {"key": "node.kubernetes.io/unschedulable", "effect": "NoSchedule"},
                    {"key": "dedicated", "value": "ml", "effect": "NoExecute"},
                    {"key": "odd", "effect": "Mystery"}
                ]
            },
            "status": {
                "allocatable": {"pods": "110", "cpu": "4"},
                "nodeInfo": {
                    "kubeletVersion": "v1.31.2",
                    "architecture": "amd64", "bootID": "b", "containerRuntimeVersion": "c",
                    "kernelVersion": "k", "kubeProxyVersion": "p", "machineID": "m",
                    "operatingSystem": "linux", "osImage": "o", "systemUUID": "s"
                },
                "addresses": [
                    {"type": "Hostname", "address": "node-a"},
                    {"type": "InternalIP", "address": "10.0.0.7"}
                ],
                "conditions": [
                    {"type": "Ready", "status": "Unknown", "reason": "NodeStatusUnknown",
                     "lastTransitionTime": "2026-01-02T03:04:05Z"},
                    {"type": "MemoryPressure", "status": "True"},
                    {"type": "DiskPressure", "status": "False"}
                ]
            }
        })
    }

    fn row(json: Value) -> Result<NodeRow, RowError> {
        convert(&from_value::<Node>(json).expect("fixture is a Node")).1
    }

    #[test]
    fn every_field_is_read_from_the_object() {
        let r = row(node_json()).expect("row");
        assert_eq!(r.name, "node-a");
        // Roles are the label suffixes, sorted; the empty suffix is not a role.
        assert_eq!(r.roles, ["control-plane", "worker"]);
        assert!(r.unschedulable);
        assert_eq!(r.kubelet_version.as_deref(), Some("v1.31.2"));
        assert_eq!(r.internal_ip.as_deref(), Some("10.0.0.7"));
        assert_eq!(r.zone.as_deref(), Some("zone-1"));
        assert_eq!(r.allocatable_pods, Some(110));
        // provenance: the fixture above sets allocatable cpu "4" (cores): 4 * 1000 = 4000 millicores;
        // it sets no memory.
        assert_eq!(r.allocatable_cpu_millis, Some(4000));
        assert_eq!(r.allocatable_memory_bytes, None);
        assert_eq!(
            r.created,
            Some(UNIX_EPOCH + Duration::from_secs(1_767_323_045))
        );
    }

    #[test]
    fn readiness_and_pressures_come_from_the_conditions() {
        let r = row(node_json()).expect("row");
        assert_eq!(r.ready, NodeReady::Unknown);
        assert_eq!(r.pressures, [NodePressure::Memory]);
        assert_eq!(r.conditions.len(), 3);
        assert_eq!(r.conditions[0].reason, "NodeStatusUnknown");
        assert_eq!(
            r.conditions[0].last_transition,
            Some(UNIX_EPOCH + Duration::from_secs(1_767_323_045))
        );
    }

    #[test]
    fn taints_keep_order_values_and_unknown_effects() {
        let r = row(node_json()).expect("row");
        let got: Vec<(&str, &str, &TaintEffect)> = r
            .taints
            .iter()
            .map(|t| (t.key.as_str(), t.value.as_str(), &t.effect))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "node.kubernetes.io/unschedulable",
                    "",
                    &TaintEffect::NoSchedule
                ),
                ("dedicated", "ml", &TaintEffect::NoExecute),
                ("odd", "", &TaintEffect::Other("Mystery".to_owned())),
            ]
        );
    }

    #[test]
    fn a_node_that_has_not_reported_has_no_optional_parts() {
        let j = json!({"apiVersion": "v1", "kind": "Node", "metadata": {"name": "node-new"}});
        let r = row(j).expect("row");
        assert_eq!(r.ready, NodeReady::Unknown);
        assert!(!r.unschedulable);
        assert_eq!((r.kubelet_version, r.allocatable_pods), (None, None));
        assert_eq!((r.internal_ip, r.zone, r.created), (None, None, None));
        assert!(r.roles.is_empty() && r.taints.is_empty() && r.pressures.is_empty());
    }

    #[test]
    fn a_pod_count_that_is_not_a_whole_number_fails_naming_the_node() {
        for bad in ["1.5", "110k", "-1", ""] {
            let mut j = node_json();
            j["status"]["allocatable"]["pods"] = json!(bad);
            let e = row(j).expect_err("must fail");
            assert_eq!(e.name, "node-a");
            assert!(e.problem.contains("not a whole number"), "{e}");
        }
    }

    #[test]
    fn allocatable_cpu_and_memory_are_exact_integers() {
        // provenance: derived from the Kubernetes quantity grammar: "3920m" is 3920 millicores,
        // "16Gi" is 16 * 2^30 = 17179869184 bytes, "15884164Ki" is 15884164 * 1024 =
        // 16265383936 bytes. Task P checked that `node_row` already fills both fields.
        let mut j = node_json();
        j["status"]["allocatable"] = json!({"pods": "110", "cpu": "3920m", "memory": "16Gi"});
        let r = row(j).expect("row");
        assert_eq!(r.allocatable_cpu_millis, Some(3920));
        assert_eq!(r.allocatable_memory_bytes, Some(17_179_869_184));
        let mut j = node_json();
        j["status"]["allocatable"] = json!({"memory": "15884164Ki"});
        assert_eq!(
            row(j).expect("row").allocatable_memory_bytes,
            Some(16_265_383_936)
        );
        let mut j = node_json();
        j["status"]["allocatable"]["memory"] = json!("lots");
        let e = row(j).expect_err("a bad quantity fails the row");
        assert_eq!(e.name, "node-a");
    }

    #[test]
    fn a_condition_time_before_1970_fails_the_update() {
        let mut j = node_json();
        j["status"]["conditions"][0]["lastTransitionTime"] = json!("1969-12-31T23:59:59Z");
        assert!(
            row(j)
                .expect_err("fail")
                .problem
                .contains("not a usable time")
        );
    }

    #[test]
    fn the_key_is_the_node_name_with_no_namespace() {
        let n: Node = from_value(node_json()).expect("node");
        assert_eq!(convert(&n).0, (String::new(), "node-a".to_owned()));
    }
}
