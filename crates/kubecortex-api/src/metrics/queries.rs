//! The one table that turns a [`MetricQuery`] into `PromQL` (Wave 16, `docs/plans/wave-16.md`).
//!
//! Nothing else in KubeCortex AI writes `PromQL`: the model and the UI name a closed [`MetricQuery`] and a
//! [`MetricTarget`]; label values are escaped here; a query of the wrong scope, a workload whose
//! owners are not resolved, or a value with a control character is refused, never guessed.
//! Workload queries join on `kube_pod_owner` with the owners the API resolved (owner decision
//! 21), never on pod names. Metric and label names are `pending` provenance (no exporter
//! recording yet).

use std::collections::{BTreeMap, BTreeSet};

use kubecortex_core::{
    Exporter, MetricQuery, MetricRange, MetricScope, MetricTarget, MetricsSourceStatus,
    ResourceKind, WorkloadOwners,
};
use kubecortex_kube::prometheus::{escape_label_value, quote_meta};

/// The shortest rate window, in seconds (5 minutes: several scrapes at common intervals).
const MIN_RATE_WINDOW_SECONDS: u64 = 300;

/// cAdvisor reports a cgroup for the pod itself (`container=""`) and for the pause container
/// (`container="POD"`); per-container queries leave both out.
const CADVISOR_CONTAINERS: &str = r#",container!="",container!="POD""#;

/// The series a query reads, for the probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequiredSeries {
    /// The metric name.
    pub metric: &'static str,
    /// Labels a series must carry for the query to join on it (node-exporter's `node`, which is
    /// never inferred from `instance`; a series without it is placed by its pod, see
    /// [`promql_by_pod`]). Labels every series of the exporter carries are not listed.
    pub labels: &'static [&'static str],
    /// Who exports it.
    pub exporter: Exporter,
}

/// Why a query was not built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QueryRefusal {
    /// The query is about another kind of object than the target.
    #[error("{query} is a {query_scope:?} query; the target is a {target_scope:?}")]
    ScopeMismatch {
        /// The query's wire name.
        query: &'static str,
        /// The query's scope.
        query_scope: MetricScope,
        /// The target's scope.
        target_scope: MetricScope,
    },
    /// Workload metrics need the workload's pods resolved through owners (IR-3); never by name.
    #[error("workload metrics wait for owner resolution (IR-3)")]
    WorkloadNotYet,
    /// A namespaced target without a namespace.
    #[error("the target has no namespace")]
    NoNamespace,
    /// The target's object is of another kind.
    #[error("the target is a {found}, not a {expected}")]
    WrongKind {
        /// Its kind.
        found: &'static str,
        /// The kind the target needs.
        expected: &'static str,
    },
    /// A label value holds a control character; it is not sent.
    #[error("a label value holds a control character")]
    UnsafeLabelValue,
    /// The query has no workload form (only CPU, memory, restarts and pod owners do).
    #[error("{query} has no workload form")]
    NotForWorkloads {
        /// The query's wire name.
        query: &'static str,
    },
    /// The query is read only for a workload (Wave 38 Traffic), not for one pod.
    #[error("{query} is asked for a workload, not for one pod")]
    WorkloadsOnly {
        /// The query's wire name.
        query: &'static str,
    },
    /// The workload has no owners to match: an empty regex is never sent.
    #[error("the workload has no owners to match")]
    NoOwners,
}

