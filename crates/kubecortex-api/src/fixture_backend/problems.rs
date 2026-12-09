//! The inputs the Problems detectors read beyond the watches (Wave 37): who owns each pod,
//! which references point at nothing, what is being deleted, which load balancer has no address,
//! which volume is lost, which budget allows no disruption, which operator condition is false.
//! Hand-written fictional inputs that follow the mock's Problems rows (`design/mock/NOTES.md`,
//! "Feature gaps"); the fixture never supplies a finding, only what a detector reads.

use super::{Scenario, fixture_epoch};
use crate::kube_backend::details::history::Reads;
use kubecortex_core::sre::{
    BudgetState, DeletingObject, OperatorCondition, OperatorKind, PodController, Presence,
    ReferenceCheck, ReferenceKind, ServiceLoadBalancer, VolumePhase, VolumeState,
};
use kubecortex_core::{ContextId, ObjectRef, QueryResult, ResourceKind};
use std::time::{Duration, SystemTime};

/// What a context answers to the Problems reads. `None` is unsupported ("not scripted").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProblemsScenario {
    /// What the cluster keeps of an object's past, for its pane's History section.
    pub(crate) history: Vec<(ObjectRef, Reads)>,
    /// Objects that exist in the cluster but that no demo list shows, as `(kind, namespace,
    /// name)`: what a pane's References section finds when a workload points at them.
    pub present: Vec<(ReferenceKind, String, String)>,
    /// Each pod's controlling workload.
    pub controllers: Option<Vec<PodController>>,
    /// References and whether their targets exist.
    pub references: Option<Vec<ReferenceCheck>>,
    /// Objects being deleted.
    pub deleting: Option<Vec<DeletingObject>>,
    /// `LoadBalancer` Services.
    pub load_balancers: Option<Vec<ServiceLoadBalancer>>,
    /// Volumes and claims.
    pub volumes: Option<Vec<VolumeState>>,
    /// Disruption budgets.
    pub budgets: Option<Vec<BudgetState>>,
    /// False operator conditions.
    pub operator_conditions: Option<Vec<OperatorCondition>>,
}

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn of(kind: ResourceKind, ns: Option<&str>, name: &str) -> ObjectRef {
    ObjectRef {
        context: staging(),
        namespace: ns.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

fn ago(d: Duration) -> SystemTime {
    fixture_epoch() - d
}

const MIN: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

/// Pods and the workload that controls each (a hand-written owner chain, as a cluster's
/// `ownerReferences` would give).
#[expect(
    clippy::too_many_lines,
    reason = "one hand-written row per demo pod, kept as a table"
)]
fn controllers() -> Vec<PodController> {
    use ResourceKind::{DaemonSet, Deployment, Pod, StatefulSet};
    let rows: [(&str, &str, ResourceKind, &str); 17] = [
        (
            "checkout",
            "checkout-api-7d9f8c6b5-2xkqp",
            Deployment,
            "checkout-api",
        ),
        (
            "checkout",
            "checkout-api-7d9f8c6b5-9wq4m",
            Deployment,
            "checkout-api",
        ),
        (
            "checkout",
            "cart-worker-5c8b7f9d4-hh2lz",
            Deployment,
            "cart-worker",
        ),
        (
            "ingress",
            "edge-proxy-6c9d8f7b4-4m2wx",
            Deployment,
            "edge-proxy",
        ),
        ("ledger-sync", "ledger-cache-0", StatefulSet, "ledger-cache"),
        (
            "ledger-sync",
            "ledger-sync-api-84cf6d5b9-pp3fj",
            Deployment,
            "ledger-sync-api",
        ),
        ("monitoring", "log-shipper-6tq4w", DaemonSet, "log-shipper"),
        (
            "monitoring",
            "metrics-relay-7c6b9d5f8-vq3ks",
            Deployment,
            "metrics-relay",
        ),
        (
            "monitoring",
            "node-exporter-4xk2p",
            DaemonSet,
            "node-exporter",
        ),
        (
            "monitoring",
            "node-exporter-7hn3d",
            DaemonSet,
            "node-exporter",
        ),
        (
            "monitoring",
            "node-exporter-b9qw6",
            DaemonSet,
            "node-exporter",
        ),
        (
            "monitoring",
            "node-exporter-m2zt8",
            DaemonSet,
            "node-exporter",
        ),
        ("payments", "fraud-score-0", StatefulSet, "fraud-score"),
        ("payments", "fraud-score-1", StatefulSet, "fraud-score"),
        (
            "payments",
            "payments-gateway-5f8c9d7b6-tk4vn",
            Deployment,
            "payments-gateway",
        ),
        (
            "payments",
            "payments-gateway-66b4d7c8f-lm5sd",
            Deployment,
            "payments-gateway",
        ),
        (
            "payments",
            "payments-gateway-66b4d7c8f-x2v9p",
            Deployment,
            "payments-gateway",
        ),
    ];
    rows.iter()
        .map(|(ns, pod, kind, owner)| PodController {
            pod: of(Pod, Some(ns), pod),
            workload: Some(of(*kind, Some(ns), owner)),
        })
        .collect()
}

