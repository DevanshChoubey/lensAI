//! The fixture's Insights data (Wave 40): fictional Trivy Operator reports and `OpenCost`
//! allocations for every state the mock draws. CVE ids are `CVE-2099-...`, prices are made up.

use super::fixture_epoch;
use kubecortex_core::{
    Cents, CostAmounts, CostGroup, CostReply, CostRow, CostRowValue, CostSourceStatus, CostUsage,
    CostWindow, ImageRef, OpenCostService, ProxyAccess, ReportDetail, ReportKey, ReportSummary,
    RunningContainer, VulnCounts, VulnFinding, VulnRead, VulnSeverity, WorkloadName,
};
use std::sync::Mutex;
use std::time::Duration;

/// Which Vulnerabilities state the fixture answers with (the mock's `w40v`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VulnScenario {
    /// Trivy Operator installed, reports fresh.
    #[default]
    Reports,
    /// The CRD is not served.
    NotInstalled,
    /// Every report is 3 days older than in `Reports`.
    Stale,
    /// `metrics-relay` has no report.
    NoReport,
}

/// Which Cost state the fixture answers with (the mock's `w40c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CostScenario {
    /// `OpenCost` answers.
    #[default]
    Reachable,
    /// No `OpenCost` Service.
    NotInstalled,
    /// The service proxy answers 403.
    Forbidden,
    /// `OpenCost` answers with no allocation.
    NoData,
    /// `OpenCost` sends a memory cost that is not finite for `orders-worker` and `checkout`.
    NotFinite,
}

/// The scripted scenarios, shared by clones of the backend.
#[derive(Debug, Default)]
pub(super) struct Scenarios {
    vulns: Mutex<VulnScenario>,
    cost: Mutex<CostScenario>,
}

impl Scenarios {
    pub(super) fn set_vulns(&self, s: VulnScenario) {
        *self
            .vulns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = s;
    }

    pub(super) fn set_cost(&self, s: CostScenario) {
        *self
            .cost
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = s;
    }

