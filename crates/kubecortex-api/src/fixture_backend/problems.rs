//! The inputs the Problems detectors read beyond the watches (Wave 37): who owns each pod,
//! which references point at nothing, what is being deleted, which load balancer has no address,
//! which volume is lost, which budget allows no disruption, which operator condition is false.
//! Hand-written fictional inputs that follow the mock's Problems rows (`design/mock/NOTES.md`,
//! "Feature gaps"); the fixture never supplies a finding, only what a detector reads.

use super::{Scenario, fixture_epoch};
use kubecortex_core::sre::{
    BudgetState, DeletingObject, OperatorCondition, OperatorKind, PodController, Presence,
    ReferenceCheck, ReferenceKind, ServiceLoadBalancer, VolumePhase, VolumeState,
};
use kubecortex_core::{
    ContextId, ManifestObject, ObjectRef, QueryResult, ReleaseObjects, ReleaseRef, ResourceKind,
};
use std::time::{Duration, SystemTime};

/// What a context answers to the Problems reads. `None` is unsupported ("not scripted").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProblemsScenario {
    /// What the History recorder reads, one list per read; the last repeats.
    pub snapshots: Vec<Vec<(ObjectRef, serde_json::Value)>>,
    /// Whether the recorder's read could not list Warning events (a refused namespace).
    pub snapshot_events_denied: bool,
    /// What the saved history reads of the Secrets (key names and sizes), one list per read; the
    /// last repeats. Empty: unsupported.
    pub secret_snapshots: Vec<Vec<kubecortex_core::SecretRow>>,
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
    /// Aggregated APIs that are not available.
    pub api_services: Option<Vec<kubecortex_core::sre::ApiServiceState>>,
    /// The objects of each Helm release's newest stored manifest (Wave 39, Upgrade check).
    pub helm_manifests: Option<Vec<kubecortex_core::ReleaseObjects>>,
    /// Hooks of stored revisions (Wave 39, Helm Hooks tab).
    pub release_hooks: Vec<kubecortex_core::ReleaseHooks>,
    /// The Best practice inputs (Wave 39).
    pub check_inputs: Option<kubecortex_core::CheckInputs>,
    /// The `tls.crt` of the TLS Secrets (Wave 39b, Certificates).
    pub tls_secrets: Option<kubecortex_core::TlsSecrets>,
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