fn missing(from: ObjectRef, kind: ReferenceKind, ns: &str, name: &str) -> ReferenceCheck {
    ReferenceCheck {
        from,
        to_kind: kind,
        to_name: name.to_owned(),
        to_namespace: Some(ns.to_owned()),
        presence: Presence::Missing,
    }
}

/// Objects that exist but that no demo list shows.
fn present() -> Vec<(ReferenceKind, String, String)> {
    // The database Secrets the demo's workloads read their password from (the Secrets list
    // shows only the ones the mock lists).
    let secrets = [
        ("checkout", "checkout-api-db"),
        ("checkout", "cart-worker-db"),
        ("ingress", "edge-proxy-db"),
        ("ledger-sync", "ledger-sync-api-db"),
        ("monitoring", "metrics-relay-db"),
    ];
    secrets
        .iter()
        .map(|(ns, name)| (ReferenceKind::Secret, (*ns).to_owned(), (*name).to_owned()))
        // The image pull Secret exists in every namespace that pulls from the registry.
        .chain(
            ["ingress", "ledger-sync", "monitoring", "payments"].map(|ns| {
                (
                    ReferenceKind::Secret,
                    ns.to_owned(),
                    "registry-pull".to_owned(),
                )
            }),
        )
        .chain(
            [
                "checkout",
                "ingress",
                "ledger-sync",
                "monitoring",
                "payments",
            ]
            .map(|ns| {
                (
                    ReferenceKind::ConfigMap,
                    ns.to_owned(),
                    "gateway-config".to_owned(),
                )
            }),
        )
        .collect()
}

/// The demo's `staging-eu`: cart-worker points at a `ConfigMap` that is gone, and the dashboards
/// Ingress at a Service and a TLS Secret that do not exist.
pub(super) fn staging_eu() -> ProblemsScenario {
    use ResourceKind::{Deployment, Ingress, PersistentVolumeClaim, Service};
    let dash = || of(Ingress, Some("monitoring"), "dashboards");
    ProblemsScenario {
        history: history(),
        present: present(),
        controllers: Some(controllers()),
        references: Some(vec![
            missing(
                of(Deployment, Some("checkout"), "cart-worker"),
                ReferenceKind::ConfigMap,
                "checkout",
                "cart-flags",
            ),
            missing(dash(), ReferenceKind::Service, "monitoring", "dash-web"),
            missing(dash(), ReferenceKind::Secret, "monitoring", "dash-tls"),
        ]),
        deleting: Some(vec![DeletingObject {
            object: of(PersistentVolumeClaim, Some("ledger-sync"), "old-exports"),
            deletion_requested: ago(2 * HOUR),
            finalizers: vec!["kubernetes.io/pvc-protection".to_owned()],
        }]),
        load_balancers: Some(vec![ServiceLoadBalancer {
            service: of(Service, Some("ingress"), "edge-proxy-public"),
            created: ago(25 * MIN),
            has_address: false,
        }]),
        volumes: Some(vec![VolumeState {
            object: of(
                PersistentVolumeClaim,
                Some("ledger-sync"),
                "reports-archive",
            ),
            phase: VolumePhase::Lost,
        }]),
        budgets: Some(vec![BudgetState {
            anchor: of(ResourceKind::Namespace, None, "ledger-sync"),
            budget: "ledger-cache".to_owned(),
            disruptions_allowed: 0,
            blocked_since: Some(ago(6 * DAY)),
        }]),
        operator_conditions: Some(vec![OperatorCondition {
            operator: OperatorKind::CertManager,
            anchor: of(ResourceKind::Namespace, None, "monitoring"),
            subject: "Certificate/dash-tls".to_owned(),
            condition: "Ready".to_owned(),
            reason: "IssuerNotFound".to_owned(),
            false_since: ago(125 * MIN),
        }]),
    }
}