    fn vulns(&self) -> VulnScenario {
        *self
            .vulns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn cost(&self) -> CostScenario {
        *self
            .cost
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// slug, image, critical, high, medium, low, minutes since the scan, workload kind, namespace.
type Image = (
    &'static str,
    &'static str,
    u64,
    u64,
    u64,
    u64,
    u64,
    &'static str,
    &'static str,
);

const IMAGES: [Image; 8] = [
    (
        "checkout-api",
        "registry.example.com/checkout-api:4.12.0",
        0,
        2,
        9,
        4,
        190,
        "Deployment",
        "checkout",
    ),
    (
        "cart-worker",
        "registry.example.com/cart-worker:2.3.1",
        1,
        4,
        11,
        2,
        190,
        "Deployment",
        "checkout",
    ),
    (
        "payments-gateway",
        "registry.example.com/payments-gateway:7.0.0",
        0,
        0,
        3,
        1,
        310,
        "Deployment",
        "payments",
    ),
    (
        "edge-proxy",
        "registry.example.com/edge-proxy:1.27.3",
        2,
        5,
        14,
        6,
        22 * 60,
        "Deployment",
        "ingress",
    ),
    (
        "fraud-score",
        "registry.example.com/fraud-score:3.1.0",
        1,
        3,
        7,
        0,
        240,
        "StatefulSet",
        "payments",
    ),
    (
        "ledger-export",
        "registry.example.com/ledger-export:2.0.1",
        0,
        1,
        2,
        0,
        95,
        "CronJob",
        "ledger-sync",
    ),
    (
        "metrics-relay",
        "registry.example.com/metrics-relay:0.8.4",
        0,
        1,
        5,
        3,
        420,
        "Deployment",
        "monitoring",
    ),
    (
        "node-exporter",
        "registry.example.com/node-exporter:1.8.2",
        0,
        0,
        0,
        0,
        600,
        "DaemonSet",
        "monitoring",
    ),
];

const POOL: [(&str, &str); 10] = [
    ("libexpat", "2.5.0-r0"),
    ("zlib", "1.2.13-r0"),
    ("openssl-libs", "3.1.4-r1"),
    ("busybox", "1.36.1-r2"),
    ("curl", "8.4.0-r0"),
    ("glibc", "2.38-4"),
    ("libxml2", "2.11.5-r0"),
    ("sqlite-libs", "3.43.2-r0"),
    ("ncurses", "6.4-r0"),
    ("musl", "1.2.4-r1"),
];

fn report_key(image: &Image) -> ReportKey {
    ReportKey {
        namespace: image.8.to_owned(),
        name: image.0.to_owned(),
    }
}

/// The report summaries and running containers for `scenario`.
pub(super) fn vulnerability_read(scenario: VulnScenario) -> VulnRead {
    if scenario == VulnScenario::NotInstalled {
        return VulnRead::NotInstalled {
            crd: "vulnerabilityreports.aquasecurity.github.io".to_owned(),
        };
    }
    let extra = if scenario == VulnScenario::Stale {
        3 * 24 * 60
    } else {
        0
    };
    let mut reports = Vec::new();
    let mut running = Vec::new();
    for image in &IMAGES {
        running.push(RunningContainer {
            workload: WorkloadName {
                kind: image.7.to_owned(),
                namespace: image.8.to_owned(),
                name: image.0.to_owned(),
            },
            image: image.1.to_owned(),
            digest: None,
        });
        if scenario == VulnScenario::NoReport && image.0 == "metrics-relay" {
            continue;
        }
        let Some(parsed) = ImageRef::parse(image.1) else {
            continue;
        };
        reports.push(ReportSummary {
            key: report_key(image),
            image: parsed,
            counts: VulnCounts {
                critical: image.2,
                high: image.3,
                medium: image.4,
                low: image.5,
                unknown: 0,
            },
            scanned: fixture_epoch().checked_sub(Duration::from_secs((image.6 + extra) * 60)),
            scanner: Some("Trivy 0.58.0".to_owned()),
        });
    }
    VulnRead::Reports {
        reports,
        running,
        unreadable: Vec::new(),
    }
}

/// The full report for `key`, with made-up CVEs. `None` when the fixture has no such report.
pub(super) fn vulnerability_detail(key: &ReportKey) -> Option<ReportDetail> {
    let (seed, image) = IMAGES
        .iter()
        .enumerate()
        .find(|(_, i)| i.0 == key.name && i.8 == key.namespace)?;
    let summary = ReportSummary {
        key: report_key(image),
        image: ImageRef::parse(image.1)?,
        counts: VulnCounts {
            critical: image.2,
            high: image.3,
            medium: image.4,
            low: image.5,
            unknown: 0,
        },
        scanned: fixture_epoch().checked_sub(Duration::from_secs(image.6 * 60)),
        scanner: Some("Trivy 0.58.0".to_owned()),
    };
    let seed = u64::try_from(seed).ok()?.checked_add(1)?;
    let total = usize::try_from(image.2.checked_add(image.3)?).ok()?;
    let mut findings = Vec::new();
    for i in 0..total {
        let pick = usize::try_from(seed).ok()?.checked_add(i)? % POOL.len();
        let (package, installed) = *POOL.get(pick)?;
        let n = u64::try_from(i).ok()?;
        let critical = n < image.2;
        let fixed = (pick % 5 != 3).then(|| bump(installed));
        findings.push(VulnFinding {
            id: format!("CVE-2099-{}", 10_000 + seed * 137 + n * 411),
            severity: if critical {
                VulnSeverity::Critical
            } else {
                VulnSeverity::High
            },
            package: package.to_owned(),
            installed: installed.to_owned(),
            fixed,
        });
    }
    Some(ReportDetail {
        key: summary.key,
        scanner: summary.scanner,
        scanned: summary.scanned,
        counts: summary.counts,
        findings,
    })
}

/// The next patch of a made-up version: `1.2.13-r0` becomes `1.2.14-r0`.
fn bump(version: &str) -> String {
    let (head, tail) = version
        .split_once('-')
        .map_or((version, ""), |(h, t)| (h, t));
    let mut parts: Vec<String> = head.split('.').map(str::to_owned).collect();
    if let Some(last) = parts.last_mut()
        && let Ok(n) = last.parse::<u64>()
    {
        *last = n.saturating_add(1).to_string();
    }
    let head = parts.join(".");
    if tail.is_empty() {
        head
    } else {
        format!("{head}-{tail}")
    }
}

/// A demo namespace row (see [`NAMESPACES`]).
type NamespaceRow = (&'static str, u64, u64, u64, u64, u64, u64, u64);
/// A demo workload row (see [`WORKLOADS`]).
type WorkloadRow = (
    &'static str,
    &'static str,
    &'static str,
    u64,
    u64,
    u64,
    u64,
    u64,
    u64,
    u64,
);

/// namespace: cpu, memory, storage cents per 24 h; CPU requested and used millicores; memory
/// requested and used MiB.
const NAMESPACES: [NamespaceRow; 6] = [
    ("payments", 710, 540, 210, 3200, 1640, 9216, 6020),
    ("checkout", 820, 610, 90, 4500, 1380, 12288, 5140),
    ("ledger-sync", 260, 230, 330, 1200, 310, 4096, 1880),
    ("monitoring", 190, 270, 410, 1000, 640, 6144, 5030),
    ("ingress", 120, 90, 0, 800, 210, 1536, 760),
    ("kube-system", 150, 130, 0, 900, 520, 2560, 2110),
];

/// workload, namespace, kind, then as above.
const WORKLOADS: [WorkloadRow; 9] = [
    (
        "fraud-score",
        "payments",
        "StatefulSet",
        360,
        330,
        210,
        2000,
        1180,
        6144,
        4410,
    ),
    (
        "payments-gateway",
        "payments",
        "Deployment",
        250,
        170,
        0,
        900,
        300,
        2560,
        1210,
    ),
    (
        "checkout-api",
        "checkout",
        "Deployment",
        430,
        320,
        0,
        2250,
        640,
        3456,
        1530,
    ),
    (
        "cart-worker",
        "checkout",
        "Deployment",
        210,
        160,
        0,
        1000,
        270,
        3072,
        1120,
    ),
    (
        "orders-worker",
        "checkout",
        "Deployment",
        180,
        130,
        90,
        1250,
        470,
        5760,
        2490,
    ),
    (
        "ledger-cache",
        "ledger-sync",
        "StatefulSet",
        120,
        110,
        330,
        600,
        120,
        2048,
        1010,
    ),
    (
        "ledger-sync-api",
        "ledger-sync",
        "Deployment",
        110,
        90,
        0,
        400,
        150,
        1024,
        520,
    ),
    (
        "metrics-relay",
        "monitoring",
        "Deployment",
        90,
        150,
        410,
        500,
        310,
        3072,
        2800,
    ),
    (
        "edge-proxy",
        "ingress",
        "Deployment",
        120,
        90,
        0,
        800,
        210,
        1536,
        760,
    ),
];

fn service() -> OpenCostService {
    OpenCostService {
        namespace: "opencost".to_owned(),
        service: "opencost".to_owned(),
        port: 9003,
        version: Some("1.113.0".to_owned()),
    }
}

fn row(
    (name, namespace, kind): (&str, Option<&str>, Option<&str>),
    money: (u64, u64, u64),
    usage: (u64, u64, u64, u64),
    days: u64,
    not_finite: bool,
) -> CostRow {
    let value = if not_finite {
        CostRowValue::Unsupported {
            reason: "ramCost: it is not a finite number".to_owned(),
        }
    } else {
        CostRowValue::Known {
            amounts: CostAmounts {
                cpu: Cents::new(money.0 * days),
                memory: Cents::new(money.1 * days),
                storage: Cents::new(money.2 * days),
            },
            usage: CostUsage {
                cpu_requested_millis: usage.0,
                cpu_used_millis: usage.1,
                memory_requested_bytes: usage.2 * 1_048_576,
                memory_used_bytes: usage.3 * 1_048_576,
            },
        }
    };
    CostRow {
        name: name.to_owned(),
        namespace: namespace.map(str::to_owned),
        kind: kind.map(str::to_owned),
        value,
    }
}

/// The cost answer for `scenario`, `window` and `group`.
pub(super) fn cost_reply(
    scenario: CostScenario,
    window: CostWindow,
    group: CostGroup,
) -> CostReply {
    let days = match window {
        CostWindow::Day => 1,
        CostWindow::Week => 7,
        CostWindow::Month => 30,
    };
    let source = match scenario {
        CostScenario::NotInstalled => CostSourceStatus::NotInstalled,
        CostScenario::Forbidden => CostSourceStatus::ProxyForbidden {
            service: service(),
            detail: "services \"opencost:9003\" is forbidden: User \"dev@example.com\" cannot get resource \"services/proxy\" in API group \"\" in the namespace \"opencost\"".to_owned(),
            review: ProxyAccess::Denied,
        },
        CostScenario::NoData => CostSourceStatus::NoData { service: service() },
        CostScenario::Reachable | CostScenario::NotFinite => {
            CostSourceStatus::Reachable { service: service() }
        }
    };
    let mut rows = Vec::new();
    if matches!(source, CostSourceStatus::Reachable { .. }) {
        let bad = scenario == CostScenario::NotFinite;
        match group {
            CostGroup::Namespace => {
                for r in &NAMESPACES {
                    rows.push(row(
                        (r.0, None, None),
                        (r.1, r.2, r.3),
                        (r.4, r.5, r.6, r.7),
                        days,
                        bad && r.0 == "checkout",
                    ));
                }
            }
            CostGroup::Workload => {
                for r in &WORKLOADS {
                    rows.push(row(
                        (r.0, Some(r.1), Some(r.2)),
                        (r.3, r.4, r.5),
                        (r.6, r.7, r.8, r.9),
                        days,
                        bad && r.0 == "orders-worker",
                    ));
                }
            }
        }
        CostReply::sort_rows(&mut rows);
    }
    CostReply {
        source,
        window,
        group,
        rows,
    }
}

impl Scenarios {
    /// The vulnerability read for the current scenario.
    pub(super) fn vulnerability_read(&self) -> VulnRead {
        vulnerability_read(self.vulns())
    }

    /// The cost reply for the current scenario.
    pub(super) fn cost_reply(&self, window: CostWindow, group: CostGroup) -> CostReply {
        cost_reply(self.cost(), window, group)
    }
}

/// A value read at the fixture's instant, complete.
pub(super) fn value<T>(value: T) -> kubecortex_core::QueryResult<T> {
    kubecortex_core::QueryResult::Value(kubecortex_core::Snapshot {
        value,
        freshness: kubecortex_core::Freshness::Snapshot {
            at: fixture_epoch(),
        },
        scope: kubecortex_core::ResultScope::Complete,
    })
}
