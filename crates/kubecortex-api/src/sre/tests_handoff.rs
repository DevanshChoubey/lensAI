//! The handoff exit. Expected values are `derived` from the design's section 5 (what the handoff
//! text holds, the closing line, outbox first, exposed contexts only) and "What a brief may
//! contain (D7)" (never Secret data, ConfigMap values, env values, Helm values, manifests,
//! tokens). The canaries are fictional strings that must not appear anywhere.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::book::{IssueBook, Run};
use super::detect::{detect_all, testkit};
use super::group::Links;
use super::handoff::{HANDOFF_CLOSING, handoff_text, issue_json, summary_json, visible_issues};
use super::persist::SreStore;
use super::thresholds::Thresholds;
use kubecortex_core::sre::DetectorKind as D;
use kubecortex_core::sre::{
    ChangeEvent, ChangeSource, Input, Issue, IssueId, Reading, ReadingUnit, ReadingValue,
    WhatChanged,
};
use kubecortex_core::{
    ContextId, EventRow, EventType, Freshness, PodPhase, PodRow, ReadyCount, ResourceKind as K,
};
use serde_json::Value;
use std::collections::BTreeSet;

const CANARIES: [&str; 3] = ["CANARY-PW-7001", "CANARY-TOKEN-7002", "CANARY-URL-7003"];

fn issue_from_pipeline() -> (IssueBook, IssueId) {
    let mut i = testkit::blank();
    let now = testkit::now();
    i.pods = testkit::read(vec![PodRow {
        namespace: "payments".to_owned(),
        name: "api-1".to_owned(),
        phase: PodPhase::Pending,
        status: "Pending".to_owned(),
        ready: ReadyCount { ready: 0, total: 1 },
        restarts: 0,
        node: None,
        created: Some(testkit::ago(30)),
    }]);
    i.events = testkit::read(vec![
        EventRow {
            namespace: "payments".to_owned(),
            involved: ("Pod".to_owned(), "api-1".to_owned()),
            event_type: EventType::Warning,
            reason: "FailedScheduling".to_owned(),
            message: "0/3 nodes are available; pull secret password=CANARY-PW-7001 rejected".to_owned(),
            count: 3,
            first_seen: Some(testkit::ago(30)),
            last_seen: Some(testkit::ago(1)),
        },
        EventRow {
            namespace: "payments".to_owned(),
            involved: ("ReplicaSet".to_owned(), "api-7d9".to_owned()),
            event_type: EventType::Warning,
            reason: "FailedCreate".to_owned(),
            message: "exceeded quota: team-a; token=CANARY-TOKEN-7002 image postgres://u:CANARY-URL-7003@reg.example.com/x"
                .to_owned(),
            count: 2,
            first_seen: Some(testkit::ago(5)),
            last_seen: Some(testkit::ago(2)),
        },
    ]);
    let d = detect_all(&i, &Thresholds::default());
    assert_ne!(d.findings.len(), 0);
    let mut book = IssueBook::default();
    let change = ChangeEvent {
        source: ChangeSource::HelmRevision,
        subject: testkit::obj(K::Pod, Some("payments"), "api-1"),
        name: "ledger".to_owned(),
        revision: Some("4".to_owned()),
        at: testkit::ago(35),
    };
    let changes = super::changes::what_changed_before(
        &Input::read(vec![change], Freshness::Live),
        &d.findings,
        &Links::default(),
        &Thresholds {
            change_window: std::time::Duration::from_mins(15),
            ..Thresholds::default()
        },
    );
    book.apply_run(
        &Run {
            context: i.context.clone(),
            now,
            findings: d.findings,
            links: Links::default(),
            not_run: BTreeSet::new(),
            changes,
        },
        &Thresholds::default(),
    );
    let id = book
        .issues()
        .iter()
        .find(|x| x.title.contains("Pending pod"))
        .map(|x| x.id.clone())
        .unwrap();
    (book, id)
}