/// The series `query` reads.
#[must_use]
pub fn required_series(query: MetricQuery) -> RequiredSeries {
    let (metric, labels): (&'static str, &'static [&'static str]) = match query {
        MetricQuery::CpuUsage => ("container_cpu_usage_seconds_total", &[]),
        MetricQuery::MemoryWorkingSet => ("container_memory_working_set_bytes", &[]),
        MetricQuery::Restarts => ("kube_pod_container_status_restarts_total", &[]),
        MetricQuery::OomKills | MetricQuery::LastTerminatedReason => {
            ("kube_pod_container_status_last_terminated_reason", &[])
        }
        MetricQuery::NetRx => ("container_network_receive_bytes_total", &[]),
        MetricQuery::NetTx => ("container_network_transmit_bytes_total", &[]),
        MetricQuery::FsRead | MetricQuery::PodFsRead => ("container_fs_reads_bytes_total", &[]),
        MetricQuery::FsWrite | MetricQuery::PodFsWrite => ("container_fs_writes_bytes_total", &[]),
        MetricQuery::PodOwners => ("kube_pod_owner", &[]),
        MetricQuery::CpuUsed => ("node_cpu_seconds_total", &["node"]),
        MetricQuery::MemAvailable => ("node_memory_MemAvailable_bytes", &["node"]),
        MetricQuery::FsFree => ("node_filesystem_avail_bytes", &["node"]),
        MetricQuery::PodCount => ("kube_pod_info", &[]),
        MetricQuery::VolumeUsedBytes => ("kubelet_volume_stats_used_bytes", &[]),
        MetricQuery::VolumeCapacityBytes => ("kubelet_volume_stats_capacity_bytes", &[]),
        MetricQuery::TrafficRequests | MetricQuery::TrafficErrors => ("istio_requests_total", &[]),
        MetricQuery::LatencyP50 | MetricQuery::LatencyP95 => {
            ("istio_request_duration_milliseconds_bucket", &[])
        }
        MetricQuery::CpuThrottled => ("container_cpu_cfs_throttled_periods_total", &[]),
    };
    RequiredSeries {
        metric,
        labels,
        exporter: query.exporter(),
    }
}

/// The window a `rate()` covers for `range`: `max(5 m, step)`, so no step skips samples.
#[must_use]
pub fn rate_window_seconds(range: MetricRange) -> u64 {
    MIN_RATE_WINDOW_SECONDS.max(range.step_seconds())
}

/// The target's escaped label values.
enum Subject {
    Pod {
        namespace: String,
        pod: String,
    },
    Workload {
        namespace: String,
        owners: String,
        total: bool,
    },
    Node(String),
    Pvc {
        namespace: String,
        claim: String,
    },
}

fn escaped(value: &str) -> Result<String, QueryRefusal> {
    escape_label_value(value).ok_or(QueryRefusal::UnsafeLabelValue)
}

fn namespaced(
    object: &kubecortex_core::ObjectRef,
    expected: ResourceKind,
) -> Result<(String, String), QueryRefusal> {
    if object.kind != expected {
        return Err(QueryRefusal::WrongKind {
            found: object.kind.as_str(),
            expected: expected.as_str(),
        });
    }
    let namespace = object
        .namespace
        .as_deref()
        .ok_or(QueryRefusal::NoNamespace)?;
    Ok((escaped(namespace)?, escaped(&object.name)?))
}

fn subject(query: MetricQuery, target: &MetricTarget) -> Result<Subject, QueryRefusal> {
    if query.scope() != target.scope() {
        return Err(QueryRefusal::ScopeMismatch {
            query: query.wire(),
            query_scope: query.scope(),
            target_scope: target.scope(),
        });
    }
    match target {
        MetricTarget::Pod(object) => {
            let (namespace, pod) = namespaced(object, ResourceKind::Pod)?;
            Ok(Subject::Pod { namespace, pod })
        }
        MetricTarget::Workload(_) => Err(QueryRefusal::WorkloadNotYet),
        MetricTarget::WorkloadPods(owners) => workload_subject(owners, false),
        MetricTarget::WorkloadTotal(owners) => workload_subject(owners, true),
        MetricTarget::Node(name) => Ok(Subject::Node(escaped(name)?)),
        MetricTarget::Pvc(object) => {
            let (namespace, claim) = namespaced(object, ResourceKind::PersistentVolumeClaim)?;
            Ok(Subject::Pvc { namespace, claim })
        }
    }
}

/// The `kube_pod_owner` selector for a workload's owners: `namespace`, `owner_kind` and an
/// anchored regex of the owner names, each name `quote_meta`'d then escaped.
fn workload_subject(owners: &WorkloadOwners, total: bool) -> Result<Subject, QueryRefusal> {
    let object = &owners.workload;
    let namespace = object
        .namespace
        .as_deref()
        .ok_or(QueryRefusal::NoNamespace)?;
    if owners.owners.is_empty() {
        return Err(QueryRefusal::NoOwners);
    }
    let names = owners
        .owners
        .iter()
        .map(|name| escaped(&quote_meta(name)))
        .collect::<Result<Vec<_>, _>>()?;
    let namespace = escaped(namespace)?;
    let owners = format!(
        r#"namespace="{namespace}",owner_kind="{}",owner_name=~"^({})$""#,
        owners.owner_kind.as_str(),
        names.join("|")
    );
    Ok(Subject::Workload {
        namespace,
        owners,
        total,
    })
}

/// The `PromQL` for `query` about `target` over `range`.
///
/// # Errors
///
/// [`QueryRefusal`] when the target does not fit the query or a label value cannot be sent.
pub fn promql(
    query: MetricQuery,
    target: &MetricTarget,
    range: MetricRange,
) -> Result<String, QueryRefusal> {
    let metric = required_series(query).metric;
    let window = rate_window_seconds(range);
    let text = match subject(query, target)? {
        Subject::Pod { namespace, pod } => {
            let sel = format!(r#"namespace="{namespace}",pod="{pod}""#);
            pod_query(query, metric, &sel, window)?
        }
        Subject::Workload {
            namespace,
            owners,
            total,
        } => workload_query(query, metric, &namespace, &owners, total, window)?,
        Subject::Node(node) => {
            let sel = format!(r#"node="{node}""#);
            node_query(query, metric, &sel, window)?
        }
        Subject::Pvc { namespace, claim } => {
            format!(r#"max({metric}{{namespace="{namespace}",persistentvolumeclaim="{claim}"}})"#)
        }
    };
    Ok(text)
}

/// The same node-exporter chart for series that carry no `node` label, as kube-prometheus-stack
/// scrapes them: the exporter's pod is matched with `kube_pod_info`, where kube-state-metrics names
/// the node each pod runs on. Asked only when [`promql`]'s answer has no series, so a cluster with
/// the label pays for one query. Two exporters on one node report the same CPU, so the larger total
/// is taken, never their sum. `None` for every other query.
#[must_use]
pub fn promql_by_pod(
    query: MetricQuery,
    target: &MetricTarget,
    range: MetricRange,
) -> Option<String> {
    let MetricTarget::Node(node) = target else {
        return None;
    };
    let required = required_series(query);
    if required.exporter != Exporter::NodeExporter {
        return None;
    }
    let metric = required.metric;
    let on_node = format!(
        r#"and on (namespace, pod) kube_pod_info{{node="{}"}}"#,
        escaped(node).ok()?
    );
    let window = rate_window_seconds(range);
    match query {
        MetricQuery::CpuUsed => Some(format!(
            r#"max(sum by (namespace, pod) (rate({metric}{{pod!="",mode!="idle"}}[{window}s]) {on_node}))"#
        )),
        MetricQuery::MemAvailable => Some(format!(r#"max({metric}{{pod!=""}} {on_node})"#)),
        MetricQuery::FsFree => Some(format!(
            r#"max by (device, mountpoint) ({metric}{{pod!="",fstype!~"tmpfs|overlay|squashfs"}} {on_node})"#
        )),
        MetricQuery::CpuUsage
        | MetricQuery::MemoryWorkingSet
        | MetricQuery::Restarts
        | MetricQuery::OomKills
        | MetricQuery::LastTerminatedReason
        | MetricQuery::NetRx
        | MetricQuery::NetTx
        | MetricQuery::FsRead
        | MetricQuery::FsWrite
        | MetricQuery::PodFsRead
        | MetricQuery::PodFsWrite
        | MetricQuery::PodOwners
        | MetricQuery::PodCount
        | MetricQuery::VolumeUsedBytes
        | MetricQuery::VolumeCapacityBytes
        | MetricQuery::TrafficRequests
        | MetricQuery::TrafficErrors
        | MetricQuery::LatencyP50
        | MetricQuery::LatencyP95
        | MetricQuery::CpuThrottled => None,
    }
}

fn scope_mismatch(query: MetricQuery, target_scope: MetricScope) -> QueryRefusal {
    QueryRefusal::ScopeMismatch {
        query: query.wire(),
        query_scope: query.scope(),
        target_scope,
    }
}

fn pod_query(
    query: MetricQuery,
    metric: &str,
    sel: &str,
    window: u64,
) -> Result<String, QueryRefusal> {
    let c = CADVISOR_CONTAINERS;
    Ok(match query {
        MetricQuery::CpuUsage | MetricQuery::FsRead | MetricQuery::FsWrite => {
            format!("sum by (container) (rate({metric}{{{sel}{c}}}[{window}s]))")
        }
        MetricQuery::MemoryWorkingSet => format!("sum by (container) ({metric}{{{sel}{c}}})"),
        MetricQuery::Restarts => format!("sum by (container) ({metric}{{{sel}}})"),
        // The pod's own total: one series for the "Filesystem I/O" chart.
        MetricQuery::PodFsRead | MetricQuery::PodFsWrite => {
            format!("sum(rate({metric}{{{sel}{c}}}[{window}s]))")
        }
        MetricQuery::PodOwners => format!("max by (owner_kind, owner_name) ({metric}{{{sel}}})"),
        MetricQuery::OomKills => {
            format!(r#"sum by (container) ({metric}{{{sel},reason="OOMKilled"}})"#)
        }
        MetricQuery::LastTerminatedReason => {
            format!("max by (container, reason) ({metric}{{{sel}}})")
        }
        // Network counters belong to the pod sandbox, so no container filter; containers share
        // the interface, so `max` never adds copies together.
        MetricQuery::NetRx | MetricQuery::NetTx => {
            format!("max by (interface) (rate({metric}{{{sel}}}[{window}s]))")
        }
        MetricQuery::CpuUsed
        | MetricQuery::MemAvailable
        | MetricQuery::FsFree
        | MetricQuery::PodCount
        | MetricQuery::VolumeUsedBytes
        | MetricQuery::VolumeCapacityBytes => return Err(scope_mismatch(query, MetricScope::Pod)),
        MetricQuery::TrafficRequests
        | MetricQuery::TrafficErrors
        | MetricQuery::LatencyP50
        | MetricQuery::LatencyP95
        | MetricQuery::CpuThrottled => {
            return Err(QueryRefusal::WorkloadsOnly {
                query: query.wire(),
            });
        }
    })
}

fn node_query(
    query: MetricQuery,
    metric: &str,
    sel: &str,
    window: u64,
) -> Result<String, QueryRefusal> {
    Ok(match query {
        MetricQuery::CpuUsed => {
            format!(r#"sum(rate({metric}{{{sel},mode!="idle"}}[{window}s]))"#)
        }
        MetricQuery::MemAvailable => format!("max({metric}{{{sel}}})"),
        // Memory-backed and overlay mounts are not disks; `pending` until a recording.
        MetricQuery::FsFree => format!(
            r#"max by (device, mountpoint) ({metric}{{{sel},fstype!~"tmpfs|overlay|squashfs"}})"#
        ),
        MetricQuery::PodCount => format!("count({metric}{{{sel}}})"),
        MetricQuery::CpuUsage
        | MetricQuery::MemoryWorkingSet
        | MetricQuery::Restarts
        | MetricQuery::OomKills
        | MetricQuery::LastTerminatedReason
        | MetricQuery::NetRx
        | MetricQuery::NetTx
        | MetricQuery::FsRead
        | MetricQuery::FsWrite
        | MetricQuery::PodFsRead
        | MetricQuery::PodFsWrite
        | MetricQuery::PodOwners
        | MetricQuery::VolumeUsedBytes
        | MetricQuery::VolumeCapacityBytes
        | MetricQuery::TrafficRequests
        | MetricQuery::TrafficErrors
        | MetricQuery::LatencyP50
        | MetricQuery::LatencyP95
        | MetricQuery::CpuThrottled => return Err(scope_mismatch(query, MetricScope::Node)),
    })
}

/// A workload query: the pod-level series of the workload's namespace, multiplied by
/// `kube_pod_owner` (a 0/1 gauge, 1 for each pod's current owner) matched on `namespace` and
/// `pod`, then summed per pod or in total. Pods are attributed only by the owner kube-state-metrics
/// records, so replaced pods of a listed owner count and pods of owners no longer listed do not.
/// `group_left ()` lets each pod's many series meet its one owner series. Provenance `pending`.
fn workload_query(
    query: MetricQuery,
    metric: &str,
    namespace: &str,
    owners: &str,
    total: bool,
    window: u64,
) -> Result<String, QueryRefusal> {
    let c = CADVISOR_CONTAINERS;
    let sel = format!(r#"namespace="{namespace}""#);
    let owner = format!("max by (namespace, pod) (kube_pod_owner{{{owners}}})");
    let inner = match query {
        MetricQuery::CpuUsage => format!("rate({metric}{{{sel}{c}}}[{window}s])"),
        MetricQuery::MemoryWorkingSet => format!("{metric}{{{sel}{c}}}"),
        MetricQuery::Restarts => format!("{metric}{{{sel}}}"),
        MetricQuery::PodOwners => {
            let by = if total { "" } else { " by (pod)" };
            return Ok(format!("count{by} ({owner})"));
        }
        MetricQuery::TrafficRequests
        | MetricQuery::TrafficErrors
        | MetricQuery::LatencyP50
        | MetricQuery::LatencyP95
        | MetricQuery::CpuThrottled => {
            return traffic_query(query, &sel, &owner, total, window);
        }
        MetricQuery::OomKills
        | MetricQuery::LastTerminatedReason
        | MetricQuery::NetRx
        | MetricQuery::NetTx
        | MetricQuery::FsRead
        | MetricQuery::FsWrite
        | MetricQuery::PodFsRead
        | MetricQuery::PodFsWrite => {
            return Err(QueryRefusal::NotForWorkloads {
                query: query.wire(),
            });
        }
        MetricQuery::CpuUsed
        | MetricQuery::MemAvailable
        | MetricQuery::FsFree
        | MetricQuery::PodCount
        | MetricQuery::VolumeUsedBytes
        | MetricQuery::VolumeCapacityBytes => return Err(scope_mismatch(query, MetricScope::Pod)),
    };
    let by = if total { "" } else { " by (pod)" };
    Ok(format!(
        "sum{by} ({inner} * on (namespace, pod) group_left () {owner})"
    ))
}

/// The Traffic section's queries (Wave 38), over the workload's pods joined to `kube_pod_owner`
/// like the others. Provenance: the metric and label names `istio_requests_total`,
/// `istio_request_duration_milliseconds`, `reporter`, `response_code` and the cAdvisor throttling
/// counters are `observed` in their projects' documentation (URLs and date in
/// `tests_queries.rs`); the `_bucket` series and `le` label are `pending` until a recording. A ratio divides by `(... > 0)` so a pod with no requests has no share, not a NaN; the
/// 5xx numerator falls back to `0 * all` so no 5xx series reads as 0, not as missing.
fn traffic_query(
    query: MetricQuery,
    sel: &str,
    owner: &str,
    total: bool,
    window: u64,
) -> Result<String, QueryRefusal> {
    let c = CADVISOR_CONTAINERS;
    let by = if total { "" } else { " by (pod)" };
    let join = format!("* on (namespace, pod) group_left () {owner}");
    let mesh = format!(r#"{{reporter="destination",{sel}}}"#);
    let all = format!("sum{by} (rate(istio_requests_total{mesh}[{window}s]) {join})");
    let quantile = |q: &str| {
        let le = if total { "le" } else { "pod, le" };
        format!(
            "histogram_quantile({q}, sum by ({le}) (rate(istio_request_duration_milliseconds_bucket{mesh}[{window}s]) {join}))"
        )
    };
    Ok(match query {
        MetricQuery::TrafficRequests => all,
        MetricQuery::TrafficErrors => {
            let bad = format!(
                r#"sum{by} (rate(istio_requests_total{{reporter="destination",{sel},response_code=~"5.."}}[{window}s]) {join})"#
            );
            format!("({bad} or 0 * {all}) / ({all} > 0)")
        }
        MetricQuery::LatencyP50 => quantile("0.5"),
        MetricQuery::LatencyP95 => quantile("0.95"),
        MetricQuery::CpuThrottled => {
            let sum = |m: &str| format!("sum{by} (rate({m}{{{sel}{c}}}[{window}s]) {join})");
            format!(
                "{} / ({} > 0)",
                sum("container_cpu_cfs_throttled_periods_total"),
                sum("container_cpu_cfs_periods_total")
            )
        }
        MetricQuery::CpuUsage
        | MetricQuery::MemoryWorkingSet
        | MetricQuery::Restarts
        | MetricQuery::OomKills
        | MetricQuery::LastTerminatedReason
        | MetricQuery::NetRx
        | MetricQuery::NetTx
        | MetricQuery::FsRead
        | MetricQuery::FsWrite
        | MetricQuery::PodFsRead
        | MetricQuery::PodFsWrite
        | MetricQuery::PodOwners
        | MetricQuery::CpuUsed
        | MetricQuery::MemAvailable
        | MetricQuery::FsFree
        | MetricQuery::PodCount
        | MetricQuery::VolumeUsedBytes
        | MetricQuery::VolumeCapacityBytes => {
            return Err(QueryRefusal::NotForWorkloads {
                query: query.wire(),
            });
        }
    })
}

/// The series `queries` need, grouped by the labels they must carry, names sorted.
fn grouped(queries: &[MetricQuery]) -> BTreeMap<&'static [&'static str], BTreeSet<&'static str>> {
    let mut groups: BTreeMap<&'static [&'static str], BTreeSet<&'static str>> = BTreeMap::new();
    for query in queries {
        let required = required_series(*query);
        groups
            .entry(required.labels)
            .or_default()
            .insert(required.metric);
    }
    groups
}

/// The capability probe: one instant query counting the series of every metric `queries` need,
/// by name, `count by (__name__) ({__name__=~"^(a|b)$"})`, one such term per set of required
/// labels (each label `!=""`), joined by `or on (__name__)` (a plain `or` leaves the metric name out
/// of the comparison and would drop every term after the first). A metric whose labels are missing
/// also counts when its pod is on a node `kube_pod_info` names ([`promql_by_pod`]). Metric names need no escaping
/// (`[a-zA-Z_:][a-zA-Z0-9_:]*`); `quote_meta` is applied all the same. `None` when `queries` is
/// empty: there is nothing to probe, and an empty query is never sent.
#[must_use]
pub fn probe_promql(queries: &[MetricQuery]) -> Option<String> {
    if queries.is_empty() {
        return None;
    }
    let text = grouped(queries)
        .into_iter()
        .flat_map(|(labels, names)| {
            let names: Vec<String> = names.into_iter().map(quote_meta).collect();
            let names = names.join("|");
            let extra = labels
                .iter()
                .map(|l| format!(r#",{l}!="""#))
                .collect::<Vec<_>>()
                .concat();
            let mut terms = vec![format!(
                r#"count by (__name__) ({{__name__=~"^({names})$"{extra}}})"#
            )];
            if !labels.is_empty() {
                terms.push(format!(
                    r#"count by (__name__) ({{__name__=~"^({names})$",pod!=""}} and on (namespace, pod) kube_pod_info{{node!=""}})"#
                ));
            }
            terms
        })
        .collect::<Vec<_>>()
        .join(" or on (__name__) ");
    Some(text)
}

/// The second probe, for the series that must carry labels: the same count by name without the
/// label matchers, so a metric scraped without its `node` label (n09) is told apart from one not
/// scraped at all (n08). `PromQL`'s `or` drops right-hand elements whose label set the left side
/// already has, so this cannot ride in [`probe_promql`]'s query. `None` when no query needs labels.
#[must_use]
pub fn probe_unlabelled_promql(queries: &[MetricQuery]) -> Option<String> {
    let names: BTreeSet<&'static str> = grouped(queries)
        .into_iter()
        .filter(|(labels, _)| !labels.is_empty())
        .flat_map(|(_, names)| names)
        .collect();
    if names.is_empty() {
        return None;
    }
    let names: Vec<String> = names.into_iter().map(quote_meta).collect();
    Some(format!(
        r#"count by (__name__) ({{__name__=~"^({})$"}})"#,
        names.join("|")
    ))
}

/// What the probe found missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeVerdict {
    /// The required series with no series, sorted by exporter then metric.
    pub missing: Vec<RequiredSeries>,
    /// Of `missing`, the ones the second probe found without their required labels, with how
    /// many series it counted.
    pub unlabelled: Vec<(RequiredSeries, u64)>,
    /// Whether the second probe ran, so a missing labelled series is known to have no series at
    /// all rather than none with its labels.
    pub counted: bool,
}

impl ProbeVerdict {
    /// Why `query` cannot be answered, if its series is missing: for example
    /// `kube-state-metrics not scraped: kube_pod_info has no series`.
    #[must_use]
    pub fn refusal(&self, query: MetricQuery) -> Option<String> {
        let required = required_series(query);
        if let Some((_, count)) = self.unlabelled.iter().find(|(r, _)| *r == required) {
            let labels = required.labels.join(", ");
            return Some(format!(
                "No {labels} label on {} series: {} has {count} series and none carries a \
                 {labels} label. KubeCortex AI does not work out the {labels} from instance.",
                required.exporter.label(),
                required.metric
            ));
        }
        // Only a labelled series was counted twice; an unlabelled one keeps its words.
        if self.counted && !required.labels.is_empty() && self.missing.contains(&required) {
            return Some(format!(
                "{} not scraped: {} has no series.",
                required.exporter.label(),
                required.metric
            ));
        }
        self.missing.contains(&required).then(|| {
            let with = required
                .labels
                .iter()
                .map(|l| format!(" with a `{l}` label"))
                .collect::<Vec<_>>()
                .concat();
            format!(
                "{} not scraped: {} has no series{with}",
                required.exporter.label(),
                required.metric
            )
        })
    }

    /// The source state when something is missing: the exporters, sorted, each once.
    #[must_use]
    pub fn status(&self) -> Option<MetricsSourceStatus> {
        let which: BTreeSet<Exporter> = self.missing.iter().map(|r| r.exporter).collect();
        (!which.is_empty()).then(|| MetricsSourceStatus::ExportersMissing {
            which: which.into_iter().collect(),
        })
    }
}

/// The probe's verdict: which series `queries` need that are not among `present` (the names
/// the probe counted).
#[must_use]
pub fn probe_verdict(queries: &[MetricQuery], present: &BTreeSet<String>) -> ProbeVerdict {
    let mut missing: Vec<RequiredSeries> = queries
        .iter()
        .map(|q| required_series(*q))
        .filter(|r| !present.contains(r.metric))
        .collect();
    missing.sort_by_key(|r| (r.exporter, r.metric));
    missing.dedup();
    ProbeVerdict {
        missing,
        unlabelled: Vec::new(),
        counted: false,
    }
}

/// The second probe's query, when `first` (the verdict of the first) leaves a series that needs
/// labels missing; `None` otherwise. Both backends decide through this, so the fixture walks the
/// same two steps as a cluster.
#[must_use]
pub fn second_probe(queries: &[MetricQuery], first: &ProbeVerdict) -> Option<String> {
    if first.missing.iter().any(|r| !r.labels.is_empty()) {
        probe_unlabelled_promql(queries)
    } else {
        None
    }
}

/// The verdict with the second probe's counts (`unlabelled`: series per metric name with no
/// label filter): a missing labelled series with series there is scraped without its labels.
#[must_use]
pub fn probe_verdict_counted(
    queries: &[MetricQuery],
    present: &BTreeSet<String>,
    unlabelled: &BTreeMap<String, u64>,
) -> ProbeVerdict {
    let mut verdict = probe_verdict(queries, present);
    verdict.unlabelled = verdict
        .missing
        .iter()
        .filter(|r| !r.labels.is_empty())
        .filter_map(|r| {
            unlabelled
                .get(r.metric)
                .copied()
                .filter(|n| *n > 0)
                .map(|n| (*r, n))
        })
        .collect();
    verdict.counted = true;
    verdict
}
