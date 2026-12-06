//! The fixture's Wave 4 lists, secrets, discovery and metrics. Every name, number and column is
//! taken from the design mock (`design/mock/index.html`, the `KINDS`, `SECRETS`, `CRD_GROUPS` and
//! `NODES` constants); the mock is the provenance. Values are obviously fictional (rule E7).

use super::{Step, fixture_epoch};
use kubecortex_core::{
    Access, ApiGroupKinds, Cell, CrdKind, CustomList, KindList, KindRow, NodeUsage, ResourceKind,
    ResultScope, SecretKey, SecretRow, Tone,
};
use std::time::Duration;

/// Mock `KINDS` rows, one string per column, in the mock's column order. Empty means none.
type Raw = &'static [&'static [&'static str]];

const STATEFULSETS: Raw = &[
    &[
        "fraud-score",
        "payments",
        "1/2",
        "fraud-score-headless",
        "12d",
    ],
    &["ledger-cache", "ledger-sync", "1/1", "ledger-cache", "70d"],
];
const DAEMONSETS: Raw = &[
    &["node-exporter", "monitoring", "4", "3", "all nodes", "41d"],
    &["log-shipper", "monitoring", "1", "1", "tier=edge", "41d"],
];
const JOBS: Raw = &[
    &[
        "ledger-export-29421840",
        "ledger-sync",
        "1/1",
        "2m14s",
        "Complete",
        "41m",
    ],
    &[
        "ledger-export-29421780",
        "ledger-sync",
        "1/1",
        "2m09s",
        "Complete",
        "1h41m",
    ],
    &[
        "db-migrate-7-0-0",
        "payments",
        "0/1",
        "4m00s",
        "Failed",
        "55m",
    ],
    &[
        "reindex-carts",
        "checkout",
        "1/1",
        "11m30s",
        "Complete",
        "3d",
    ],
];
const CRONJOBS: Raw = &[
    &[
        "ledger-export",
        "ledger-sync",
        "0 * * * *",
        "No",
        "41m ago",
        "in 19m",
    ],
    &[
        "cart-cleanup",
        "checkout",
        "30 2 * * *",
        "Yes",
        "2d ago",
        "suspended",
    ],
];
// Endpoints follow this fixture's pod list (ready pods of the service's pods), not the mock's
// numbers, so a Service's list cell and the endpoints its detail links agree.
const SERVICES: Raw = &[
    &[
        "checkout-api",
        "checkout",
        "ClusterIP",
        "10.43.12.40",
        "80/TCP",
        "2 of 2",
    ],
    &[
        "payments-gateway",
        "payments",
        "ClusterIP",
        "10.43.18.7",
        "80/TCP",
        "0 of 2",
    ],
    &[
        "edge-proxy",
        "ingress",
        "LoadBalancer",
        "10.43.0.90",
        "80/TCP, 443/TCP",
        "1 of 1",
    ],
    &[
        "fraud-score-headless",
        "payments",
        "Headless",
        "None",
        "9100/TCP",
        "1 of 2",
    ],
];
const INGRESSES: Raw = &[
    &["shop", "ingress", "edge", "shop.example.com", "10.4.0.50"],
    &["api", "ingress", "edge", "api.example.com", "10.4.0.50"],
    &[
        "dashboards",
        "monitoring",
        "edge",
        "dash.example.com",
        "pending",
    ],
];
const NETPOL: Raw = &[
    &[
        "payments-default-deny",
        "payments",
        "all pods",
        "Ingress, Egress",
    ],
    &[
        "allow-checkout-to-gateway",
        "payments",
        "app=payments-gateway",
        "Ingress",
    ],
    &[
        "allow-ledger-db-egress",
        "ledger-sync",
        "app=ledger-sync-api",
        "Egress",
    ],
];
const CONFIGMAPS: Raw = &[
    &["gateway-config", "payments", "4", "240d"],
    &["checkout-flags", "checkout", "12", "9d"],
    &["kube-root-ca.crt", "checkout", "1", "118d"],
];
const HPA: Raw = &[
    &[
        "checkout-api",
        "checkout",
        "Deployment/checkout-api",
        "2 / 10",
        "2",
        "41% / 70%",
    ],
    &[
        "cart-worker",
        "checkout",
        "Deployment/cart-worker",
        "1 / 6",
        "1",
        "18% / 70%",
    ],
];
const PVC: Raw = &[
    &[
        "data-fraud-score-0",
        "payments",
        "Bound",
        "pvc-3f2a91c0",
        "20Gi",
        "standard",
    ],
    &[
        "data-fraud-score-1",
        "payments",
        "Pending",
        "",
        "",
        "standard",
    ],
    &[
        "ledger-cache-0",
        "ledger-sync",
        "Bound",
        "pvc-77b0d1e4",
        "5Gi",
        "fast",
    ],
];
const PV: Raw = &[
    &[
        "pvc-3f2a91c0",
        "20Gi",
        "RWO",
        "Delete",
        "Bound",
        "payments/data-fraud-score-0",
    ],
    &[
        "pvc-77b0d1e4",
        "5Gi",
        "RWO",
        "Retain",
        "Bound",
        "ledger-sync/ledger-cache-0",
    ],
];
const SC: Raw = &[
    &[
        "standard",
        "csi.example.com/block",
        "Delete",
        "WaitForFirstConsumer",
        "Yes",
    ],
    &["fast", "csi.example.com/ssd", "Retain", "Immediate", "No"],
];
const SA: Raw = &[
    &["payments-gateway", "payments", "2", "240d"],
    &["checkout-api", "checkout", "1", "118d"],
    &["deploy-bot", "kube-system", "3", "300d"],
];
/// Mock `roles` rows: Name, Kind, Namespace, Role, Subjects.
const ROLES: Raw = &[
    &[
        "payments-readers",
        "RoleBinding",
        "payments",
        "view",
        "group payments-oncall",
    ],
    &[
        "deploy-bot-admin",
        "ClusterRoleBinding",
        "",
        "cluster-admin",
        "sa kube-system/deploy-bot",
    ],
    &[
        "checkout-edit",
        "RoleBinding",
        "checkout",
        "edit",
        "group checkout-devs",
    ],
];

/// The mock rows of a list.
fn raw(list: KindList) -> Raw {
    match list {
        KindList::StatefulSets => STATEFULSETS,
        KindList::DaemonSets => DAEMONSETS,
        KindList::Jobs => JOBS,
        KindList::CronJobs => CRONJOBS,
        KindList::Services => SERVICES,
        KindList::Ingresses => INGRESSES,
        KindList::NetworkPolicies => NETPOL,
        KindList::ConfigMaps => CONFIGMAPS,
        KindList::Autoscalers => HPA,
        KindList::VolumeClaims => PVC,
        KindList::Volumes => PV,
        KindList::StorageClasses => SC,
        KindList::ServiceAccounts => SA,
        KindList::Roles => ROLES,
    }
}

/// An age such as `3d`, `1h41m`, `55m` as a duration.
fn age(text: &str) -> Option<Duration> {
    let mut total = 0_u64;
    let mut digits = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            continue;
        }
        let n: u64 = digits.parse().ok()?;
        digits.clear();
        total += n * match ch {
            'd' => 86_400,
            'h' => 3_600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
    }
    digits.is_empty().then(|| Duration::from_secs(total))
}