fn keys(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.insert(k.clone());
                keys(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| keys(x, out)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// The forbidden-things-absent test at the outbox exit: credentials in event messages that came
/// through real detectors reach neither the handoff text nor the JSON.
#[test]
fn credentials_in_cluster_text_reach_neither_the_handoff_nor_the_json() {
    let (book, id) = issue_from_pipeline();
    let mut everything = String::new();
    for issue in book.issues() {
        everything.push_str(&handoff_text(issue));
        everything.push_str(&issue_json(issue).to_string());
        everything.push_str(&summary_json(issue).to_string());
    }
    assert!(
        everything.contains("nodes are available") && everything.contains("[masked]"),
        "{everything}"
    );
    for canary in CANARIES {
        assert!(!everything.contains(canary), "{canary} leaked");
    }
    assert!(book.get(&id).is_some());
}

/// A reading built by other code with a credential still does not leave: the exit masks again.
#[test]
fn the_exit_masks_even_a_reading_that_skipped_the_detectors() {
    let (mut book, id) = issue_from_pipeline();
    let mut issue: Issue = book.get(&id).unwrap().clone();
    issue.findings[0].readings.push(Reading {
        what: "Raw".to_owned(),
        value: ReadingValue::Text("Authorization: Bearer CANARY-TOKEN-7002".to_owned()),
        unit: ReadingUnit::None,
    });
    book = IssueBook::from_parts(vec![issue.clone()], vec![]);
    let text = handoff_text(book.get(&id).unwrap());
    assert!(!text.contains("CANARY-TOKEN-7002"), "{text}");
}

/// derived (design, D7 call): the JSON has only the allowlisted field names: identity, state,
/// readings, the What-changed list and marks. A new field must be added here on purpose.
#[test]
fn the_issue_json_has_only_allowlisted_fields() {
    let (book, id) = issue_from_pipeline();
    let mut found = BTreeSet::new();
    keys(&issue_json(book.get(&id).unwrap()), &mut found);
    let allowed: BTreeSet<String> = [
        "id",
        "title",
        "severity",
        "state",
        "context",
        "namespace",
        "findings",
        "sent",
        "first_seen_ms",
        "shared_cause",
        "last_seen_ms",
        "triage",
        "evidence",
        "what_changed_before",
        "sent_mark",
        "handoff",
        "detector",
        "label",
        "object",
        "kind",
        "name",
        "freshness",
        "readings",
        "what",
        "value",
        "result",
        "changes",
        "revision",
        "at_ms",
        "picked_up",
        "client",
        "reason",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let extra: Vec<_> = found.difference(&allowed).collect();
    assert!(extra.is_empty(), "fields not on the allowlist: {extra:?}");
}

/// derived (design section 5): the handoff holds the title, severity, evidence, what changed
/// before and ends with the instruction line.
#[test]
fn the_handoff_text_has_the_sections_the_design_names() {
    let (book, id) = issue_from_pipeline();
    let text = handoff_text(book.get(&id).unwrap());
    assert!(
        text.starts_with("KubeCortex issue: Pending pod on Pod payments/api-1"),
        "{text}"
    );
    assert!(text.contains("Evidence"), "{text}");
    assert!(text.contains("What changed before:"), "{text}");
    assert!(text.contains("Helm revision ledger (revision 4)"), "{text}");
    assert!(text.ends_with(HANDOFF_CLOSING), "{text}");
    assert!(text.contains("not triaged"), "{text}");
}

/// derived (A1): when no change source was read the handoff says so, not "nothing changed".
#[test]
fn an_unread_change_source_is_said_to_be_not_recorded() {
    let (book, id) = issue_from_pipeline();
    let mut issue = book.get(&id).unwrap().clone();
    issue.changes = WhatChanged::NotRecorded {
        reason: "no history kept".to_owned(),
    };
    assert!(handoff_text(&issue).contains("not recorded: no history kept"));
}

/// derived (design section 5): outbox first (newest sent first), then open unsent issues worst
/// first; a context that is not exposed is invisible; dismissed sent issues are not listed, a
/// cleared sent one is.
#[test]
fn the_outbox_comes_first_and_only_exposed_contexts_show() {
    let mut book = IssueBook::default();
    let t = Thresholds::default();
    let now = testkit::now();
    let mk = |ctxn: &str, name: &str, det: kubecortex_core::sre::DetectorKind| {
        let object = kubecortex_core::ObjectRef {
            context: ContextId(ctxn.to_owned()),
            namespace: Some("payments".to_owned()),
            kind: K::Pod,
            name: name.to_owned(),
        };
        kubecortex_core::sre::Finding {
            key: kubecortex_core::sre::FindingKey::new(&object.context, det, &object),
            detector: det,
            namespace: object.namespace.clone(),
            context: object.context.clone(),
            object,
            severity: det.severity(),
            first_seen: now,
            last_seen: now,
            checked_at: now,
            freshness: Freshness::Live,
            readings: vec![],
            state: kubecortex_core::sre::FindingState::Open,
        }
    };
    for (c, n, d) in [
        ("a", "low", D::OomKill),
        ("a", "high", D::CrashLoop),
        ("a", "sent-old", D::ImagePull),
        ("a", "sent-new", D::ImagePull),
        ("b", "hidden", D::CrashLoop),
        ("a", "dismissed", D::ImagePull),
    ] {
        book.apply_run(
            &Run {
                context: ContextId(c.to_owned()),
                now,
                findings: vec![mk(c, n, d)],
                links: Links::default(),
                not_run: BTreeSet::new(),
                changes: WhatChanged::NothingInWindow,
            },
            &t,
        );
    }
    let id = |c: &str, n: &str| {
        IssueId::new(
            &ContextId(c.to_owned()),
            kubecortex_core::sre::GroupKind::Owner,
            &format!("Pod payments/{n}"),
        )
    };
    book.send(
        &id("a", "sent-old"),
        now + std::time::Duration::from_secs(1),
    )
    .unwrap();
    book.send(
        &id("a", "sent-new"),
        now + std::time::Duration::from_secs(2),
    )
    .unwrap();
    book.send(&id("a", "dismissed"), now).unwrap();
    book.dismiss_for_test(&id("a", "dismissed"), now);
    let exposed = |c: &ContextId| c.as_str() == "a";
    let names: Vec<String> = visible_issues(&book, &exposed)
        .iter()
        .map(|i| i.subject.clone())
        .collect();
    assert_eq!(
        names,
        [
            "Pod payments/sent-new",
            "Pod payments/sent-old",
            "Pod payments/high",
            "Pod payments/low"
        ]
    );
}

/// derived: a stored and re-read issue (readings, changes, marks) is the same issue.
#[test]
fn an_issue_survives_the_store() {
    let (book, id) = issue_from_pipeline();
    let dir = tempfile::tempdir().unwrap();
    let (store, _loaded) = SreStore::open(dir.path()).unwrap();
    store.save_book(&book).unwrap();
    let (_again, loaded) = SreStore::open(dir.path()).unwrap();
    assert_eq!(loaded.book.get(&id), book.get(&id));
}
