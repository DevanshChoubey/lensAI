//! The red counts of the sidebar (Wave 19, U9): what is bad in the lists the screens already
//! hold, worked out with the Overview's own classification (rule C5: the UI never counts).
//!
//! A count is given only for a list that is complete and live, the same precondition the
//! sidebar's total has. A list that is still arriving, failed, forbidden, partial or stale gives
//! `None`: no red count, never a guess (rules A1, A2).

use super::overview_counts::pod_not_ready;
use kubecortex_core::{
    EventRow, EventType, Freshness, NodeReady, NodeRow, PodPhase, PodRow, QueryResult, ResultScope,
};

/// The rows of a list that is complete and live, or `None`.
fn trusted<T>(result: Option<&QueryResult<Vec<T>>>) -> Option<&[T]> {
    match result? {
        QueryResult::Value(snapshot)
            if snapshot.scope == ResultScope::Complete && snapshot.freshness == Freshness::Live =>
        {
            Some(snapshot.value.as_slice())
        }
        QueryResult::Value(_) | QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}

/// Pods that are not running with every container ready, split into the ones still waiting to
/// start and the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PodsNotReady {
    /// Not ready and not just waiting: crash looping, failed, an image that cannot be pulled,
    /// unknown, or running with a container not ready.
    pub failing: usize,
    /// Not ready and only waiting to start (see [`pods_not_ready`]).
    pub pending: usize,
}

impl PodsNotReady {
    /// Both kinds together: the sidebar's red number.
    pub const fn total(self) -> usize {
        self.failing.saturating_add(self.pending)
    }
}

/// Whether a not-ready pod is only waiting to start: in the `Pending` phase and showing one of
/// the plain waiting words (`Pending`, `ContainerCreating`, `PodInitializing`, `Init:2/3`). A
/// pod stuck on `ImagePullBackOff` is also in the `Pending` phase, but it is failing.
fn is_waiting(pod: &PodRow) -> bool {
    if !matches!(pod.phase, PodPhase::Pending) {
        return false;
    }
    let status = pod.status.as_str();
    let init_progress = status.strip_prefix("Init:").is_some_and(|rest| {
        rest.split_once('/').is_some_and(|(done, all)| {
            !done.is_empty()
                && !all.is_empty()
                && done.chars().all(|c| c.is_ascii_digit())
                && all.chars().all(|c| c.is_ascii_digit())
        })
    });
    init_progress || matches!(status, "Pending" | "ContainerCreating" | "PodInitializing")
}

/// The pods that are not ready, by the Overview's rule (a `Succeeded` pod is finished, not bad).
/// `None` unless the list is complete and live.
pub fn pods_not_ready(result: Option<&QueryResult<Vec<PodRow>>>) -> Option<PodsNotReady> {
    let rows = trusted(result)?;
    let mut counts = PodsNotReady {
        failing: 0,
        pending: 0,
    };
    for pod in rows.iter().filter(|p| pod_not_ready(p)) {
        if is_waiting(pod) {
            counts.pending = counts.pending.saturating_add(1);
        } else {
            counts.failing = counts.failing.saturating_add(1);
        }
    }
    Some(counts)
}

/// Nodes whose `Ready` condition is not `True` (the Overview's "nodes ready" rule, so an unknown
/// condition counts as not ready). `None` unless the list is complete and live.
pub fn nodes_not_ready(result: Option<&QueryResult<Vec<NodeRow>>>) -> Option<usize> {
    let rows = trusted(result)?;
    Some(rows.iter().filter(|n| n.ready != NodeReady::Ready).count())
}