/// The tone of a ready count: ok when complete, idle at 0/0, bad on any shortfall (the mock
/// paints fraud-score 1/2 red; the same rule as the KubeCortex converter).
fn ready_tone(have: u32, want: u32) -> Tone {
    match (have == want, want) {
        (true, 0) => Tone::Idle,
        (true, _) => Tone::Ok,
        (false, _) => Tone::Bad,
    }
}

/// `a<sep>b` as a ready count.
fn ready_count(text: &str, sep: &str) -> Option<Cell> {
    let (have, want) = text.split_once(sep)?;
    let (have, want) = (have.parse().ok()?, want.parse().ok()?);
    Some(Cell::Count {
        have,
        want,
        tone: ready_tone(have, want),
    })
}

/// `a/b` job completions: ok when complete, bad when the job failed, else a warning while short
/// (the job may still run). The same rule as the KubeCortex converter.
fn count(text: &str, failed: bool) -> Option<Cell> {
    let (have, want) = text.split_once('/')?;
    let (have, want): (u32, u32) = (have.parse().ok()?, want.parse().ok()?);
    let tone = match (have == want, failed) {
        (true, _) => Tone::Ok,
        (false, true) => Tone::Bad,
        (false, false) => Tone::Warn,
    };
    Some(Cell::Count { have, want, tone })
}

/// `41% / 70%` as a status: ok at or under the target, a warning over it (the KubeCortex rule).
fn hpa_cpu(text: &str) -> Option<Cell> {
    let (now, wanted) = text.split_once(" / ")?;
    let now: u32 = now.strip_suffix('%')?.parse().ok()?;
    let wanted: u32 = wanted.strip_suffix('%')?.parse().ok()?;
    Some(Cell::Status {
        tone: if now > wanted { Tone::Warn } else { Tone::Ok },
        label: text.to_owned(),
    })
}

