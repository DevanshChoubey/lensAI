//! The real reads over the fixture backend (Wave 7, A7). Expected values are derived by hand from
//! the scenario each test builds (all fictional, `example.com` hosts) and from the rules named in
//! each test; none is copied from the engine's output. No cluster or model is contacted.
#![cfg(feature = "fixtures")]

use super::reads::{LiveReads, ReadDeps};
use super::tools::{ReadArgs, ReadTool};
use super::turn::{ReadOutput, ReadSource};
use super::view::ReadResult;
use crate::FixtureBackend;
use crate::fixture_backend::{LogStep, Scenario, Step, context_info, fixture_epoch, pod};
use kubecortex_core::{Clock, ContextId, Freshness, ResultScope};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

struct Now;

impl Clock for Now {
    fn now(&self) -> SystemTime {
        fixture_epoch() + Duration::from_secs(60)
    }
}

fn ctx() -> ContextId {
    ContextId("test-ctx".to_owned())
}

fn source(scenario: Scenario) -> LiveReads {
    let reads = LiveReads::default();
    reads.bind(ReadDeps {
        backend: Arc::new(FixtureBackend::new(vec![(
            context_info("test-ctx", "/fixture/kubeconfig", true),
            scenario,
        )])),
        clock: Arc::new(Now),
    });
    reads
}

fn args(namespace: Option<&str>, name: Option<&str>) -> ReadArgs {
    ReadArgs {
        namespace: namespace.map(str::to_owned),
        name: name.map(str::to_owned),
    }
}

fn logs_of(pod_name: &str, lines: &[&str]) -> Scenario {
    let mut steps: Vec<LogStep> = lines
        .iter()
        .map(|l| LogStep::Line((*l).to_owned()))
        .collect();
    steps.push(LogStep::End);
    let mut scenario = Scenario::default();
    scenario
        .logs
        .insert(("shop".to_owned(), pod_name.to_owned()), steps);
    scenario
}

async fn read(reads: &LiveReads, tool: ReadTool, a: ReadArgs) -> Result<ReadOutput, String> {
    reads.read(tool, a, ctx()).await
}

#[tokio::test]
async fn pod_logs_come_back_masked_and_stamped_as_a_snapshot_taken_now() {
    // provenance: derived from Wave 7 O5 and rule D7: a credential in a log line never reaches a
    // read result; the read is one request, so it is a snapshot at the clock's `now` (rule A2).
    let scenario = logs_of(
        "web-1",
        &[
            "10:00:01 INFO started",
            "10:00:02 DEBUG password=CANARY-PW-1 retrying",
            "10:00:03 INFO Authorization: Bearer CANARY-TOKEN-2",
        ],
    );
    let reads = source(scenario);
    let out = read(&reads, ReadTool::PodLogs, args(Some("shop"), Some("web-1")))
        .await
        .unwrap_or_else(|e| panic!("read failed: {e}"));
    let ReadResult::Logs { tail, .. } = &out.result else {
        panic!("expected logs");
    };
    let lines: Vec<&str> = tail.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], "10:00:01 INFO started");
    let everything = format!("{lines:?} {tail:?} {:?}", out.label);
    assert!(!everything.contains("CANARY"), "{everything}");
    assert_eq!(out.freshness, Freshness::Snapshot { at: Now.now() });
}

#[tokio::test]
async fn a_pod_with_no_log_script_is_an_error_not_an_empty_log() {
    // provenance: derived from rule A1 ("never a wrong number"): an unreadable log is a typed
    // failure, not "no lines".
    let reads = source(Scenario::default());
    let out = read(&reads, ReadTool::PodLogs, args(Some("shop"), Some("web-1"))).await;
    assert!(out.is_err());
}

#[tokio::test]
async fn a_read_that_needs_a_namespace_or_a_name_says_so() {
    // provenance: derived from rule A1: a missing argument is a reason, not a guess.
    let reads = source(Scenario::default());
    let no_ns = read(&reads, ReadTool::PodLogs, args(None, Some("web-1"))).await;
    assert_eq!(no_ns.err().as_deref(), Some("this read needs a namespace"));
    let no_name = read(&reads, ReadTool::Pod, args(Some("shop"), None)).await;
    assert_eq!(no_name.err().as_deref(), Some("this read needs a name"));
}

#[tokio::test]
async fn a_pod_list_is_a_snapshot_not_live_and_keeps_its_scope() {
    // provenance: derived from rule A2 (a watch read once and dropped is not live) and rule A1
    // (a partial list says what is missing).
    let scenario = Scenario {
        pods: vec![Step::Rows(
            vec![pod(
                "shop",
                "web-1",
                "Running",
                (1, 1),
                0,
                Some("node-a"),
                Duration::from_secs(30),
            )],
            ResultScope::Partial {
                missing: vec!["namespace billing: forbidden".to_owned()],
            },
        )],
        ..Scenario::default()
    };
    let reads = source(scenario);
    let out = read(&reads, ReadTool::Pods, args(None, None))
        .await
        .unwrap_or_else(|e| panic!("read failed: {e}"));
    assert_eq!(out.freshness, Freshness::Snapshot { at: Now.now() });
    assert_eq!(
        out.scope,
        ResultScope::Partial {
            missing: vec!["namespace billing: forbidden".to_owned()]
        }
    );
    let ReadResult::Rows { lines, .. } = &out.result else {
        panic!("expected rows");
    };
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("web-1"));
}

#[tokio::test]
async fn a_list_the_backend_cannot_serve_is_unsupported_with_its_reason() {
    // provenance: derived from rule A1: Unsupported carries a reason.
    let reads = source(Scenario::default());
    let out = read(&reads, ReadTool::NetworkPolicies, args(Some("shop"), None)).await;
    let Err(reason) = out else {
        panic!("expected a refusal");
    };
    assert!(reason.starts_with("not supported: "), "{reason}");
}

#[tokio::test]
async fn an_unbound_source_fails_with_a_reason_and_reads_nothing() {
    // provenance: derived from rule A1.
    let reads = LiveReads::default();
    let out = read(&reads, ReadTool::Nodes, args(None, None)).await;
    assert!(out.is_err());
}

#[tokio::test]
async fn aborting_a_read_that_never_answers_ends_it_at_once() {
    // provenance: derived from rule D4 and decision D1: cancellation is dropping the task, which
    // drops the read's future with it; a watch that never delivers must not keep it alive.
    let scenario = Scenario {
        pods: vec![Step::Hang],
        ..Scenario::default()
    };
    let reads = Arc::new(source(scenario));
    let task = {
        let reads = Arc::clone(&reads);
        tokio::spawn(async move { read(&reads, ReadTool::Pods, args(None, None)).await })
    };
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(!task.is_finished());
    task.abort();
    let joined = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap_or_else(|_| panic!("the aborted read did not end"));
    assert!(joined.is_err_and(|e| e.is_cancelled()));
}
