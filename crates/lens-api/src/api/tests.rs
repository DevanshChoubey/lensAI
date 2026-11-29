//! Tests for tickets, watches, freshness stamping and cancellation, against a scripted backend.

use super::*;
use crate::backend::BoxFuture;
use crate::logs::{LogRequest, LogSink};
use lens_core::{
    Action, ActionOutcome, DeploymentRow, DryRun, EventRow, Freshness, NodeRow, ObjectRef,
    PodDetail, PodPhase, QueryError, QueryErrorKind, ReadyCount, ResultScope, Target,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A clock that reads whatever the test set.
struct TestClock(Mutex<SystemTime>);

impl Clock for TestClock {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap()
    }
}

/// One scripted step of a watch.
#[derive(Clone)]
enum Step {
    Rows(Vec<PodRow>),
    Dropped,
    Failed(QueryError),
    /// Wait until the test releases the gate.
    Gate(Arc<tokio::sync::Notify>),
    /// Never finish.
    Hang,
}

struct Scripted {
    steps: Vec<Step>,
    /// Set when a running watch future is dropped (cancelled).
    cancelled: Arc<AtomicBool>,
}

struct DropFlag(Arc<AtomicBool>);
impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl ClusterBackend for Scripted {
    crate::unscripted_wave4!();
    crate::unscripted_wave5!();
    crate::unscripted_wave6!();
    crate::unscripted_topology!();

    fn list_contexts(&self) -> Result<Vec<ContextInfo>, BackendError> {
        Ok(vec![ContextInfo {
            id: ContextId("kind-dev".into()),
            cluster: "kind-dev".into(),
            server: "https://127.0.0.1:6443".into(),
            user: "kind-dev".into(),
            namespace: None,
            source: PathBuf::from("kubeconfig"),
            is_current: true,
        }])
    }

    fn watch_namespaces(&self, _: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        Box::pin(async move { sink.unsupported("not scripted") })
    }

    fn watch_pods(&self, _: ContextId, _: NamespaceScope, sink: WatchSink<PodRow>) -> BoxFuture {
        let steps = self.steps.clone();
        let flag = DropFlag(Arc::clone(&self.cancelled));
        Box::pin(async move {
            let _flag = flag;
            for step in steps {
                match step {
                    Step::Rows(rows) => sink.rows(rows, ResultScope::Complete),
                    Step::Dropped => sink.dropped(),
                    Step::Failed(e) => sink.failed(e),
                    Step::Gate(n) => n.notified().await,
                    Step::Hang => std::future::pending::<()>().await,
                }
            }
        })
    }

    // This backend only scripts pod watches; every other request is honestly unsupported.
    fn prepare(
        &self,
        _: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        let error = QueryError {
            kind: QueryErrorKind::Other,
            target: crate::actions::target_of(target),
            message: "not scripted".into(),
        };
        Box::pin(async move { Err(error) })
    }

    fn execute(&self, _: &Action, target: &ObjectRef, _: &str) -> BoxFuture<ActionOutcome> {
        let error = QueryError {
            kind: QueryErrorKind::Other,
            target: crate::actions::target_of(target),
            message: "not scripted".into(),
        };
        Box::pin(async move { ActionOutcome::Failed(error) })
    }

    fn get_pod(&self, _: &ContextId, _: &str, _: &str) -> BoxFuture<QueryResult<PodDetail>> {
        Box::pin(async {
            QueryResult::Unsupported {
                reason: "not scripted".into(),
            }
        })
    }

    fn get_yaml(&self, _: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        Box::pin(async {
            QueryResult::Unsupported {
                reason: "not scripted".into(),
            }
        })
    }

    fn watch_events(
        &self,
        _: ContextId,
        _: NamespaceScope,
        _: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        Box::pin(async move { sink.unsupported("not scripted") })
    }

    fn watch_deployments(
        &self,
        _: ContextId,
        _: NamespaceScope,
        sink: WatchSink<DeploymentRow>,
    ) -> BoxFuture {
        Box::pin(async move { sink.unsupported("not scripted") })
    }

    fn watch_nodes(&self, _: ContextId, sink: WatchSink<NodeRow>) -> BoxFuture {
        Box::pin(async move { sink.unsupported("not scripted") })
    }

    fn stream_logs(&self, _: LogRequest, sink: LogSink) -> BoxFuture {
        Box::pin(async move {
            sink.state(lens_core::StreamState::Ended);
        })
    }
}

fn pod(name: &str) -> PodRow {
    PodRow {
        namespace: "payments".into(),
        name: name.into(),
        phase: PodPhase::Running,
        status: "Running".into(),
        ready: ReadyCount { ready: 1, total: 1 },
        restarts: 0,
        node: Some("node-a".into()),
        created: None,
    }
}

const T0: Duration = Duration::from_hours(500_000);

struct Harness {
    api: Api,
    clock: Arc<TestClock>,
    repaints: Arc<AtomicUsize>,
    cancelled: Arc<AtomicBool>,
}

