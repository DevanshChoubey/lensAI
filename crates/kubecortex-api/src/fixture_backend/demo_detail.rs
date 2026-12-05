//! Detail, YAML, events and logs for a few `staging-eu` demo pods, matching the design mock
//! (`design/mock/index.html`). All of it is fictional (rule E7).

use super::{FIXTURE_RESOURCE_VERSION, LogStep, Step, fixture_epoch};
use kubecortex_core::{
    ConditionStatus, ContainerDetail, ContainerState, EventRow, EventType, OwnerRef, PodCondition,
    PodDetail, PodRow, ResultScope,
};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

const MIN: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);

type PodKey = (String, String);

/// Everything the demo scripts for `staging-eu`'s pod reads.
pub(super) struct StagingDetail {
    pub(super) pod_details: BTreeMap<PodKey, PodDetail>,
    pub(super) yaml: BTreeMap<PodKey, String>,
    pub(super) events: Vec<Step<EventRow>>,
    pub(super) logs: BTreeMap<PodKey, Vec<LogStep>>,
}

fn ago(age: Duration) -> Option<SystemTime> {
    fixture_epoch().checked_sub(age)
}

fn row(rows: &[PodRow], name: &str) -> Option<PodRow> {
    rows.iter().find(|r| r.name == name).cloned()
}

