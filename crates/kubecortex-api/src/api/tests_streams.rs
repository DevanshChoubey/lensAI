//! Pod reads, events and log streams through `Api`, over the fixture backend (rules A1, A2, A9,
//! D3, D4, D5).
//!
//! Provenance: derived from the rules named per test and from the demo scenario definitions
//! (`fixture_backend/demo_detail.rs`, fictional data modelled on `design/mock/index.html`).
//! Nothing here claims to be observed cluster behaviour.
#![cfg(feature = "fixtures")]

use super::test_support::{api_with, ctx};
use super::test_support_free::{api_over, wait_ticket, wait_until};
use crate::fixture_backend::fixture_epoch;
use crate::{ActionBehavior, FixtureBackend, LogRequest, LogStep};
use kubecortex_core::{
    Freshness, NamespaceScope, ObjectRef, QueryErrorKind, QueryResult, ResourceKind, StreamState,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn request(context: &str) -> LogRequest {
    LogRequest {
        context: ctx(context),
        namespace: "payments".to_owned(),
        pod: "api-1".to_owned(),
        container: None,
        previous: false,
        tail_lines: None,
        timestamps: false,
    }
}

fn texts(lines: &[Arc<kubecortex_core::LogLine>]) -> Vec<(u64, &str)> {
    lines.iter().map(|l| (l.seq, l.text.as_str())).collect()
}

#[test]
fn the_ring_keeps_the_newest_lines_and_counts_what_it_dropped() {
    // Rule D3: ten lines into a ring of four keeps lines 7 to 10 and says six were dropped.
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![LogStep::Burst(10)]);
    let stream = api.stream_logs_with_capacity(request("staging-eu"), 4);
    wait_until(|| stream.lines_after(0).0.last().is_some_and(|l| l.seq == 10));

    let (lines, dropped) = stream.lines_after(0);
    assert_eq!(dropped, 6);
    assert_eq!(
        texts(&lines),
        [
            (7, "burst line 7 of 10"),
            (8, "burst line 8 of 10"),
            (9, "burst line 9 of 10"),
            (10, "burst line 10 of 10"),
        ]
    );
    // A screen that drew up to line 3 missed lines 4, 5 and 6.
    let (lines, dropped) = stream.lines_after(3);
    assert_eq!((lines.len(), dropped), (4, 3));
    // A screen that is keeping up misses nothing.
    let (lines, dropped) = stream.lines_after(8);
    assert_eq!(
        texts(&lines),
        [(9, "burst line 9 of 10"), (10, "burst line 10 of 10")]
    );
    assert_eq!(dropped, 0);
    let (lines, dropped) = stream.lines_after(10);
    assert_eq!(lines.len(), 0);
    assert_eq!(dropped, 0);
}

#[test]
fn a_ring_that_never_fills_drops_nothing() {
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![LogStep::Burst(3)]);
    let stream = api.stream_logs(request("staging-eu"));
    wait_until(|| stream.lines_after(0).0.len() == 3);
    let (lines, dropped) = stream.lines_after(0);
    assert_eq!(dropped, 0);
    assert_eq!(lines.first().map(|l| l.seq), Some(1));
}

#[test]
fn control_characters_are_stripped_from_log_lines_but_tabs_stay() {
    // Rule D5: ESC, CR and the C1 CSI are removed before a line reaches the ring.
    let line = "a\u{1b}[31mred\u{1b}[0m\tb\r\u{9b}c".to_owned();
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![LogStep::Line(line)]);
    let stream = api.stream_logs(request("staging-eu"));
    wait_until(|| !stream.lines_after(0).0.is_empty());
    let (lines, _) = stream.lines_after(0);
    assert_eq!(texts(&lines), [(1, "a[31mred[0m\tbc")]);
}

#[test]
fn dropping_a_log_stream_cancels_the_backend_future() {
    // Rule D4: closing the tab drops the stream, which must stop the backend promptly.
    let script = vec![LogStep::Line("hello".to_owned())];
    let (api, spy) = api_with(&ActionBehavior::Accept, script);
    let stream = api.stream_logs(request("staging-eu"));
    wait_until(|| !stream.lines_after(0).0.is_empty());
    assert!(!spy.log_future_dropped.load(Ordering::SeqCst));
    drop(stream);
    wait_until(|| spy.log_future_dropped.load(Ordering::SeqCst));
}

#[test]
fn an_open_stream_with_lines_has_moved_its_generation() {
    // The generation goes up on every line and state change, so a screen can skip idle frames.
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![LogStep::Line("x".to_owned())]);
    let stream = api.stream_logs(request("staging-eu"));
    wait_until(|| stream.state() == StreamState::Open && !stream.lines_after(0).0.is_empty());
    assert!(stream.generation() > 0);
}