fn harness(steps: Vec<Step>) -> Harness {
    let clock = Arc::new(TestClock(Mutex::new(UNIX_EPOCH + T0)));
    let repaints = Arc::new(AtomicUsize::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let counter = Arc::clone(&repaints);
    let api = Api::new(
        Arc::new(Scripted {
            steps,
            cancelled: Arc::clone(&cancelled),
        }),
        Arc::clone(&clock) as Arc<dyn Clock>,
        Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .unwrap();
    Harness {
        api,
        clock,
        repaints,
        cancelled,
    }
}

/// Polls `cond` until it holds, failing after two seconds. The deadline only bounds the test;
/// no expected value depends on the wall clock (rule E4).
fn wait_until(mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !cond() {
        assert!(Instant::now() < deadline, "condition not met in time");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn freshness(w: &Watch<PodRow>) -> Option<Freshness> {
    match w.latest()?.as_ref() {
        QueryResult::Value(s) => Some(s.freshness),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}

fn ctx() -> ContextId {
    ContextId("kind-dev".into())
}

#[test]
fn a_watch_is_connecting_until_its_first_result() {
    // provenance: derived from rule A1: before any result there is no value to show, so the
    // screen must draw "connecting", not an empty list.
    let h = harness(vec![Step::Hang]);
    let w = h.api.watch_pods(&ctx(), NamespaceScope::All);
    assert!(w.latest().is_none());
    assert_eq!(w.generation(), 0);
}

#[test]
fn rows_arrive_live_and_wake_the_ui() {
    // provenance: derived from rules A2 (a connected watch is live) and D2 (repaint on data).
    let h = harness(vec![Step::Rows(vec![pod("api-1")]), Step::Hang]);
    let w = h.api.watch_pods(&ctx(), NamespaceScope::All);
    wait_until(|| w.latest().is_some());
    let latest = w.latest().unwrap();
    let QueryResult::Value(s) = latest.as_ref() else {
        panic!("expected a value, got {latest:?}");
    };
    assert_eq!(s.freshness, Freshness::Live);
    assert_eq!(s.value, vec![pod("api-1")]);
    assert!(h.repaints.load(Ordering::SeqCst) >= 1);
}

#[test]
fn a_dropped_watch_turns_stale_at_the_clock_time_and_keeps_its_rows() {
    // provenance: derived from rule A2: stale carries the time the watch dropped, and the last
    // state seen is still shown, marked stale.
    let gate = Arc::new(tokio::sync::Notify::new());
    let h = harness(vec![
        Step::Rows(vec![pod("api-1")]),
        Step::Gate(Arc::clone(&gate)),
        Step::Dropped,
        Step::Hang,
    ]);
    let w = h.api.watch_pods(&ctx(), NamespaceScope::All);
    wait_until(|| freshness(&w) == Some(Freshness::Live));
    let drop_time = UNIX_EPOCH + T0 + Duration::from_secs(90);
    *h.clock.0.lock().unwrap() = drop_time;
    gate.notify_one();
    wait_until(|| freshness(&w) == Some(Freshness::Stale { since: drop_time }));
    let QueryResult::Value(s) = w.latest().unwrap().as_ref().clone() else {
        panic!("expected a value");
    };
    assert_eq!(s.value, vec![pod("api-1")]);
}

#[test]
fn a_second_drop_keeps_the_first_drop_time() {
    // provenance: derived from rule A2: "stale since" is when the watch first dropped.
    let gate = Arc::new(tokio::sync::Notify::new());
    let h = harness(vec![
        Step::Rows(vec![pod("api-1")]),
        Step::Dropped,
        Step::Gate(Arc::clone(&gate)),
        Step::Dropped,
        Step::Hang,
    ]);
    let w = h.api.watch_pods(&ctx(), NamespaceScope::All);
    let first = UNIX_EPOCH + T0;
    wait_until(|| freshness(&w) == Some(Freshness::Stale { since: first }));
    *h.clock.0.lock().unwrap() = first + Duration::from_secs(300);
    let generation = w.generation();
    gate.notify_one();
    // Give the second drop a chance to run; it must change nothing.
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(freshness(&w), Some(Freshness::Stale { since: first }));
    assert_eq!(w.generation(), generation);
}

#[test]
fn a_watch_that_ends_is_no_longer_live() {
    // provenance: derived from rule A2: a view whose watch has stopped never keeps showing live.
    let h = harness(vec![Step::Rows(vec![pod("api-1")])]);
    let w = h.api.watch_pods(&ctx(), NamespaceScope::All);
    wait_until(|| matches!(freshness(&w), Some(Freshness::Stale { .. })));
}

#[test]
fn a_forbidden_watch_is_an_error_not_an_empty_list() {
    // provenance: derived from rule A1: "forbidden by RBAC" is its own result.
    let error = QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: ctx(),
            namespace: None,
            kind: "Pod".into(),
            name: None,
        },
        message: "pods is forbidden".into(),
    };
    let h = harness(vec![Step::Failed(error.clone()), Step::Hang]);
    let w = h.api.watch_pods(&ctx(), NamespaceScope::All);
    wait_until(|| w.latest().is_some());
    assert_eq!(*w.latest().unwrap(), QueryResult::Error(error));
}

#[test]
fn dropping_a_watch_cancels_it_promptly() {
    // provenance: derived from rule D4: closing a view cancels its stream.
    let h = harness(vec![Step::Rows(vec![pod("api-1")]), Step::Hang]);
    let w = h.api.watch_pods(&ctx(), NamespaceScope::All);
    wait_until(|| w.latest().is_some());
    assert!(!h.cancelled.load(Ordering::SeqCst));
    drop(w);
    wait_until(|| h.cancelled.load(Ordering::SeqCst));
}

#[test]
fn list_contexts_answers_through_a_ticket() {
    // provenance: derived from rule D1: the request returns a ticket the screen polls.
    let h = harness(vec![]);
    let mut ticket = h.api.list_contexts();
    let mut answer = None;
    wait_until(|| match ticket.poll() {
        TicketPoll::Ready(v) => {
            answer = Some(v);
            true
        }
        TicketPoll::Pending => false,
        TicketPoll::Lost => panic!("ticket lost"),
    });
    let contexts = answer.unwrap().unwrap();
    assert_eq!(contexts.len(), 1);
    assert_eq!(ticket.poll(), TicketPoll::Lost);
}