fn labels(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn condition(kind: &str, status: ConditionStatus, reason: &str, message: &str) -> PodCondition {
    PodCondition {
        kind: kind.to_owned(),
        status,
        reason: reason.to_owned(),
        message: message.to_owned(),
    }
}

fn running(name: &str, image: &str, age: Duration) -> ContainerDetail {
    ContainerDetail {
        name: name.to_owned(),
        image: image.to_owned(),
        ready: true,
        restarts: 0,
        state: ContainerState::Running { started: ago(age) },
        last_termination: None,
    }
}

fn gateway(row: PodRow) -> PodDetail {
    let message = format!(
        "back-off 5m0s restarting failed container=gateway pod={}_payments",
        row.name
    );
    let container = ContainerDetail {
        name: "gateway".to_owned(),
        image: "registry.example.com/payments-gateway:7.0.0".to_owned(),
        ready: false,
        restarts: row.restarts,
        state: ContainerState::Waiting {
            reason: "CrashLoopBackOff".to_owned(),
            message,
        },
        last_termination: Some(ContainerState::Terminated {
            reason: "Error".to_owned(),
            exit_code: 1,
            finished: ago(2 * MIN),
        }),
    };
    let unready = "containers with unready status: [gateway]";
    PodDetail {
        row,
        labels: labels(&[
            ("app", "payments-gateway"),
            ("pod-template-hash", "66b4d7c8f"),
            ("team", "payments-core"),
            ("tier", "backend"),
        ]),
        annotations: labels(&[("prometheus.io/scrape", "true")]),
        containers: vec![container],
        conditions: vec![
            condition("Initialized", ConditionStatus::True, "", ""),
            condition(
                "Ready",
                ConditionStatus::False,
                "ContainersNotReady",
                unready,
            ),
            condition(
                "ContainersReady",
                ConditionStatus::False,
                "ContainersNotReady",
                unready,
            ),
            condition("PodScheduled", ConditionStatus::True, "", ""),
        ],
        owner: Some(OwnerRef {
            kind: "ReplicaSet".to_owned(),
            name: "payments-gateway-66b4d7c8f".to_owned(),
        }),
        pod_ip: Some("10.42.1.34".to_owned()),
        qos_class: Some("Burstable".to_owned()),
        service_account: Some("payments-gateway".to_owned()),
    }
}

fn checkout(row: PodRow) -> PodDetail {
    let age = 3 * HOUR + 12 * MIN;
    PodDetail {
        row,
        labels: labels(&[
            ("app", "checkout-api"),
            ("pod-template-hash", "7d9f8c6b5"),
            ("team", "checkout"),
            ("tier", "backend"),
        ]),
        annotations: BTreeMap::new(),
        containers: vec![
            running("api", "registry.example.com/checkout-api:4.12.0", age),
            running("proxy", "registry.example.com/edge-sidecar:1.3.0", age),
        ],
        conditions: vec![
            condition("Initialized", ConditionStatus::True, "", ""),
            condition("Ready", ConditionStatus::True, "", ""),
            condition("ContainersReady", ConditionStatus::True, "", ""),
            condition("PodScheduled", ConditionStatus::True, "", ""),
        ],
        owner: Some(OwnerRef {
            kind: "ReplicaSet".to_owned(),
            name: "checkout-api-7d9f8c6b5".to_owned(),
        }),
        pod_ip: Some("10.42.1.17".to_owned()),
        qos_class: Some("Burstable".to_owned()),
        service_account: Some("checkout-api".to_owned()),
    }
}

fn fraud_score(row: PodRow) -> PodDetail {
    let message = "0/4 nodes are available: 1 node(s) were unschedulable, 1 node(s) had untolerated \
         taint, 2 Insufficient memory.";
    PodDetail {
        row,
        labels: labels(&[("app", "fraud-score"), ("team", "payments-core")]),
        annotations: BTreeMap::new(),
        containers: vec![ContainerDetail {
            name: "fraud-score".to_owned(),
            image: "registry.example.com/fraud-score:2.8.1".to_owned(),
            ready: false,
            restarts: 0,
            state: ContainerState::Unknown,
            last_termination: None,
        }],
        conditions: vec![condition(
            "PodScheduled",
            ConditionStatus::False,
            "Unschedulable",
            message,
        )],
        owner: Some(OwnerRef {
            kind: "StatefulSet".to_owned(),
            name: "fraud-score".to_owned(),
        }),
        pod_ip: None,
        qos_class: Some("Burstable".to_owned()),
        service_account: Some("default".to_owned()),
    }
}

/// A short YAML view of `detail`: enough fields to read, none of them real.
fn render_yaml(detail: &PodDetail) -> String {
    let mut lines = vec![
        "apiVersion: v1".to_owned(),
        "kind: Pod".to_owned(),
        "metadata:".to_owned(),
        format!("  name: {}", detail.row.name),
        format!("  namespace: {}", detail.row.namespace),
        format!("  resourceVersion: \"{FIXTURE_RESOURCE_VERSION}\""),
        "  labels:".to_owned(),
    ];
    lines.extend(detail.labels.iter().map(|(k, v)| format!("    {k}: {v}")));
    if let Some(owner) = &detail.owner {
        lines.push("  ownerReferences:".to_owned());
        lines.push(format!("  - kind: {}", owner.kind));
        lines.push(format!("    name: {}", owner.name));
        lines.push("    controller: true".to_owned());
    }
    lines.push("spec:".to_owned());
    if let Some(sa) = &detail.service_account {
        lines.push(format!("  serviceAccountName: {sa}"));
    }
    lines.push("  containers:".to_owned());
    for c in &detail.containers {
        lines.push(format!("  - name: {}", c.name));
        lines.push(format!("    image: {}", c.image));
    }
    lines.push("status:".to_owned());
    lines.push(format!("  phase: {:?}", detail.row.phase));
    if let Some(ip) = &detail.pod_ip {
        lines.push(format!("  podIP: {ip}"));
    }
    lines.push(String::new());
    lines.join("\n")
}

fn event(
    (kind, name, namespace): (&str, &str, &str),
    event_type: EventType,
    (reason, message): (&str, &str),
    count: u32,
    last: Duration,
) -> EventRow {
    EventRow {
        namespace: namespace.to_owned(),
        involved: (kind.to_owned(), name.to_owned()),
        event_type,
        reason: reason.to_owned(),
        message: message.to_owned(),
        count,
        first_seen: ago(last + 50 * MIN),
        last_seen: ago(last),
    }
}

fn events() -> Vec<EventRow> {
    let lm5sd = ("Pod", "payments-gateway-66b4d7c8f-lm5sd", "payments");
    vec![
        event(
            lm5sd,
            EventType::Warning,
            ("BackOff", "Back-off restarting failed container gateway"),
            212,
            MIN,
        ),
        event(
            ("Pod", "ledger-sync-api-84cf6d5b9-pp3fj", "ledger-sync"),
            EventType::Warning,
            (
                "Failed",
                "Failed to pull image \"registry.example.com/ledger-sync-api:1.9.0-rc2\": not found",
            ),
            6,
            2 * MIN,
        ),
        event(
            ("Pod", "fraud-score-1", "payments"),
            EventType::Warning,
            (
                "FailedScheduling",
                "0/4 nodes are available: 1 node(s) were unschedulable, 1 node(s) had \
                 untolerated taint, 2 Insufficient memory.",
            ),
            9,
            3 * MIN,
        ),
        event(
            ("Deployment", "payments-gateway", "payments"),
            EventType::Normal,
            (
                "ScalingReplicaSet",
                "Scaled up replica set payments-gateway-66b4d7c8f to 2",
            ),
            1,
            5 * MIN,
        ),
        event(
            lm5sd,
            EventType::Normal,
            ("Pulled", "Container image already present on machine"),
            18,
            3 * MIN,
        ),
    ]
}

fn line(text: &str) -> LogStep {
    LogStep::Line(text.to_owned())
}

fn gateway_logs() -> Vec<LogStep> {
    vec![
        line("14:06:40.118 INFO  payments-gateway 7.0.0 starting"),
        line("14:06:40.931 WARN  ledger-db.example.com:5432 slow to resolve (1.2s)"),
        line("14:06:41.002 FATAL dial tcp ledger-db.example.com:5432: connect: connection refused"),
        LogStep::End,
    ]
}

fn checkout_logs() -> Vec<LogStep> {
    vec![
        line("14:06:30.101 INFO  GET /api/cart/41823 200 18ms"),
        line("14:06:30.640 INFO  POST /api/checkout 201 142ms"),
        line("14:06:31.012 WARN  payments upstream slow: 2.1s (budget 800ms)"),
        line("14:06:31.300 INFO  GET /healthz 200 1ms"),
        line("14:06:32.044 ERROR payments-gateway: 503 Service Unavailable, retry 1 of 3"),
        line("14:06:32.518 INFO  GET /api/cart/41827 200 21ms"),
        line("14:06:33.207 ERROR payments-gateway: 503 Service Unavailable, retry 3 of 3"),
        line("14:06:33.210 WARN  circuit open for payments-gateway for 30s"),
        line("14:06:34.002 INFO  POST /api/checkout 202 queued order 7731 for retry"),
    ]
}

/// The detail, YAML, events and logs for the demo's `staging-eu` pods in `rows`.
pub(super) fn staging(rows: &[PodRow]) -> StagingDetail {
    let details: Vec<(PodDetail, Vec<LogStep>)> = [
        row(rows, "payments-gateway-66b4d7c8f-lm5sd").map(|r| (gateway(r), gateway_logs())),
        row(rows, "checkout-api-7d9f8c6b5-2xkqp").map(|r| (checkout(r), checkout_logs())),
        row(rows, "fraud-score-1").map(|r| (fraud_score(r), Vec::new())),
    ]
    .into_iter()
    .flatten()
    .collect();
    let key = |d: &PodDetail| (d.row.namespace.clone(), d.row.name.clone());
    StagingDetail {
        yaml: details
            .iter()
            .map(|(d, _)| (key(d), render_yaml(d)))
            .collect(),
        logs: details
            .iter()
            .filter(|(_, logs)| !logs.is_empty())
            .map(|(d, logs)| (key(d), logs.clone()))
            .collect(),
        pod_details: details.into_iter().map(|(d, _)| (key(&d), d)).collect(),
        events: vec![Step::Rows(events(), ResultScope::Complete), Step::Hang],
    }
}
