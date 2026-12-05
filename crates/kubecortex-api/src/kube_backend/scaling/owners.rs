//! Which workload a pod belongs to, from `metadata.ownerReferences` only (rule A1; never from
//! names): Pod, then `ReplicaSet`, then `Deployment` (or `Rollout`), or Pod then `StatefulSet`.

use kubecortex_core::{Known, OwnerLink, ScalableKind, WorkloadRef};

/// The end of an owner chain.
pub(super) struct Resolved {
    /// The workload, when the chain reached one.
    pub(super) controller: Option<WorkloadRef>,
    /// The path walked, or why it stopped.
    pub(super) path: String,
}

/// What a `ReplicaSet` lookup found.
pub(super) enum ReplicaSetRead {
    /// Its owner references.
    Owners(Vec<OwnerLink>),
    /// It could not be read, and why.
    Unreadable(String),
}

fn controller(owners: &[OwnerLink]) -> Option<&OwnerLink> {
    owners.iter().find(|o| o.controller)
}

fn of_owner(namespace: &str, o: &OwnerLink) -> Result<WorkloadRef, String> {
    match ScalableKind::from_target(&o.api_version, &o.kind) {
        Known::Value(kind) => Ok(WorkloadRef {
            kind,
            namespace: namespace.to_owned(),
            name: o.name.clone(),
        }),
        Known::Unsupported { reason } => Err(reason),
    }
}

/// The workload at the end of the pod's owner chain and the path walked (or why it stopped).
/// `replica_set` is asked only when the pod's controller is a `ReplicaSet`.
pub(super) fn resolve(
    namespace: &str,
    pod_owners: &[OwnerLink],
    replica_set: impl FnOnce(&str) -> ReplicaSetRead,
) -> Resolved {
    let Some(first) = controller(pod_owners) else {
        return Resolved {
            controller: None,
            path: "the pod has no controller owner reference".to_owned(),
        };
    };
    let is_rs = first.kind == "ReplicaSet" && first.api_version.starts_with("apps/");
    if !is_rs {
        return match of_owner(namespace, first) {
            Ok(w) => Resolved {
                path: format!("Pod to {} {}", first.kind, first.name),
                controller: Some(w),
            },
            Err(reason) => Resolved {
                controller: None,
                path: format!("Pod to {} {}: {reason}", first.kind, first.name),
            },
        };
    }
    match replica_set(&first.name) {
        ReplicaSetRead::Unreadable(why) => Resolved {
            controller: None,
            path: format!(
                "Pod to ReplicaSet {}: the ReplicaSet could not be read: {why}",
                first.name
            ),
        },
        ReplicaSetRead::Owners(owners) => match controller(&owners) {
            None => Resolved {
                controller: Some(WorkloadRef {
                    kind: ScalableKind::ReplicaSet,
                    namespace: namespace.to_owned(),
                    name: first.name.clone(),
                }),
                path: format!("Pod to ReplicaSet {} (it has no owner)", first.name),
            },
            Some(o) => match of_owner(namespace, o) {
                Ok(w) => Resolved {
                    path: format!("Pod to ReplicaSet {} to {} {}", first.name, o.kind, o.name),
                    controller: Some(w),
                },
                Err(reason) => Resolved {
                    controller: None,
                    path: format!(
                        "Pod to ReplicaSet {} to {} {}: {reason}",
                        first.name, o.kind, o.name
                    ),
                },
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(api: &str, kind: &str, name: &str, controller: bool) -> OwnerLink {
        OwnerLink {
            api_version: api.into(),
            kind: kind.into(),
            name: name.into(),
            controller,
        }
    }

    #[test]
    fn a_pod_reaches_its_deployment_through_the_replica_set() {
        // derived: Kubernetes "Garbage Collection" / "ownerReferences": a Deployment owns a
        // ReplicaSet which owns its Pods, each reference marked controller=true.
        let got = resolve(
            "checkout",
            &[owner("apps/v1", "ReplicaSet", "orders-worker-6d5", true)],
            |n| {
                assert_eq!(n, "orders-worker-6d5");
                ReplicaSetRead::Owners(vec![owner("apps/v1", "Deployment", "orders-worker", true)])
            },
        );
        assert_eq!(
            got.controller,
            Some(WorkloadRef {
                kind: ScalableKind::Deployment,
                namespace: "checkout".into(),
                name: "orders-worker".into()
            })
        );
        assert_eq!(
            got.path,
            "Pod to ReplicaSet orders-worker-6d5 to Deployment orders-worker"
        );
    }

    #[test]
    fn a_stateful_pod_needs_no_replica_set_and_a_rollout_is_reached_through_one() {
        let got = resolve(
            "payments",
            &[owner("apps/v1", "StatefulSet", "fraud-score", true)],
            |_| ReplicaSetRead::Unreadable("must not be asked".into()),
        );
        assert_eq!(
            got.controller.map(|w| w.kind),
            Some(ScalableKind::StatefulSet)
        );
        let got = resolve(
            "checkout",
            &[owner("apps/v1", "ReplicaSet", "r", true)],
            |_| ReplicaSetRead::Owners(vec![owner("argoproj.io/v1alpha1", "Rollout", "web", true)]),
        );
        assert_eq!(got.controller.map(|w| w.kind), Some(ScalableKind::Rollout));
    }

    #[test]
    fn a_chain_that_stops_is_not_guessed() {
        // no controller reference (an owner without controller=true does not count)
        let got = resolve("a", &[owner("apps/v1", "ReplicaSet", "r", false)], |_| {
            ReplicaSetRead::Owners(vec![])
        });
        assert!(got.controller.is_none() && got.path.contains("no controller"));
        // the ReplicaSet cannot be read
        let got = resolve("a", &[owner("apps/v1", "ReplicaSet", "r", true)], |_| {
            ReplicaSetRead::Unreadable("forbidden".into())
        });
        assert!(got.controller.is_none() && got.path.contains("forbidden"));
        // an owner kind the app does not scale
        let got = resolve("a", &[owner("batch/v1", "Job", "j", true)], |_| {
            ReplicaSetRead::Owners(vec![])
        });
        assert!(got.controller.is_none() && got.path.contains("unsupported"));
        // a bare ReplicaSet is itself the workload
        let got = resolve("a", &[owner("apps/v1", "ReplicaSet", "r", true)], |_| {
            ReplicaSetRead::Owners(vec![])
        });
        assert_eq!(
            got.controller.map(|w| w.kind),
            Some(ScalableKind::ReplicaSet)
        );
    }
}
