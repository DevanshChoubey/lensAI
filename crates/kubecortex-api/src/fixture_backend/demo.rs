//! The four demo contexts, named as in the design mock (`design/mock/index.html`). All data is
//! fictional (rule E7).

use super::demo_workloads::{deployment, node};
use super::{
    Scenario, Step, context_info, demo_deployments, demo_detail, demo_kinds, demo_nodes, namespace,
    pod,
};
use kubecortex_core::{
    ContextInfo, DeploymentRow, KindList, NamespaceRow, NodeReady, NodeRow, PodRow, QueryErrorKind,
    ResourceKind, ResultScope,
};
use std::time::Duration;

const MIN: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

pub(super) fn contexts(drop_after: Duration) -> Vec<(ContextInfo, Scenario)> {
    let mut all = vec![
        (
            context_info("kind-dev", "~/.kube/config", false),
            kind_dev(),
        ),
        (
            context_info("staging-eu", "~/.kube/staging.yaml", true),
            staging_eu(drop_after),
        ),
        (
            context_info("prod-payments", "~/.kube/config", false),
            prod_payments(),
        ),
        (
            context_info("edge-lab", "~/.kube/edge.yaml", false),
            edge_lab(),
        ),
    ];
    for (info, scenario) in &mut all {
        scenario.delivery = super::delivery::demo_for(&info.id.0);
        super::esync_demo::add_to(&info.id.0, scenario);
        // The mock's scaling home lives on `staging-eu` (fictional, rule E7).
        if info.id.0 == "staging-eu" {
            scenario.scaling.inputs = Some(super::scaling::mock_inputs());
        }
        // Wave 40: the protected context's CronJob and Argo CD owned objects (after `delivery`,
        // which this sets marks in).
        if info.id.0 == "prod-payments" {
            super::workload::add_prod_demo(scenario);
        }
    }
    all
}

fn live<T>(rows: Vec<T>) -> Step<T> {
    Step::Rows(rows, ResultScope::Complete)
}

fn kind_dev_deployment() -> DeploymentRow {
    deployment(
        "default",
        "hello-web",
        (2, 2, 2, 2),
        "hello-web:1.0.0",
        3 * HOUR,
        true,
    )
}

fn kind_dev_node() -> NodeRow {
    node(
        "kind-control-plane",
        NodeReady::Ready,
        false,
        "v1.34.0",
        "172.18.0.2",
        "local-a",
        6 * DAY,
        &[],
    )
}

fn kind_dev() -> Scenario {
    let pods = vec![
        pod(
            "default",
            "hello-web-5d8f7b6c9-4vq2k",
            "Running",
            (1, 1),
            0,
            Some("kind-control-plane"),
            3 * HOUR,
        ),
        pod(
            "default",
            "hello-web-5d8f7b6c9-n8s6d",
            "Running",
            (1, 1),
            0,
            Some("kind-control-plane"),
            3 * HOUR,
        ),
        pod(
            "demo",
            "queue-worker-0",
            "Running",
            (1, 1),
            0,
            Some("kind-control-plane"),
            DAY,
        ),
        pod(
            "kube-system",
            "coredns-6f9c7d4b8-7xk2p",
            "Running",
            (1, 1),
            0,
            Some("kind-control-plane"),
            6 * DAY,
        ),
        pod(
            "kube-system",
            "etcd-kind-control-plane",
            "Running",
            (1, 1),
            0,
            Some("kind-control-plane"),
            6 * DAY,
        ),
        pod(
            "local-path-storage",
            "local-path-provisioner-7b9c8d5f4-q2m8z",
            "Running",
            (1, 1),
            0,
            Some("kind-control-plane"),
            6 * DAY,
        ),
    ];
    Scenario {
        namespaces: vec![
            live(vec![
                namespace("default", 6 * DAY),
                namespace("demo", 2 * DAY),
                namespace("kube-system", 6 * DAY),
                namespace("local-path-storage", 6 * DAY),
            ]),
            Step::Hang,
        ],
        pods: vec![live(pods), Step::Hang],
        deployments: vec![live(vec![kind_dev_deployment()]), Step::Hang],
        nodes: vec![live(vec![kind_dev_node()]), Step::Hang],
        net: super::net_data::bare(),
        ..Scenario::default()
    }
}

/// A pod whose one container runs and is ready.
fn running(namespace: &str, name: &str, node: Option<&str>, age: Duration) -> PodRow {
    pod(namespace, name, "Running", (1, 1), 0, node, age)
}

