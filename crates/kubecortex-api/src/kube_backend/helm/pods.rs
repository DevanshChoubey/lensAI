//! The "pods failing" count of a release row (rules A1, A2, D7).
//!
//! Helm's storage holds no pod status, so the count is a join: the workloads the newest
//! revision's manifest names (Deployments, `StatefulSets` and `DaemonSets`) against what the
//! cluster says of them now. Anything the join cannot see makes the count unknown (`None`): a
//! manifest that does not parse, a workload of another API version, a workload that is not in the
//! cluster, a namespace the user may not read. A count nobody read is never zero.

use super::manifest::parse;
use crate::kube_backend::kube_error::call;
use crate::kube_backend::topology::{convert_daemon_set, convert_deployment, convert_stateful_set};
use futures::StreamExt as _;
use kubecortex_core::{ReleaseList, WorkloadKind};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::ListParams;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};

/// A workload a manifest names: kind, namespace and name.
pub(super) type Workload = (WorkloadKind, String, String);

/// What the cluster says of workloads: `(desired, ready)` pods.
pub(super) type Live = BTreeMap<Workload, (u32, u32)>;

/// The workloads of `manifest`, in a namespace of `release_namespace` when the object names
/// none (Helm installs into the release's namespace). `None` when the manifest is not readable
/// as objects or a workload is of an API version this join does not read.
pub(super) fn workloads_of(manifest: &str, release_namespace: &str) -> Option<Vec<Workload>> {
    let objects = parse(manifest).ok()?;
    let mut found = Vec::new();
    for (key, value) in &objects {
        let kind = match key.kind.as_str() {
            "Deployment" => WorkloadKind::Deployment,
            "StatefulSet" => WorkloadKind::StatefulSet,
            "DaemonSet" => WorkloadKind::DaemonSet,
            _ => continue,
        };
        if value.get("apiVersion").and_then(Value::as_str) != Some("apps/v1") {
            return None;
        }
        let namespace = key
            .namespace
            .clone()
            .unwrap_or_else(|| release_namespace.to_owned());
        found.push((kind, namespace, key.name.clone()));
    }
    Some(found)
}

/// How many pods of `workloads` are not ready: each one's desired count minus its ready count,
/// never below zero (a surge can have more ready than desired). `None` when one of them is not in
/// `live`. No workloads is `Some(0)`: the release runs no pods of its own.
pub(super) fn failing(workloads: &[Workload], live: &Live) -> Option<u32> {
    let mut total = 0_u32;
    for workload in workloads {
        let (desired, ready) = *live.get(workload)?;
        total = total.saturating_add(desired.saturating_sub(ready));
    }
    Some(total)
}

/// The workloads of each release's newest revision, by `(namespace, name)`; `None` is unreadable.
pub(super) type Named = BTreeMap<(String, String), Option<Vec<Workload>>>;

/// Fills `pods_failing` of every row of `list` from the cluster. A namespace that cannot be read
/// leaves its releases at `None`.
pub(super) async fn fill(
    cache: &ClientCache,
    context: &str,
    list: &mut ReleaseList,
    named: &Named,
) {
    let namespaces: BTreeSet<String> = named
        .values()
        .flatten()
        .flatten()
        .map(|(_, namespace, _)| namespace.clone())
        .collect();
    let reads: Vec<(String, Option<Live>)> = futures::stream::iter(namespaces)
        .map(|namespace| async move {
            let read = live_in(cache, context, &namespace).await;
            (namespace, read)
        })
        .buffer_unordered(READ_PARALLEL)
        .collect()
        .await;
    let mut live = Live::new();
    let mut unread = BTreeSet::new();
    for (namespace, read) in reads {
        match read {
            Some(found) => live.extend(found),
            None => {
                unread.insert(namespace);
            }
        }
    }
    for row in &mut list.rows {
        let workloads = named.get(&(row.namespace.clone(), row.name.clone()));
        row.pods_failing = workloads.and_then(Option::as_ref).and_then(|w| {
            if w.iter().any(|(_, namespace, _)| unread.contains(namespace)) {
                return None;
            }
            failing(w, &live)
        });
    }
}

/// Namespaces read at once.
const READ_PARALLEL: usize = 8;