#[test]
fn an_ending_script_ends_the_stream_and_a_failing_one_fails_it() {
    let (api, _spy) = api_with(
        &ActionBehavior::Accept,
        vec![LogStep::Line("bye".to_owned()), LogStep::End],
    );
    let stream = api.stream_logs(request("staging-eu"));
    wait_until(|| stream.state() == StreamState::Ended);
    assert_eq!(stream.lines_after(0).0.len(), 1);

    let script = vec![LogStep::Fail(
        QueryErrorKind::Forbidden,
        "no logs for you".to_owned(),
    )];
    let (api, _spy) = api_with(&ActionBehavior::Accept, script);
    let stream = api.stream_logs(request("staging-eu"));
    wait_until(|| matches!(stream.state(), StreamState::Failed(_)));
    let StreamState::Failed(e) = stream.state() else {
        panic!("expected Failed, got {:?}", stream.state());
    };
    assert_eq!(e.kind, QueryErrorKind::Forbidden);
    assert_eq!(e.target.name.as_deref(), Some("api-1"));
}

#[test]
fn an_empty_script_stays_open_and_a_pod_without_a_script_fails() {
    let (api, _spy) = api_with(&ActionBehavior::Accept, vec![]);
    let stream = api.stream_logs(request("staging-eu"));
    wait_until(|| stream.state() == StreamState::Open);
    let mut other_pod = request("staging-eu");
    other_pod.pod = "ghost".to_owned();
    let ghost = api.stream_logs(other_pod);
    wait_until(|| matches!(ghost.state(), StreamState::Failed(_)));
}

#[test]
fn the_demo_pod_detail_is_a_snapshot_taken_now() {
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let result = wait_ticket(api.get_pod(
        &ctx("staging-eu"),
        "payments",
        "payments-gateway-66b4d7c8f-lm5sd",
    ));
    let QueryResult::Value(snapshot) = result else {
        panic!("{result:?}");
    };
    // The Api, not the backend, stamps the time (rule A2); FixedClock reads the fixture epoch.
    assert_eq!(
        snapshot.freshness,
        Freshness::Snapshot {
            at: fixture_epoch()
        }
    );
    // The mock lists 17 restarts and CrashLoopBackOff for this pod.
    assert_eq!(snapshot.value.row.restarts, 17);
    assert_eq!(snapshot.value.containers.len(), 1);
    assert_eq!(snapshot.value.containers[0].restarts, 17);
}

#[test]
fn a_pod_without_detail_is_unsupported_not_empty() {
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let result = wait_ticket(api.get_pod(&ctx("kind-dev"), "default", "hello-web-5d8f7b6c9-4vq2k"));
    assert!(
        matches!(result, QueryResult::Unsupported { .. }),
        "{result:?}"
    );
}

#[test]
fn the_demo_yaml_has_no_managed_fields() {
    // Rule A9: managedFields are removed from the YAML view.
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let target = ObjectRef {
        context: ctx("staging-eu"),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Pod,
        name: "payments-gateway-66b4d7c8f-lm5sd".to_owned(),
    };
    let QueryResult::Value(snapshot) = wait_ticket(api.get_yaml(&target)) else {
        panic!("no yaml");
    };
    assert!(snapshot.value.contains("kind: Pod"));
    assert!(!snapshot.value.contains("managedFields"));
}

#[test]
fn the_events_watch_delivers_live_rows_filtered_by_scope_and_object() {
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let all = api.watch_events(&ctx("staging-eu"), NamespaceScope::All, None);
    wait_until(|| all.latest().is_some());
    let QueryResult::Value(snapshot) = all.latest().unwrap().as_ref().clone() else {
        panic!("{:?}", all.latest());
    };
    assert_eq!(snapshot.freshness, Freshness::Live);
    assert_eq!(snapshot.value.len(), 5);

    let involved = ObjectRef {
        context: ctx("staging-eu"),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Pod,
        name: "payments-gateway-66b4d7c8f-lm5sd".to_owned(),
    };
    let one_pod = api.watch_events(&ctx("staging-eu"), NamespaceScope::All, Some(involved));
    wait_until(|| one_pod.latest().is_some());
    let QueryResult::Value(snapshot) = one_pod.latest().unwrap().as_ref().clone() else {
        panic!("{:?}", one_pod.latest());
    };
    let reasons: Vec<&str> = snapshot.value.iter().map(|e| e.reason.as_str()).collect();
    assert_eq!(reasons, ["BackOff", "Pulled"]);

    let ns = api.watch_events(
        &ctx("staging-eu"),
        NamespaceScope::One("ledger-sync".into()),
        None,
    );
    wait_until(|| ns.latest().is_some());
    let QueryResult::Value(snapshot) = ns.latest().unwrap().as_ref().clone() else {
        panic!("{:?}", ns.latest());
    };
    assert_eq!(snapshot.value.len(), 1);
    assert_eq!(snapshot.value[0].reason, "Failed");
}

#[test]
fn the_demo_has_a_log_script_for_the_crashing_pod() {
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let mut req = request("staging-eu");
    req.pod = "payments-gateway-66b4d7c8f-lm5sd".to_owned();
    let stream = api.stream_logs(req);
    wait_until(|| stream.state() == StreamState::Ended);
    let (lines, dropped) = stream.lines_after(0);
    assert_eq!(dropped, 0);
    assert_eq!(lines.len(), 3);
    assert!(lines[2].text.contains("FATAL"));
}
