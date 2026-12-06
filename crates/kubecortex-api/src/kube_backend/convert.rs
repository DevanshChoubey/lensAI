//! Exact conversion of KubeCortex summaries into `kubecortex-core` rows (rules A1, A7, A8).

// Kubernetes times arrive as k8s-openapi's own jiff `Timestamp`, which may be another jiff
// version than the one the rest of KubeCortex uses.
use kubecortex_core::{NamespacePhase, NamespaceRow, PodPhase, PodRow, ReadyCount};
use kubecortex_kube::k8s_openapi::jiff::Timestamp;
use kubecortex_kube::watch::NamespaceSummary;
use kubecortex_kube::workloads::PodSummary;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A row that could not be built exactly from a KubeCortex summary.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind} {name}: {problem}")]
pub(super) struct RowError {
    pub(super) kind: &'static str,
    pub(super) name: String,
    pub(super) problem: String,
}

/// Parses KubeCortex's `ready` text, always `"{ready}/{total}"` (kubecortex `summarise_pod`,
/// `format!("{ready_count}/{total}")` at rev e46211d0). `None` for any other shape, and for more
/// ready containers than containers.
pub(super) fn parse_ready(text: &str) -> Option<ReadyCount> {
    let (ready, total) = text.split_once('/')?;
    let ready: u32 = ready.parse().ok()?;
    let total: u32 = total.parse().ok()?;
    (ready <= total).then_some(ReadyCount { ready, total })
}

/// Parses an RFC 3339 timestamp (what `k8s-openapi` serialises `metadata.creationTimestamp` as)
/// into a [`SystemTime`] with integer arithmetic only.
pub(super) fn parse_time(text: &str) -> Option<SystemTime> {
    system_time(text.parse().ok()?)
}

