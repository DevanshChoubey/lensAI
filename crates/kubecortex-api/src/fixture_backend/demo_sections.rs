//! The detail sections of the fixture's generic rows: Service endpoints, Ingress rules and TLS,
//! Job pods, `CronJob` runs, HPA events and `NetworkPolicy` effect. The words and rows are the design
//! mock's `kindDetail` (`design/mock/index.html`, the `X` table); the mock is the provenance. The
//! tones are set here, as a real converter would (rule C5): a Running pod is a ready endpoint.

use super::{Scenario, Step};
use kubecortex_core::{
    Cell, DetailSection, KindRow, ObjectLink, ObjectRef, PodRow, ResourceKind, SectionBody, Tone,
};
use std::time::Duration;

fn section(title: &str, body: SectionBody) -> DetailSection {
    DetailSection {
        title: title.to_owned(),
        body,
    }
}

/// The text of the row's cell at `index`, when it is a text cell.
fn text_at(row: &KindRow, index: usize) -> Option<&str> {
    match row.cells.get(index)? {
        Cell::Text(text) => Some(text),
        Cell::Count { .. }
        | Cell::Status { .. }
        | Cell::Number(_)
        | Cell::Time(_)
        | Cell::Duration(_)
        | Cell::None
        | Cell::Unknown { .. } => None,
    }
}

fn text(value: &str) -> Cell {
    Cell::Text(value.to_owned())
}

/// The pods of the scenario whose name starts with `owner-` in `namespace`.
fn pods_of<'a>(
    scenario: &'a Scenario,
    namespace: Option<&'a String>,
    owner: &'a str,
) -> impl Iterator<Item = &'a PodRow> {
    let prefix = format!("{owner}-");
    scenario
        .pods
        .iter()
        .filter_map(|step| match step {
            Step::Rows(rows, _) => Some(rows),
            Step::Dropped
            | Step::Failed(..)
            | Step::Unsupported(_)
            | Step::Wait(_)
            | Step::Until(_)
            | Step::Hang => None,
        })
        .flatten()
        .filter(move |pod| Some(&pod.namespace) == namespace && pod.name.starts_with(&prefix))
}

/// The node names in the mock's `NODES` order, whose index is the mock's `p.node`.
const NODES: [&str; 4] = [
    "ip-10-4-1-21.example.internal",
    "ip-10-4-2-57.example.internal",
    "ip-10-4-3-08.example.internal",
    "ip-10-4-1-90.example.internal",
];

/// The mock's endpoint address, `10.42.<node index>.<17 + restarts>` (`p.node ?? 0`, `p.rs`).
/// A made-up address in the private range (rule E7).
fn endpoint_ip(pod: &PodRow) -> String {
    let node = pod
        .node
        .as_deref()
        .and_then(|name| NODES.iter().position(|n| *n == name))
        .unwrap_or(0);
    format!("10.42.{node}.{}", u64::from(pod.restarts) + 17)
}

fn endpoints(scenario: &Scenario, target: &ObjectRef) -> DetailSection {
    let links: Vec<ObjectLink> = pods_of(scenario, target.namespace.as_ref(), &target.name)
        .map(|pod| ObjectLink {
            target: ObjectRef {
                context: target.context.clone(),
                namespace: Some(pod.namespace.clone()),
                kind: ResourceKind::Pod,
                name: pod.name.clone(),
            },
            label: pod.name.clone(),
            tone: Some(if pod.status == "Running" {
                Tone::Ok
            } else {
                Tone::Bad
            }),
            detail: Some(endpoint_ip(pod)),
        })
        .collect();
    if links.is_empty() {
        section(
            "Endpoints",
            SectionBody::Note(format!("Selector app={}", target.name)),
        )
    } else {
        section("Endpoints", SectionBody::Links(links))
    }
}