/// What the cluster says of the workloads of one namespace, or `None` when any of the three
/// lists failed (forbidden, a dropped connection, a row that does not convert): a partial answer
/// would make a missing workload look absent.
async fn live_in(cache: &ClientCache, context: &str, namespace: &str) -> Option<Live> {
    let client = cache.get(context).await.ok()?;
    let params = ListParams::default();
    let deployments: Api<Deployment> = Api::namespaced(client.clone(), namespace);
    let stateful: Api<StatefulSet> = Api::namespaced(client.clone(), namespace);
    let daemons: Api<DaemonSet> = Api::namespaced(client, namespace);
    let (d, s, n) = futures::join!(
        call(deployments.list(&params)),
        call(stateful.list(&params)),
        call(daemons.list(&params)),
    );
    let (d, s, n) = (d.ok()?, s.ok()?, n.ok()?);
    let mut live = Live::new();
    let converted = d
        .items
        .iter()
        .map(convert_deployment)
        .chain(s.items.iter().map(convert_stateful_set))
        .chain(n.items.iter().map(convert_daemon_set));
    for (_, input) in converted {
        // A row that does not convert is left out, so a release naming it is unknown.
        if let Ok(w) = input {
            live.insert((w.kind, w.namespace, w.name), (w.desired, w.ready));
        }
    }
    Some(live)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(kind: WorkloadKind, namespace: &str, name: &str) -> Workload {
        (kind, namespace.to_owned(), name.to_owned())
    }

    #[test]
    fn the_workloads_of_a_manifest_are_its_apps_v1_workloads_in_the_release_namespace() {
        // derived: Helm renders every object of a chart; a namespaced object without a
        // namespace lands in the release's namespace. Only Deployment, StatefulSet and DaemonSet
        // count; a Service or a ConfigMap runs no pods.
        let manifest = "\
apiVersion: v1
kind: Service
metadata:
  name: gw
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: gw
---
apiVersion: apps/v1
kind: StatefulSet
metadata:
  name: db
  namespace: data
---
apiVersion: apps/v1
kind: DaemonSet
metadata:
  name: agent
";
        assert_eq!(
            workloads_of(manifest, "payments"),
            Some(vec![
                w(WorkloadKind::DaemonSet, "payments", "agent"),
                w(WorkloadKind::Deployment, "payments", "gw"),
                w(WorkloadKind::StatefulSet, "data", "db"),
            ])
        );
        assert_eq!(workloads_of("", "payments"), Some(Vec::new()));
    }

    #[test]
    fn a_manifest_that_does_not_parse_or_names_another_api_version_is_unknown() {
        // derived from rule A1: what the join cannot read is `None`, not an empty list.
        assert_eq!(workloads_of("kind: [", "p"), None);
        let old = "apiVersion: extensions/v1beta1\nkind: Deployment\nmetadata:\n  name: gw\n";
        assert_eq!(workloads_of(old, "p"), None);
    }

    #[test]
    fn failing_pods_are_desired_minus_ready_per_workload_and_never_negative() {
        // derived: payments-gateway wants 3 pods and 1 is ready, so 2 fail (the mock's "1 of 3
        // ready" and its "2 pods" CrashLoopBackOff); a StatefulSet 2 of 2 adds none; a DaemonSet
        // with 5 ready of 4 desired (a node just left) adds none rather than minus one.
        let mut live = Live::new();
        live.insert(w(WorkloadKind::Deployment, "payments", "gw"), (3, 1));
        live.insert(w(WorkloadKind::StatefulSet, "payments", "db"), (2, 2));
        live.insert(w(WorkloadKind::DaemonSet, "payments", "agent"), (4, 5));
        let all = [
            w(WorkloadKind::Deployment, "payments", "gw"),
            w(WorkloadKind::StatefulSet, "payments", "db"),
            w(WorkloadKind::DaemonSet, "payments", "agent"),
        ];
        assert_eq!(failing(&all, &live), Some(2));
        assert_eq!(failing(&all[1..], &live), Some(0));
    }

    #[test]
    fn a_workload_the_cluster_does_not_show_makes_the_count_unknown() {
        // derived from rule A1: a missing Deployment is not "zero failing".
        let live = Live::new();
        assert_eq!(
            failing(&[w(WorkloadKind::Deployment, "payments", "gw")], &live),
            None
        );
        assert_eq!(failing(&[], &live), Some(0));
    }
}