/// Events of type `Warning` (the Overview's "latest warnings" rule). `None` unless the list is
/// complete and live.
pub fn event_warnings(result: Option<&QueryResult<Vec<EventRow>>>) -> Option<usize> {
    let rows = trusted(result)?;
    Some(
        rows.iter()
            .filter(|e| e.event_type == EventType::Warning)
            .count(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{ContextId, QueryError, QueryErrorKind, ReadyCount, Snapshot, Target};
    use std::time::UNIX_EPOCH;

    fn pod(phase: PodPhase, status: &str, ready: (u32, u32)) -> PodRow {
        PodRow {
            namespace: "payments".to_owned(),
            name: format!("pod-{status}-{}-{}", ready.0, ready.1),
            phase,
            status: status.to_owned(),
            ready: ReadyCount {
                ready: ready.0,
                total: ready.1,
            },
            restarts: 0,
            node: None,
            created: None,
        }
    }

    fn node(ready: NodeReady) -> NodeRow {
        NodeRow {
            name: "node-a".to_owned(),
            ready,
            roles: Vec::new(),
            unschedulable: false,
            kubelet_version: None,
            internal_ip: None,
            zone: None,
            allocatable_pods: None,
            allocatable_cpu_millis: None,
            allocatable_memory_bytes: None,
            taints: Vec::new(),
            pressures: Vec::new(),
            conditions: Vec::new(),
            created: None,
        }
    }

    fn event(event_type: EventType) -> EventRow {
        EventRow {
            namespace: "payments".to_owned(),
            involved: ("Pod".to_owned(), "p".to_owned()),
            event_type,
            reason: "BackOff".to_owned(),
            message: "m".to_owned(),
            count: 1,
            first_seen: None,
            last_seen: None,
        }
    }

    fn live<T>(rows: Vec<T>) -> QueryResult<Vec<T>> {
        QueryResult::Value(Snapshot {
            value: rows,
            freshness: Freshness::Live,
            scope: ResultScope::Complete,
        })
    }

    // derived: the Overview's rule (overview_counts: a pod is fine when it is Running with every
    // container ready, or Succeeded) applied by hand to six pods: two Running with a container
    // not ready (crash looping) and one Failed are failing, one Pending is pending, the
    // Succeeded "Completed" pod and the Running 1/1 pod are fine. So 3 failing, 1 pending.
    #[test]
    fn pods_split_into_failing_and_pending_and_a_finished_pod_is_fine() {
        let rows = vec![
            pod(PodPhase::Running, "CrashLoopBackOff", (0, 1)),
            pod(PodPhase::Running, "CrashLoopBackOff", (0, 2)),
            pod(PodPhase::Failed, "Error", (0, 1)),
            pod(PodPhase::Pending, "Pending", (0, 1)),
            pod(PodPhase::Succeeded, "Completed", (0, 1)),
            pod(PodPhase::Running, "Running", (1, 1)),
        ];
        let got = pods_not_ready(Some(&live(rows)));
        assert_eq!(
            got,
            Some(PodsNotReady {
                failing: 3,
                pending: 1
            })
        );
        assert_eq!(got.map(PodsNotReady::total), Some(4));
    }

    #[test]
    fn a_live_list_with_no_bad_pod_counts_zero_and_no_answer_counts_nothing() {
        let ok = live(vec![pod(PodPhase::Running, "Running", (1, 1))]);
        assert_eq!(pods_not_ready(Some(&ok)).map(PodsNotReady::total), Some(0));
        assert_eq!(pods_not_ready(None), None, "still connecting: no count");
        assert_eq!(nodes_not_ready(None), None);
        assert_eq!(event_warnings(None), None);
    }

    #[test]
    fn a_partial_stale_failed_or_unsupported_list_gives_no_count() {
        let bad_pod = || vec![pod(PodPhase::Running, "CrashLoopBackOff", (0, 1))];
        let partial = QueryResult::Value(Snapshot {
            value: bad_pod(),
            freshness: Freshness::Live,
            scope: ResultScope::Partial {
                missing: vec!["namespace kube-system: forbidden".to_owned()],
            },
        });
        let stale = QueryResult::Value(Snapshot {
            value: bad_pod(),
            freshness: Freshness::Snapshot { at: UNIX_EPOCH },
            scope: ResultScope::Complete,
        });
        let failed: QueryResult<Vec<PodRow>> = QueryResult::Error(QueryError {
            kind: QueryErrorKind::ConnectionFailed,
            target: Target {
                context: ContextId("staging-eu".to_owned()),
                namespace: None,
                kind: "Pod".to_owned(),
                name: None,
            },
            message: "connection refused".to_owned(),
        });
        let unsupported: QueryResult<Vec<PodRow>> = QueryResult::Unsupported {
            reason: "not served".to_owned(),
        };
        for result in [partial, stale, failed, unsupported] {
            assert_eq!(pods_not_ready(Some(&result)), None, "{result:?}");
        }
    }

    #[test]
    fn a_pending_pod_stuck_on_an_image_pull_is_failing_and_waiting_words_are_pending() {
        // derived: kubectl prints ImagePullBackOff for a pod whose phase is Pending; the mock
        // counts it as failing ("3 failing, 1 pending"). Init:0/2 and ContainerCreating are plain
        // waiting words; Init:Error is not one.
        let rows = vec![
            pod(PodPhase::Pending, "ImagePullBackOff", (0, 1)),
            pod(PodPhase::Pending, "ContainerCreating", (0, 1)),
            pod(PodPhase::Pending, "Init:0/2", (0, 1)),
            pod(PodPhase::Pending, "Init:Error", (0, 1)),
            pod(PodPhase::Pending, "PodInitializing", (0, 1)),
        ];
        assert_eq!(
            pods_not_ready(Some(&live(rows))),
            Some(PodsNotReady {
                failing: 2,
                pending: 3
            })
        );
    }

    // derived: the Overview's `nodes_ready`: every node whose Ready condition is not True is
    // unmet, so False and Unknown both count.
    #[test]
    fn nodes_not_ready_counts_false_and_unknown() {
        let rows = vec![
            node(NodeReady::Ready),
            node(NodeReady::NotReady),
            node(NodeReady::Unknown),
        ];
        assert_eq!(nodes_not_ready(Some(&live(rows))), Some(2));
    }

    // derived: the Overview's `latest_warnings` keeps events of type Warning only.
    #[test]
    fn event_warnings_count_the_warning_type_only() {
        let rows = vec![
            event(EventType::Normal),
            event(EventType::Warning),
            event(EventType::Warning),
            event(EventType::Other("Odd".to_owned())),
        ];
        assert_eq!(event_warnings(Some(&live(rows))), Some(2));
    }
}