fn status(text: &str) -> Cell {
    let tone = match text {
        "Complete" | "Bound" => Tone::Ok,
        "Pending" => Tone::Warn,
        "Failed" => Tone::Bad,
        _ => Tone::Idle,
    };
    Cell::Status {
        tone,
        label: text.to_owned(),
    }
}

/// One cell of a mock row, by its column.
fn cell(list: KindList, column: &str, text: &str, row: &[&str]) -> Cell {
    if text.is_empty() {
        return Cell::None;
    }
    let converted = match (list, column) {
        (KindList::StatefulSets, "Ready") => ready_count(text, "/"),
        (KindList::Services, "Endpoints") => ready_count(text, " of "),
        (KindList::Jobs, "Completions") => count(text, row.get(4) == Some(&"Failed")),
        (KindList::DaemonSets, "Ready") => {
            let (have, want) = (text.parse().ok(), row.get(2).and_then(|d| d.parse().ok()));
            have.zip(want).map(|(have, want): (u32, u32)| Cell::Count {
                have,
                want,
                tone: ready_tone(have, want),
            })
        }
        (KindList::ConfigMaps, "Keys")
        | (KindList::DaemonSets, "Desired")
        | (KindList::ServiceAccounts, "Bound roles")
        | (KindList::Autoscalers, "Replicas") => text.parse().ok().map(Cell::Number),
        (KindList::Autoscalers, "CPU now / target") => hpa_cpu(text),
        (KindList::Jobs, "Duration") => age(text).map(Cell::Duration),
        (_, "Age") => age(text).and_then(|a| fixture_epoch().checked_sub(a).map(Cell::Time)),
        (KindList::Jobs | KindList::VolumeClaims | KindList::Volumes, "Status") => {
            Some(status(text))
        }
        _ => None,
    };
    converted.unwrap_or_else(|| Cell::Text(text.to_owned()))
}

/// The kind of a mock row: the Roles list holds both binding kinds.
fn row_kind(list: KindList, row: &[&str]) -> Option<ResourceKind> {
    if list == KindList::Roles && row.get(1) == Some(&"ClusterRoleBinding") {
        return Some(ResourceKind::ClusterRoleBinding);
    }
    list.kinds().first().copied()
}

/// The rows of one resource kind of a list, as the list's converter would produce them.
pub(super) fn rows(list: KindList, kind: ResourceKind) -> Vec<KindRow> {
    let columns = list.columns();
    raw(list)
        .iter()
        .filter(|row| row_kind(list, row) == Some(kind))
        .map(|row| {
            let namespace = columns
                .iter()
                .position(|c| *c == "Namespace")
                .and_then(|i| row.get(i))
                .filter(|ns| !ns.is_empty())
                .map(|ns| (*ns).to_owned());
            let cells = columns
                .iter()
                .zip(row.iter())
                .map(|(column, text)| cell(list, column, text, row))
                .collect();
            let created = columns
                .iter()
                .position(|c| *c == "Age")
                .and_then(|i| row.get(i))
                .and_then(|a| age(a))
                .and_then(|a| fixture_epoch().checked_sub(a));
            KindRow {
                kind: Some(kind),
                name: row.first().map_or_default(|n| (*n).to_owned()),
                namespace,
                created,
                cells,
            }
        })
        .collect()
}

/// Every kind of every list, complete: the full `staging-eu` set.
pub(super) fn all_lists() -> Vec<(ResourceKind, Vec<Step<KindRow>>)> {
    KindList::ALL
        .iter()
        .flat_map(|list| list.kinds().iter().map(|kind| (*list, *kind)))
        .map(|(list, kind)| {
            (
                kind,
                vec![Step::Rows(rows(list, kind), ResultScope::Complete)],
            )
        })
        .collect()
}

