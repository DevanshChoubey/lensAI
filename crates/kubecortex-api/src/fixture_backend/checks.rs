//! The Best practice inputs of the staging-eu demo (Wave 39): the pod templates of its ten
//! workloads (six Deployments, two `StatefulSets`, two `DaemonSets`, as the demo lists show them) and
//! two disruption budgets. Hand-written, fictional. Each workload starts well configured and the
//! few differences below are what the checks find; the fixture never supplies a finding.

use kubecortex_core::{
    BudgetSelector, CheckInputs, CheckedKind, ContainerFacts, LabelSelector, WorkloadFacts,
    WorkloadId,
};

fn workload(
    kind: CheckedKind,
    namespace: &str,
    name: &str,
    replicas: Option<i32>,
    image: &str,
    tweak: impl FnOnce(&mut WorkloadFacts),
) -> WorkloadFacts {
    let mut w = WorkloadFacts {
        id: WorkloadId {
            kind,
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        },
        replicas,
        labels: [("app".to_owned(), name.to_owned())].into(),
        pod_run_as_non_root: None,
        pod_run_as_user: None,
        host_network: false,
        host_pid: false,
        host_ipc: false,
        host_path: false,
        containers: vec![ContainerFacts {
            name: "app".to_owned(),
            init: false,
            image: image.to_owned(),
            has_readiness_probe: true,
            has_memory_limit: true,
            has_cpu_request: true,
            has_memory_request: true,
            run_as_non_root: Some(true),
            run_as_user: Some(10001),
            allow_privilege_escalation: Some(false),
            privileged: Some(false),
        }],
    };
    tweak(&mut w);
    w
}

fn budget(namespace: &str, name: &str, app: &str) -> BudgetSelector {
    BudgetSelector {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        selector: Some(LabelSelector {
            labels: [("app".to_owned(), app.to_owned())].into(),
            expressions: Vec::new(),
        }),
    }
}

/// The demo's workload facts and budget selectors.
#[expect(
    clippy::too_many_lines,
    reason = "one literal list of fixture workloads"
)]
pub(super) fn staging_eu() -> CheckInputs {
    use CheckedKind::{DaemonSet, Deployment, StatefulSet};
    let plain = |_: &mut WorkloadFacts| {};
    CheckInputs {
        workloads: vec![
            workload(
                Deployment,
                "checkout",
                "cart-worker",
                Some(1),
                "cart-worker:2.3.1",
                |w| {
                    if let Some(c) = w.containers.first_mut() {
                        c.has_memory_limit = false;
                        c.run_as_non_root = None;
                    }
                },
            ),
            workload(
                Deployment,
                "checkout",
                "checkout-api",
                Some(2),
                "checkout-api:4.12.0",
                plain,
            ),
            workload(
                Deployment,
                "ingress",
                "edge-proxy",
                Some(1),
                "edge-proxy:1.27.3",
                |w| {
                    if let Some(c) = w.containers.first_mut() {
                        c.run_as_non_root = None;
                        c.allow_privilege_escalation = None;
                    }
                },
            ),
            workload(
                Deployment,
                "ledger-sync",
                "ledger-sync-api",
                Some(1),
                "ledger-sync-api:1.9.0-rc2",
                plain,
            ),
            workload(
                Deployment,
                "monitoring",
                "metrics-relay",
                Some(1),
                "metrics-relay:0.8.4",
                |w| {
                    if let Some(c) = w.containers.first_mut() {
                        c.has_readiness_probe = false;
                        c.has_memory_limit = false;
                    }
                },
            ),
            workload(
                Deployment,
                "payments",
                "payments-gateway",
                Some(3),
                "payments-gateway:7.0.0",
                plain,
            ),
            workload(
                StatefulSet,
                "payments",
                "fraud-score",
                Some(2),
                "fraud-score:3.1.0",
                plain,
            ),
            workload(
                StatefulSet,
                "ledger-sync",
                "ledger-cache",
                Some(1),
                "ledger-cache:7.2.4",
                plain,
            ),
            workload(
                DaemonSet,
                "monitoring",
                "node-exporter",
                None,
                "node-exporter:1.8.2",
                |w| {
                    w.host_network = true;
                    w.host_pid = true;
                },
            ),
            workload(
                DaemonSet,
                "monitoring",
                "log-shipper",
                None,
                "log-shipper:2.9.1",
                plain,
            ),
        ],
        budgets: Ok(vec![
            budget("checkout", "checkout-api", "checkout-api"),
            budget("ledger-sync", "ledger-cache", "ledger-cache"),
        ]),
    }
}