/// A [`Timestamp`] as a [`SystemTime`], with integer arithmetic only.
pub(super) fn system_time(ts: Timestamp) -> Option<SystemTime> {
    // A time before 1970 is refused: no object was created then, so it is a wrong value.
    let secs = u64::try_from(ts.as_second()).ok()?;
    let nanos = u32::try_from(ts.subsec_nanosecond()).ok()?;
    UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

/// KubeCortex counts `total` from `status.containerStatuses`, which is empty until the kubelet
/// reports, so a new pod reads `0/0` where `kubectl get pods` reads `0/N` (kubectl divides by
/// `len(spec.containers)`). The summary's `containers` lists the spec's app containers, so the
/// total comes from there when it is present. `None` when `ready` then exceeds the total.
pub(super) fn with_spec_total(
    parsed: ReadyCount,
    containers: &[kubecortex_kube::workloads::PodContainer],
) -> Option<ReadyCount> {
    if containers.is_empty() {
        return Some(parsed);
    }
    let apps = containers.iter().filter(|c| c.kind == "app").count();
    let total = u32::try_from(apps).ok()?;
    (parsed.ready <= total).then_some(ReadyCount {
        ready: parsed.ready,
        total,
    })
}

pub(super) fn pod_phase(text: &str) -> PodPhase {
    match text {
        "Pending" => PodPhase::Pending,
        "Running" => PodPhase::Running,
        "Succeeded" => PodPhase::Succeeded,
        "Failed" => PodPhase::Failed,
        "Unknown" => PodPhase::Unknown,
        other => PodPhase::Other(other.to_owned()),
    }
}

pub(super) fn namespace_phase(text: &str) -> NamespacePhase {
    match text {
        "Active" => NamespacePhase::Active,
        "Terminating" => NamespacePhase::Terminating,
        other => NamespacePhase::Other(other.to_owned()),
    }
}

pub(super) fn pod_row(pod: &PodSummary) -> Result<PodRow, RowError> {
    let bad = |problem: String| RowError {
        kind: "Pod",
        name: format!("{}/{}", pod.namespace, pod.name),
        problem,
    };
    let ready = parse_ready(&pod.ready)
        .ok_or_else(|| bad(format!("ready count {:?} is not ready/total", pod.ready)))?;
    let ready = with_spec_total(ready, &pod.containers).ok_or_else(|| {
        bad(format!(
            "ready count {:?} exceeds its containers",
            pod.ready
        ))
    })?;
    let restarts = u32::try_from(pod.restarts)
        .map_err(|_| bad(format!("restart count {} is negative", pod.restarts)))?;
    let created = match pod.created.as_deref() {
        None | Some("") => None,
        Some(text) => Some(
            parse_time(text)
                .ok_or_else(|| bad(format!("creation time {text:?} is not RFC 3339")))?,
        ),
    };
    Ok(PodRow {
        namespace: pod.namespace.clone(),
        name: pod.name.clone(),
        phase: pod_phase(&pod.phase),
        status: pod.status.clone(),
        ready,
        restarts,
        node: Some(pod.node.clone()).filter(|n| !n.is_empty()),
        created,
    })
}

/// Converts one KubeCortex update to rows sorted by (namespace, name) (rule A7). KubeCortex sorts by
/// name then namespace, which is not the order the list shows.
pub(super) fn pod_rows(pods: &[PodSummary]) -> Result<Vec<PodRow>, RowError> {
    let mut rows = pods.iter().map(pod_row).collect::<Result<Vec<_>, _>>()?;
    rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(rows)
}

pub(super) fn namespace_row(ns: &NamespaceSummary) -> Result<NamespaceRow, RowError> {
    let created = if ns.created_at.is_empty() {
        None
    } else {
        Some(parse_time(&ns.created_at).ok_or_else(|| RowError {
            kind: "Namespace",
            name: ns.name.clone(),
            problem: format!("creation time {:?} is not RFC 3339", ns.created_at),
        })?)
    };
    Ok(NamespaceRow {
        name: ns.name.clone(),
        phase: namespace_phase(&ns.status),
        created,
    })
}

/// Converts one KubeCortex update to rows sorted by name (rule A7).
pub(super) fn namespace_rows(
    namespaces: &[NamespaceSummary],
) -> Result<Vec<NamespaceRow>, RowError> {
    let mut rows = namespaces
        .iter()
        .map(namespace_row)
        .collect::<Result<Vec<_>, _>>()?;
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pod(ns: &str, name: &str) -> PodSummary {
        PodSummary {
            name: name.to_owned(),
            namespace: ns.to_owned(),
            phase: "Running".to_owned(),
            ready: "1/2".to_owned(),
            restarts: 3,
            node: "node-a".to_owned(),
            created: Some("2026-01-02T03:04:05Z".to_owned()),
            age: String::new(),
            created_at: String::new(),
            image: String::new(),
            waiting_reason: String::new(),
            status: "Running".to_owned(),
            pod_ip: String::new(),
            cpu_req_millicores: 0,
            cpu_lim_millicores: 0,
            mem_req_mib: 0,
            mem_lim_mib: 0,
            cpu_lim_all: false,
            mem_lim_all: false,
            containers: Vec::new(),
        }
    }

    #[test]
    fn ready_text_parses_both_numbers() {
        // provenance: derived from upstream summarise_pod (workloads.rs, rev e46211d0), which
        // writes `format!("{ready_count}/{total}")` with ready <= total.
        assert_eq!(parse_ready("1/2"), Some(ReadyCount { ready: 1, total: 2 }));
        assert_eq!(parse_ready("0/0"), Some(ReadyCount { ready: 0, total: 0 }));
    }

    #[test]
    fn unreadable_ready_text_is_refused() {
        // provenance: derived from rule A1: a count that cannot be read exactly is not guessed.
        for text in ["", "1", "1/", "/2", "a/b", "-1/2", "1/2/3", "3/2", " 1/2"] {
            assert_eq!(parse_ready(text), None, "{text:?}");
        }
    }

    #[test]
    fn rfc3339_times_parse_to_the_exact_second() {
        // provenance: derived by hand. 2026-01-02T03:04:05Z is 20_455 days after 1970-01-01
        // (56 years x 365 + 14 leap days (1972..=2024) = 20_454 days to 2026-01-01, plus 1 day)
        // = 20_455 x 86_400 = 1_767_312_000 s, plus 3h 4m 5s = 11_045 s: 1_767_323_045.
        let t = parse_time("2026-01-02T03:04:05Z");
        assert_eq!(t, Some(UNIX_EPOCH + Duration::from_secs(1_767_323_045)));
    }

    #[test]
    fn an_offset_is_applied_not_dropped() {
        // provenance: derived from RFC 3339 section 5.6: +05:30 means local time is ahead of UTC.
        assert_eq!(parse_time("1970-01-01T05:30:00+05:30"), Some(UNIX_EPOCH));
    }

    #[test]
    fn a_bad_time_is_refused() {
        // provenance: derived from rule A1.
        assert_eq!(parse_time("yesterday"), None);
        assert_eq!(parse_time(""), None);
    }

    #[test]
    fn phases_keep_unknown_values() {
        // provenance: derived from Kubernetes PodPhase constants (core/v1 types.go): Pending,
        // Running, Succeeded, Failed, Unknown; NamespacePhase: Active, Terminating.
        assert_eq!(pod_phase("Succeeded"), PodPhase::Succeeded);
        assert_eq!(pod_phase("Odd"), PodPhase::Other("Odd".to_owned()));
        assert_eq!(namespace_phase("Terminating"), NamespacePhase::Terminating);
        assert_eq!(
            namespace_phase("Odd"),
            NamespacePhase::Other("Odd".to_owned())
        );
    }

    #[test]
    fn a_pod_summary_becomes_a_row() {
        // provenance: derived from the field meanings in kubecortex PodSummary (workloads.rs); the
        // fixture is fictional.
        let row = pod_row(&pod("shop", "api-1")).expect("row");
        assert_eq!(row.namespace, "shop");
        assert_eq!(row.ready, ReadyCount { ready: 1, total: 2 });
        assert_eq!(row.restarts, 3);
        assert_eq!(row.node.as_deref(), Some("node-a"));
        assert_eq!(
            row.created,
            Some(UNIX_EPOCH + Duration::from_secs(1_767_323_045))
        );
    }

    fn container(name: &str, kind: &str) -> kubecortex_kube::workloads::PodContainer {
        kubecortex_kube::workloads::PodContainer {
            name: name.to_owned(),
            kind: kind.to_owned(),
            state: "unknown".to_owned(),
            reason: String::new(),
            exit_code: None,
            ready: false,
            restarts: 0,
            image: "registry.example.com/app:1".to_owned(),
        }
    }

    #[test]
    fn a_new_pod_counts_its_spec_containers_not_its_statuses() {
        // provenance: derived from kubectl's printer (pkg/printers/internalversion/printers.go
        // printPod: READY is `readyContainers/len(pod.Spec.Containers)`) and kubecortex
        // summarise_pod, which counts statuses and so reports "0/0" before the kubelet reports.
        // Two app containers and one init container: the total is 2.
        let mut p = pod("shop", "api-1");
        p.ready = "0/0".to_owned();
        p.containers = vec![
            container("a", "app"),
            container("b", "app"),
            container("i", "init"),
        ];
        assert_eq!(
            pod_row(&p).expect("row").ready,
            ReadyCount { ready: 0, total: 2 }
        );
        // More ready than containers is contradictory, so the update is refused.
        p.ready = "3/3".to_owned();
        assert!(pod_row(&p).is_err());
    }

    #[test]
    fn an_unscheduled_pod_has_no_node_and_no_time_is_none() {
        // provenance: derived from summarise_pod: node is "" when spec.nodeName is unset, and
        // `created` is None without a creationTimestamp.
        let mut p = pod("shop", "api-1");
        p.node = String::new();
        p.created = None;
        let row = pod_row(&p).expect("row");
        assert_eq!(row.node, None);
        assert_eq!(row.created, None);
    }

    #[test]
    fn a_pod_that_cannot_be_read_exactly_fails_the_update() {
        // provenance: derived from rule A1 and the module doc.
        let mut p = pod("shop", "api-1");
        p.restarts = -1;
        let err = pod_rows(&[pod("shop", "ok"), p]).expect_err("negative restarts");
        assert!(err.to_string().contains("shop/api-1"), "{err}");
        let mut p = pod("shop", "api-2");
        p.ready = "x".to_owned();
        assert!(pod_rows(&[p]).is_err());
        let mut p = pod("shop", "api-3");
        p.created = Some("soon".to_owned());
        assert!(pod_rows(&[p]).is_err());
    }

    #[test]
    fn pod_rows_sort_by_namespace_then_name() {
        // provenance: derived from rule A7. KubeCortex orders by name then namespace
        // (watch.rs object_key), so `a/zed` must come before `b/alpha`.
        let rows = pod_rows(&[pod("b", "alpha"), pod("a", "zed"), pod("a", "beta")]).expect("rows");
        let order: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| (r.namespace.as_str(), r.name.as_str()))
            .collect();
        assert_eq!(order, [("a", "beta"), ("a", "zed"), ("b", "alpha")]);
    }

    #[test]
    fn namespaces_convert_and_sort() {
        // provenance: derived from upstream summarise_namespace (watch.rs): status defaults to
        // "Active"; created_at is "" without a timestamp.
        let ns = |name: &str, status: &str, at: &str| NamespaceSummary {
            name: name.to_owned(),
            status: status.to_owned(),
            age: String::new(),
            created_at: at.to_owned(),
        };
        let rows = namespace_rows(&[
            ns("zeta", "Active", ""),
            ns("alpha", "Terminating", "1970-01-01T00:01:00Z"),
        ])
        .expect("rows");
        assert_eq!(rows[0].name, "alpha");
        assert_eq!(rows[0].phase, NamespacePhase::Terminating);
        assert_eq!(rows[0].created, Some(UNIX_EPOCH + Duration::from_secs(60)));
        assert_eq!(rows[1].created, None);
        assert!(namespace_rows(&[ns("x", "Active", "bad")]).is_err());
    }
}