fn ingress(row: &KindRow, target: &ObjectRef) -> Vec<DetailSection> {
    let host = text_at(row, 3).unwrap_or_default().to_owned();
    let backend = if target.name == "api" {
        "checkout-api:80"
    } else {
        "edge-proxy:80"
    };
    let tls = ObjectLink {
        target: ObjectRef {
            context: target.context.clone(),
            namespace: target.namespace.clone(),
            kind: ResourceKind::Secret,
            name: format!("{}-tls", target.name),
        },
        label: format!("{}-tls", target.name),
        tone: None,
        // The mock's words; the demo's certificate dates are not real data.
        detail: Some("expires in 31 days".to_owned()),
    };
    vec![
        section(
            "Rules",
            SectionBody::Rows {
                columns: ["Host", "Path", "Backend"].map(str::to_owned).to_vec(),
                rows: vec![
                    vec![text(&host), text("/"), text(backend)],
                    vec![text(&host), text("/pay"), text("payments-gateway:80")],
                ],
            },
        ),
        section("TLS", SectionBody::Links(vec![tls])),
    ]
}

fn job(row: &KindRow) -> Vec<DetailSection> {
    let failed = matches!(
        row.cells.get(4),
        Some(Cell::Status {
            tone: Tone::Bad,
            ..
        })
    );
    let status = if failed {
        Cell::Status {
            tone: Tone::Bad,
            label: "Error".to_owned(),
        }
    } else {
        Cell::Status {
            tone: Tone::Idle,
            label: "Completed".to_owned(),
        }
    };
    let mut sections = Vec::new();
    if failed {
        sections.push(section(
            "Backoff",
            SectionBody::Note(
                "Backoff limit reached after 4 attempts. Last exit code 1.".to_owned(),
            ),
        ));
    }
    sections.push(section(
        "Pods",
        SectionBody::Rows {
            columns: ["Status", "Pod"].map(str::to_owned).to_vec(),
            rows: vec![vec![status, text(&format!("{}-7bqxd", row.name))]],
        },
    ));
    sections
}

fn cronjob(row: &KindRow) -> DetailSection {
    let run = |suffix: &str, minutes: u64| {
        let when = kubecortex_core::age_since(
            super::fixture_epoch()
                .checked_sub(Duration::from_mins(minutes))
                .unwrap_or_else(super::fixture_epoch),
            super::fixture_epoch(),
        );
        vec![
            Cell::Status {
                tone: Tone::Ok,
                label: "Complete".to_owned(),
            },
            text(&format!("{}-{suffix}", row.name)),
            text(&format!("{when} ago")),
        ]
    };
    section(
        "Recent jobs",
        SectionBody::Rows {
            columns: ["Status", "Job", "Started"].map(str::to_owned).to_vec(),
            rows: if row.name == "cart-cleanup" {
                // Suspended: its last run was 2 days ago, as its row says.
                vec![run("29418960", 2 * 1_440), run("29417520", 3 * 1_440)]
            } else {
                vec![run("29421840", 41), run("29421780", 101)]
            },
        },
    )
}

/// The sections of `row`'s detail, by its kind; a kind the mock gives no extras has none.
pub(super) fn sections(
    scenario: &Scenario,
    target: &ObjectRef,
    row: &KindRow,
) -> Vec<DetailSection> {
    match target.kind {
        ResourceKind::Service => vec![endpoints(scenario, target)],
        ResourceKind::Ingress => ingress(row, target),
        ResourceKind::Job => job(row),
        ResourceKind::CronJob => vec![cronjob(row)],
        ResourceKind::HorizontalPodAutoscaler => vec![section(
            "Scaling events",
            SectionBody::Note("Scaled to 2 replicas 3h ago (cpu below target).".to_owned()),
        )],
        ResourceKind::NetworkPolicy => vec![section(
            "Effect",
            SectionBody::Note(format!(
                "Pods matched: {}.",
                text_at(row, 2).unwrap_or("unknown")
            )),
        )],
        ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Deployment
        | ResourceKind::Node
        | ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::ConfigMap
        | ResourceKind::Secret
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => Vec::new(),
    }
}