fn found(from: ObjectRef, kind: ReferenceKind, ns: &str, name: &str) -> ReferenceCheck {
    ReferenceCheck {
        presence: Presence::Found,
        ..missing(from, kind, ns, name)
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
#[expect(
    clippy::too_many_lines,
    reason = "one scripted scenario: a list per read"
)]
pub(super) fn staging_eu() -> ProblemsScenario {
    use ResourceKind::{Deployment, Ingress, PersistentVolumeClaim, Service};
    let dash = || of(Ingress, Some("monitoring"), "dashboards");
    ProblemsScenario {
        snapshots: snapshots(),
        snapshot_events_denied: false,
        secret_snapshots: secret_snapshots(),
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
            // The Ingresses that use the demo's TLS Secrets (Certificates, Wave 39b).
            found(
                of(Ingress, Some("payments"), "payments"),
                ReferenceKind::Secret,
                "payments",
                "payments-gateway-tls",
            ),
            found(
                of(Ingress, Some("ingress"), "shop"),
                ReferenceKind::Secret,
                "ingress",
                "edge-proxy-tls",
            ),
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
        budgets: Some(vec![
            BudgetState {
                anchor: of(ResourceKind::Namespace, None, "checkout"),
                budget: "checkout-api".to_owned(),
                disruptions_allowed: 1,
                blocked_since: None,
            },
            BudgetState {
                anchor: of(ResourceKind::Namespace, None, "ledger-sync"),
                budget: "ledger-cache".to_owned(),
                disruptions_allowed: 0,
                blocked_since: Some(ago(6 * DAY)),
            },
        ]),
        api_services: Some(vec![kubecortex_core::sre::ApiServiceState {
            name: "v1beta1.metrics.example.com".to_owned(),
            backing: of(ResourceKind::Service, Some("monitoring"), "metrics-adapter"),
            reason: "MissingEndpoints".to_owned(),
            message: "Service monitoring/metrics-adapter has no ready endpoints".to_owned(),
            false_since: ago(35 * MIN),
        }]),
        helm_manifests: Some(helm_manifests()),
        check_inputs: Some(super::checks::staging_eu()),
        tls_secrets: Some(super::certs::staging_eu()),
        release_hooks: vec![ledger_sync_hooks()],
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

fn manifest_object(api_version: &str, kind: &str, name: &str) -> ManifestObject {
    ManifestObject {
        api_version: api_version.to_owned(),
        kind: kind.to_owned(),
        name: name.to_owned(),
        namespace: Some("ledger-sync".to_owned()),
    }
}

/// Two releases' newest stored manifests. Fictional objects on API versions that appear in the
/// Kubernetes deprecation guide (`autoscaling/v2beta2` `HorizontalPodAutoscaler`, removed in
/// v1.26; `batch/v1beta1` `CronJob`, removed in v1.25), beside current ones.
fn helm_manifests() -> Vec<ReleaseObjects> {
    let release = |name: &str, revision, objects| ReleaseObjects {
        release: ReleaseRef {
            context: staging(),
            namespace: "ledger-sync".to_owned(),
            name: name.to_owned(),
        },
        revision,
        objects,
    };
    vec![
        release(
            "ledger-sync",
            3,
            vec![
                manifest_object("apps/v1", "Deployment", "ledger-sync-api"),
                manifest_object(
                    "autoscaling/v2beta2",
                    "HorizontalPodAutoscaler",
                    "ledger-sync-api",
                ),
                manifest_object("v1", "Service", "ledger-sync-api"),
            ],
        ),
        release(
            "ledger-reports",
            7,
            vec![manifest_object(
                "batch/v1beta1",
                "CronJob",
                "nightly-report",
            )],
        ),
    ]
}

/// Revision 3 of release ledger-sync (status pending-upgrade): its migration Job runs after the
/// upgrade and has not finished; the smoke test has not run. Hook shapes follow Helm's `Hook`.
fn ledger_sync_hooks() -> kubecortex_core::ReleaseHooks {
    use kubecortex_core::{HookPhase, ReleaseHook};
    let hook = |name: &str, kind: &str, weight, policy: &str, phase, started| ReleaseHook {
        name: name.to_owned(),
        kind: kind.to_owned(),
        path: format!("ledger-sync/templates/{name}.yaml"),
        events: vec!["post-upgrade".to_owned()],
        weight,
        delete_policies: vec![policy.to_owned()],
        phase,
        started_at: started,
        completed_at: None,
    };
    kubecortex_core::ReleaseHooks {
        release: ReleaseRef {
            context: staging(),
            namespace: "ledger-sync".to_owned(),
            name: "ledger-sync".to_owned(),
        },
        revision: 3,
        hooks: vec![
            hook(
                "ledger-migrate",
                "Job",
                -5,
                "before-hook-creation",
                HookPhase::Running,
                Some(ago(8 * MIN)),
            ),
            hook(
                "ledger-smoke-test",
                "Pod",
                5,
                "hook-succeeded",
                HookPhase::NotRun,
                None,
            ),
        ],
    }
}

/// The kubelet versions of the nodes' last full list.
pub(super) fn kubelets_of(
    steps: &[super::Step<kubecortex_core::NodeRow>],
) -> QueryResult<Vec<kubecortex_core::NodeKubelet>> {
    let last = steps.iter().rev().find_map(|s| {
        if let super::Step::Rows(rows, _) = s {
            Some(rows)
        } else {
            None
        }
    });
    match last {
        Some(rows) => QueryResult::Value(kubecortex_core::Snapshot {
            value: rows
                .iter()
                .map(|n| kubecortex_core::NodeKubelet {
                    name: n.name.clone(),
                    kubelet_version: n.kubelet_version.clone(),
                })
                .collect(),
            freshness: kubecortex_core::Freshness::Snapshot {
                at: fixture_epoch(),
            },
            scope: kubecortex_core::ResultScope::Complete,
        }),
        None => QueryResult::Unsupported {
            reason: "the fixture has no node list for this context".to_owned(),
        },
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

fn deployment(
    ns: &str,
    name: &str,
    image: &str,
    generation: i64,
    manager_time: &str,
) -> (ObjectRef, serde_json::Value) {
    (
        of(ResourceKind::Deployment, Some(ns), name),
        serde_json::json!({
            "metadata": {"managedFields": [
                {"manager": "helm", "operation": "Update", "time": manager_time,
                 "fieldsV1": {"f:spec": {"f:template": {"f:spec": {"f:containers":
                    {"k:{\"name\":\"api\"}": {"f:image": {}}}}}}}},
                {"manager": "kube-controller-manager", "operation": "Update",
                 "subresource": "status", "time": manager_time,
                 "fieldsV1": {"f:status": {"f:observedGeneration": {}}}}]},
            "spec": {"template": {"spec": {"containers": [{"name": "api", "image": image}]}}},
            "status": {"observedGeneration": generation}
        }),
    )
}

/// Two reads of the demo's Deployments: the second shows checkout-api caught up to a new
/// generation and the payments gateway on a new image, with a Warning event about it.
fn snapshots() -> Vec<Vec<(ObjectRef, serde_json::Value)>> {
    let first = vec![
        deployment(
            "checkout",
            "checkout-api",
            "registry.example.com/checkout-api:4.12.0",
            11,
            "2026-12-09T13:02:00Z",
        ),
        deployment(
            "payments",
            "payments-gateway",
            "registry.example.com/payments-gateway:6.4.2",
            14,
            "2026-12-09T13:02:00Z",
        ),
    ];
    let mut second = vec![
        deployment(
            "checkout",
            "checkout-api",
            "registry.example.com/checkout-api:4.12.0",
            12,
            "2026-12-09T13:40:05Z",
        ),
        deployment(
            "payments",
            "payments-gateway",
            "registry.example.com/payments-gateway:7.0.0",
            15,
            "2026-12-09T13:14:00Z",
        ),
    ];
    second.push((
        of(ResourceKind::Event, Some("payments"), "payments-gateway.1"),
        serde_json::json!({
            "metadata": {"uid": "ev-1", "name": "payments-gateway.1"},
            "involvedObject": {"kind": "Deployment", "namespace": "payments", "name": "payments-gateway"},
            "reason": "ProgressDeadlineExceeded",
            "message": "ReplicaSet has timed out progressing.",
            "lastTimestamp": "2027-01-15T07:55:00Z"
        }),
    ));
    vec![first, second]
}

/// Two reads of the Secrets the history diffs: in the second, `orders-queue` gains a `vhost`
/// key and its `password` grows from 24 to 32 bytes (the mock's Timeline row).
fn secret_snapshots() -> Vec<Vec<kubecortex_core::SecretRow>> {
    let row = |keys: &[(&str, u64)]| kubecortex_core::SecretRow {
        name: "orders-queue".to_owned(),
        namespace: "checkout".to_owned(),
        type_: "Opaque".to_owned(),
        keys: keys
            .iter()
            .map(|(n, b)| kubecortex_core::SecretKey {
                name: (*n).to_owned(),
                bytes: *b,
            })
            .collect(),
        created: None,
    };
    vec![
        vec![row(&[("host", 38), ("password", 24), ("user", 12)])],
        vec![row(&[
            ("host", 38),
            ("password", 32),
            ("user", 12),
            ("vhost", 8),
        ])],
    ]
}