fn staging_pods() -> Vec<PodRow> {
    let n1 = Some("ip-10-4-1-21.example.internal");
    let n2 = Some("ip-10-4-2-57.example.internal");
    let n3 = Some("ip-10-4-3-08.example.internal");
    // Its kubelet stopped answering, so no pod on it is ready.
    let n4 = Some("ip-10-4-1-90.example.internal");
    vec![
        pod(
            "checkout",
            "checkout-api-7d9f8c6b5-2xkqp",
            "Running",
            (2, 2),
            0,
            n1,
            3 * HOUR + 12 * MIN,
        ),
        pod(
            "checkout",
            "checkout-api-7d9f8c6b5-9wq4m",
            "Running",
            (2, 2),
            0,
            n2,
            3 * HOUR + 12 * MIN,
        ),
        running("checkout", "cart-worker-5c8b7f9d4-hh2lz", n1, 6 * DAY),
        running("ingress", "edge-proxy-6c9d8f7b4-4m2wx", n1, 21 * DAY),
        running("ledger-sync", "ledger-cache-0", n3, 70 * DAY),
        pod(
            "ledger-sync",
            "ledger-sync-api-84cf6d5b9-pp3fj",
            "ImagePullBackOff",
            (0, 1),
            0,
            n1,
            8 * MIN,
        ),
        running("monitoring", "log-shipper-6tq4w", n2, 41 * DAY),
        running("monitoring", "metrics-relay-7c6b9d5f8-vq3ks", n2, 55 * DAY),
        running("monitoring", "node-exporter-4xk2p", n1, 41 * DAY),
        running("monitoring", "node-exporter-7hn3d", n2, 41 * DAY),
        running("monitoring", "node-exporter-b9qw6", n3, 41 * DAY),
        pod(
            "monitoring",
            "node-exporter-m2zt8",
            "Running",
            (0, 1),
            0,
            n4,
            2 * DAY,
        ),
        running("payments", "fraud-score-0", n3, 12 * DAY),
        pod(
            "payments",
            "fraud-score-1",
            "Pending",
            (0, 1),
            0,
            None,
            14 * MIN,
        ),
        running("payments", "payments-gateway-5f8c9d7b6-tk4vn", n3, 9 * DAY),
        pod(
            "payments",
            "payments-gateway-66b4d7c8f-lm5sd",
            "CrashLoopBackOff",
            (0, 1),
            17,
            n2,
            52 * MIN,
        ),
        pod(
            "payments",
            "payments-gateway-66b4d7c8f-x2v9p",
            "CrashLoopBackOff",
            (0, 1),
            16,
            n1,
            52 * MIN,
        ),
    ]
}

fn staging_namespaces() -> Vec<NamespaceRow> {
    vec![
        namespace("checkout", 118 * DAY),
        namespace("ingress", 300 * DAY),
        namespace("kube-system", 400 * DAY),
        namespace("ledger-sync", 90 * DAY),
        namespace("monitoring", 55 * DAY),
        namespace("payments", 240 * DAY),
    ]
}

fn staging_eu(drop_after: Duration) -> Scenario {
    let rows = staging_pods();
    let detail = demo_detail::staging(&rows);
    let mut scenario = Scenario {
        namespaces: vec![
            live(staging_namespaces()),
            Step::Wait(drop_after),
            Step::Dropped,
        ],
        pods: vec![live(rows), Step::Wait(drop_after), Step::Dropped],
        deployments: vec![
            live(demo_deployments()),
            Step::Wait(drop_after),
            Step::Dropped,
        ],
        nodes: vec![live(demo_nodes()), Step::Wait(drop_after), Step::Dropped],
        // A budget protects the payments gateway: draining its node leaves that pod running.
        drain_blocked: std::collections::BTreeMap::from([(
            "ip-10-4-2-57.example.internal".to_owned(),
            vec!["payments/payments-gateway-66b4d7c8f-lm5sd".to_owned()],
        )]),
        pod_details: detail.pod_details,
        yaml: detail.yaml,
        events: detail.events,
        logs: detail.logs,
        kinds: demo_kinds::all_lists().into_iter().collect(),
        secrets: vec![live(demo_kinds::secrets())],
        discovery: Some(demo_kinds::discovery()),
        custom: std::collections::BTreeMap::from([(
            ("cert-manager.io".to_owned(), "certificates".to_owned()),
            vec![live(vec![demo_kinds::certificates()])],
        )]),
        metrics: Some(demo_kinds::metrics()),
        version: Some("v1.34.2".to_owned()),
        prometheus: Some(super::PromScenario::demo()),
        ..Scenario::default()
    };
    super::demo_wave5::add(
        &mut scenario,
        &kubecortex_core::ContextId("staging-eu".to_owned()),
    );
    scenario.helm = super::HelmScenario::mock();
    scenario.net = super::net_data::staging();
    super::ops::add_demo(&mut scenario);
    super::workload::add_demo(&mut scenario);
    scenario.problems = super::problems::staging_eu();
    super::compare_demo::add(&mut scenario);
    scenario
}