/// A scripted list, or `Unsupported` when the context has none.
pub(super) fn answer<T: Clone>(
    scenario: Option<&Scenario>,
    pick: impl Fn(&ProblemsScenario) -> Option<&Vec<T>>,
) -> QueryResult<Vec<T>> {
    match scenario.and_then(|s| pick(&s.problems)) {
        Some(rows) => QueryResult::Value(kubecortex_core::Snapshot {
            value: rows.clone(),
            freshness: kubecortex_core::Freshness::Snapshot {
                at: fixture_epoch(),
            },
            scope: kubecortex_core::ResultScope::Complete,
        }),
        None => QueryResult::Unsupported {
            reason: "the fixture has no script for this read".to_owned(),
        },
    }
}

fn replica_set(rev: &str, at: SystemTime, image: &str) -> serde_json::Value {
    let secs = at
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    serde_json::json!({"metadata": {"creationTimestamp": stamp(secs),
        "annotations": {"deployment.kubernetes.io/revision": rev}},
        "spec": {"template": {"spec": {"containers": [{"name": "api", "image": image}]}}}})
}

fn event(reason: &str, message: &str, at: SystemTime) -> serde_json::Value {
    let secs = at
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    serde_json::json!({"reason": reason, "message": message, "lastTimestamp": stamp(secs),
        "metadata": {}})
}

/// `secs` after the epoch as an RFC 3339 time, by integer arithmetic.
fn stamp(secs: u64) -> String {
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The demo's History: checkout-api has two revisions and events, the payments gateway a
/// rollout that stalled, cart-worker's events cannot be read, edge-proxy has none returned.
fn history() -> Vec<(ObjectRef, Reads)> {
    let dep = |ns: &str, name: &str| of(ResourceKind::Deployment, Some(ns), name);
    vec![
        (
            dep("checkout", "checkout-api"),
            Reads {
                revisions: Ok(Some(vec![
                    replica_set("3", ago(9 * DAY), "registry.example.com/checkout-api:1.8.0"),
                    replica_set(
                        "4",
                        ago(3 * HOUR),
                        "registry.example.com/checkout-api:1.9.0",
                    ),
                ])),
                events: Ok(vec![
                    event(
                        "ScalingReplicaSet",
                        "Scaled up replica set checkout-api-7d9f8c6b5 to 2",
                        ago(3 * HOUR),
                    ),
                    event(
                        "ScalingReplicaSet",
                        "Scaled down replica set checkout-api-6b7c8d9f4 to 0",
                        ago(2 * HOUR),
                    ),
                ]),
            },
        ),
        (
            dep("payments", "payments-gateway"),
            Reads {
                revisions: Ok(Some(vec![
                    replica_set(
                        "7",
                        ago(12 * DAY),
                        "registry.example.com/payments-gateway:2.4.1",
                    ),
                    replica_set(
                        "8",
                        ago(52 * MIN),
                        "registry.example.com/payments-gateway:2.5.0",
                    ),
                ])),
                events: Ok(vec![event(
                    "ProgressDeadlineExceeded",
                    "Deployment does not have minimum availability",
                    ago(20 * MIN),
                )]),
            },
        ),
        (
            dep("checkout", "cart-worker"),
            Reads {
                revisions: Ok(Some(Vec::new())),
                events: Err("Forbidden: events is forbidden for this user".to_owned()),
            },
        ),
        (
            dep("ingress", "edge-proxy"),
            Reads {
                revisions: Ok(Some(Vec::new())),
                events: Ok(Vec::new()),
            },
        ),
    ]
}