/// Mock `SECRETS` with the key sizes the mock shows (`name.len() * 9` bytes per key).
pub(crate) fn secrets() -> Vec<SecretRow> {
    let key = |name: &str| SecretKey {
        name: name.to_owned(),
        bytes: u64::try_from(name.len() * 9).unwrap_or(u64::MAX),
    };
    let row = |name: &str, namespace: &str, type_: &str, keys: &[&str], days: u64| SecretRow {
        name: name.to_owned(),
        namespace: namespace.to_owned(),
        type_: type_.to_owned(),
        keys: keys.iter().map(|k| key(k)).collect(),
        created: fixture_epoch().checked_sub(Duration::from_hours(24 * days)),
    };
    vec![
        row(
            "payments-gateway-db",
            "payments",
            "Opaque",
            &["host", "user", "password"],
            240,
        ),
        row(
            "checkout-api-tls",
            "checkout",
            "kubernetes.io/tls",
            &["tls.crt", "tls.key"],
            60,
        ),
        row(
            "registry-pull",
            "checkout",
            "kubernetes.io/dockerconfigjson",
            &[".dockerconfigjson"],
            300,
        ),
    ]
}

/// Mock `CRD_GROUPS`: kind names and instance counts; `Constraint forbidden` is not listable.
pub(super) fn discovery() -> Vec<ApiGroupKinds> {
    let group = |name: &str, kinds: &[(&str, &str, bool)], access: Access| ApiGroupKinds {
        group: name.to_owned(),
        kinds: kinds
            .iter()
            .map(|(kind, plural, namespaced)| CrdKind {
                group: name.to_owned(),
                version: "v1".to_owned(),
                kind: (*kind).to_owned(),
                plural: (*plural).to_owned(),
                namespaced: *namespaced,
                access,
            })
            .collect(),
    };
    vec![
        group(
            "argoproj.io",
            &[
                ("Application", "applications", true),
                ("AppProject", "appprojects", true),
            ],
            Access::Listable,
        ),
        group(
            "cert-manager.io",
            &[
                ("Certificate", "certificates", true),
                ("ClusterIssuer", "clusterissuers", false),
                ("Issuer", "issuers", true),
            ],
            Access::Listable,
        ),
        group(
            "external-secrets.io",
            &[
                ("ExternalSecret", "externalsecrets", true),
                ("SecretStore", "secretstores", true),
            ],
            Access::Listable,
        ),
        group(
            "gateway.networking.k8s.io",
            &[
                ("Gateway", "gateways", true),
                ("HTTPRoute", "httproutes", true),
            ],
            Access::Listable,
        ),
        group(
            "monitoring.example.com",
            &[
                ("PrometheusRule", "prometheusrules", true),
                ("ServiceMonitor", "servicemonitors", true),
            ],
            Access::Listable,
        ),
        group(
            "policy.example.com",
            &[("Constraint", "constraints", false)],
            Access::Forbidden,
        ),
    ]
}

/// The mock's `Certificate` instances (CRD detail: Name, Namespace, Ready, Age).
pub(super) fn certificates() -> CustomList {
    let row = |name: &str, namespace: &str, ready: &str, hours: u64| {
        let tone = if ready == "True" { Tone::Ok } else { Tone::Bad };
        KindRow {
            kind: None,
            name: name.to_owned(),
            namespace: Some(namespace.to_owned()),
            created: fixture_epoch().checked_sub(Duration::from_hours(hours)),
            cells: vec![
                Cell::Text(name.to_owned()),
                Cell::Text(namespace.to_owned()),
                Cell::Status {
                    tone,
                    label: ready.to_owned(),
                },
                fixture_epoch()
                    .checked_sub(Duration::from_hours(hours))
                    .map_or(Cell::None, Cell::Time),
            ],
        }
    };
    CustomList {
        columns: ["Name", "Namespace", "Ready", "Age"]
            .map(str::to_owned)
            .to_vec(),
        rows: vec![
            row("shop-tls", "ingress", "True", 24 * 60),
            row("api-tls", "ingress", "True", 24 * 60),
            row("dash-tls", "monitoring", "False", 2),
        ],
    }
}

/// The mock's node use (`NODES` cpu and mem of the three nodes that have it; the `NotReady` node
/// has none). Memory is the mock's GiB figure rounded to a whole KiB.
pub(super) fn metrics() -> Vec<NodeUsage> {
    let at = fixture_epoch()
        .checked_sub(Duration::from_secs(30))
        .unwrap_or_else(fixture_epoch);
    let usage = |node: &str, millis: u64, kib: u64| NodeUsage {
        node: node.to_owned(),
        cpu_millis: millis,
        memory_bytes: kib * 1024,
        at,
    };
    vec![
        usage("ip-10-4-1-21.example.internal", 2650, 11_744_051),
        usage("ip-10-4-2-57.example.internal", 3720, 15_309_210),
        usage("ip-10-4-3-08.example.internal", 410, 3_250_586),
    ]
}