/// `prod-payments` Wave 4 lists: Services are forbidden, Network policies cover only the
/// namespaces the user may read (so they are Partial), and Roles lack the cluster-wide bindings.
/// There is no metrics server.
fn prod_kinds() -> std::collections::BTreeMap<ResourceKind, Vec<Step<kubecortex_core::KindRow>>> {
    let policies: Vec<_> = demo_kinds::rows(KindList::NetworkPolicies, ResourceKind::NetworkPolicy)
        .into_iter()
        .filter(|row| row.namespace.as_deref() != Some("ledger-sync"))
        .collect();
    std::collections::BTreeMap::from([
        (
            ResourceKind::Service,
            vec![Step::Failed(
                QueryErrorKind::Forbidden,
                "services is forbidden for this user".to_owned(),
            )],
        ),
        (
            ResourceKind::NetworkPolicy,
            vec![Step::Rows(
                policies,
                ResultScope::Partial {
                    missing: vec!["namespace ledger-sync".to_owned()],
                },
            )],
        ),
        (
            ResourceKind::RoleBinding,
            vec![live(demo_kinds::rows(
                KindList::Roles,
                ResourceKind::RoleBinding,
            ))],
        ),
        (
            ResourceKind::ClusterRoleBinding,
            vec![Step::Failed(
                QueryErrorKind::Forbidden,
                "clusterrolebindings is forbidden for this user".to_owned(),
            )],
        ),
    ])
}

fn prod_payments() -> Scenario {
    let n = Some("ip-10-8-1-14.example.internal");
    let pods = vec![
        pod(
            "checkout",
            "checkout-api-7d9f8c6b5-a1b2c",
            "Running",
            (2, 2),
            0,
            n,
            9 * DAY,
        ),
        pod(
            "payments",
            "payments-gateway-5f7c9b8d6-q8r1t",
            "Running",
            (1, 1),
            0,
            n,
            9 * DAY,
        ),
        pod(
            "payments",
            "fraud-score-0",
            "Running",
            (1, 1),
            0,
            n,
            12 * DAY,
        ),
    ];
    // Listing namespaces is allowed; listing pods in billing-secure is not.
    let missing = vec!["namespace billing-secure (forbidden)".to_owned()];
    Scenario {
        namespaces: vec![
            live(vec![
                namespace("billing-secure", 200 * DAY),
                namespace("checkout", 200 * DAY),
                namespace("kube-system", 400 * DAY),
                namespace("payments", 200 * DAY),
            ]),
            Step::Hang,
        ],
        pods: vec![
            Step::Rows(pods, ResultScope::Partial { missing }),
            Step::Hang,
        ],
        deployments: vec![
            Step::Rows(
                vec![deployment(
                    "payments",
                    "payments-gateway",
                    (1, 1, 1, 1),
                    "payments-gateway:7.0.0",
                    9 * DAY,
                    true,
                )],
                ResultScope::Partial {
                    missing: vec!["namespace billing-secure (forbidden)".to_owned()],
                },
            ),
            Step::Hang,
        ],
        // Listing nodes is not allowed for this user: a typed error, not an empty list.
        nodes: vec![Step::Failed(
            QueryErrorKind::Forbidden,
            "nodes is forbidden: User \"demo-user\" cannot list resource \"nodes\" at the cluster scope"
                .to_owned(),
        )],
        kinds: prod_kinds(),
        version: Some("v1.33.7".to_owned()),
        ..Scenario::default()
    }
}

fn edge_lab() -> Scenario {
    let expired = "the sign-in plugin reported an expired token; sign in again";
    Scenario {
        namespaces: vec![Step::Failed(
            QueryErrorKind::AuthExpired,
            expired.to_owned(),
        )],
        pods: vec![Step::Failed(
            QueryErrorKind::AuthExpired,
            expired.to_owned(),
        )],
        deployments: vec![Step::Failed(
            QueryErrorKind::AuthExpired,
            expired.to_owned(),
        )],
        nodes: vec![Step::Failed(
            QueryErrorKind::AuthExpired,
            expired.to_owned(),
        )],
        ..Scenario::default()
    }
}

impl super::FixtureBackend {
    /// The demo contexts with some renamed and more appended, for screens that must cope with
    /// long machine names (UXR-C1, C2 in `docs/plans/ux-recheck.md`). Each `(old, new)` pair in
    /// `renames` gives the demo context `old` the id `new` and keeps its data and server; each
    /// name in `extra` is appended as a context with no data. Names are fictional (rule E7).
    pub fn demo_with_names(renames: &[(&str, &str)], extra: &[&str]) -> Self {
        let mut contexts = contexts(Duration::from_hours(1));
        for (info, _) in &mut contexts {
            if let Some((_, new)) = renames.iter().find(|(old, _)| info.id.0 == *old) {
                info.id = kubecortex_core::ContextId((*new).to_owned());
                info.cluster = (*new).to_owned();
            }
        }
        for name in extra {
            let mut info = context_info(name, "~/.kube/config", false);
            "https://api.example.com:6443".clone_into(&mut info.server);
            contexts.push((info, Scenario::default()));
        }
        Self::new(contexts)
    }
}
