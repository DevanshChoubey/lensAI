//! The four demo contexts, named as in the design mock (`design/mock/index.html`). All data is
//! fictional (rule E7).

use super::{Scenario, Step, context_info, demo_detail, namespace, pod};
use lens_core::{ContextInfo, NamespaceRow, PodRow, QueryErrorKind, ResultScope};
use std::time::Duration;

const MIN: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

pub(super) fn contexts(drop_after: Duration) -> Vec<(ContextInfo, Scenario)> {
    vec![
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
    ]
}

fn live<T>(rows: Vec<T>) -> Step<T> {
    Step::Rows(rows, ResultScope::Complete)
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
        ..Scenario::default()
    }
}

fn staging_pods() -> Vec<PodRow> {
    let n1 = Some("ip-10-4-1-21.example.internal");
    let n2 = Some("ip-10-4-2-57.example.internal");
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
        pod(
            "checkout",
            "cart-worker-5c8b7f9d4-hh2lz",
            "Running",
            (1, 1),
            0,
            n1,
            6 * DAY,
        ),
        pod(
            "ingress",
            "edge-proxy-6c9d8f7b4-4m2wx",
            "Running",
            (1, 1),
            0,
            n1,
            21 * DAY,
        ),
        pod(
            "ledger-sync",
            "ledger-sync-api-84cf6d5b9-pp3fj",
            "ImagePullBackOff",
            (0, 1),
            0,
            n1,
            8 * MIN,
        ),
        pod(
            "payments",
            "fraud-score-1",
            "Pending",
            (0, 1),
            0,
            None,
            14 * MIN,
        ),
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
    Scenario {
        namespaces: vec![
            live(staging_namespaces()),
            Step::Wait(drop_after),
            Step::Dropped,
        ],
        pods: vec![live(rows), Step::Wait(drop_after), Step::Dropped],
        pod_details: detail.pod_details,
        yaml: detail.yaml,
        events: detail.events,
        logs: detail.logs,
        ..Scenario::default()
    }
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
        ..Scenario::default()
    }
}
