//! The Problems screen over hand-built results of `Api::problems` (the rig draws it inside the
//! real shell), plus one pass through the whole app. All names are fictional (rule E7).
//! provenance: derived from design/mock/index.html (contract, F5: `SCREENS.problems`: worst
//! first, severity pill, object with namespace, why, since) and rules A1, A2, A7, C5. The empty
//! and partial copy is new (the mock has none) and is pinned here. Times are hand-derived: the
//! fixture epoch is 500000 h after 1970-01-01, which is 20833 whole days and 8 h, so 08:00:00 UTC.

use super::list::{kind_label, severity_word};
use crate::screens::events::Target;
use crate::screens::events::rig::{H, Which, has, live, rig};
use egui_kittest::kittest::Queryable;
use kubecortex_api::fixture_epoch;
use kubecortex_core::{
    ContextId, Freshness, NodePressure, ObjectRef, Problem, ProblemKind, QueryResult, ResourceKind,
    ResultScope, Severity, Snapshot,
};
use std::time::Duration;

fn object(kind: ResourceKind, ns: Option<&str>, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("lab".to_owned()),
        namespace: ns.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

fn problem(kind: ProblemKind, object: ObjectRef, summary: &str, since_min: Option<u64>) -> Problem {
    Problem {
        severity: kind.severity(),
        kind,
        object,
        summary: summary.to_owned(),
        since: since_min.and_then(|m| fixture_epoch().checked_sub(Duration::from_mins(m))),
        freshness: Freshness::Live,
    }
}

/// Worst first, as `find_problems` sorts: two failing, then one stuck.
fn three() -> Vec<Problem> {
    vec![
        problem(
            ProblemKind::NodeNotReady,
            object(ResourceKind::Node, None, "node-a"),
            "Ready is False: kubelet stopped posting status",
            Some(2),
        ),
        problem(
            ProblemKind::CrashLoop,
            object(ResourceKind::Pod, Some("payments"), "gw-1"),
            "Container keeps crashing (status CrashLoopBackOff, 17 restarts)",
            None,
        ),
        problem(
            ProblemKind::RolloutStuck,
            object(ResourceKind::Deployment, Some("payments"), "gw"),
            "Rollout exceeded its progress deadline",
            Some(52),
        ),
    ]
}

fn partial(value: Vec<Problem>, missing: &[&str]) -> QueryResult<Vec<Problem>> {
    QueryResult::Value(Snapshot {
        value,
        freshness: Freshness::Live,
        scope: ResultScope::Partial {
            missing: missing.iter().map(|m| (*m).to_owned()).collect(),
        },
    })
}

/// The Y of the first label `text`.
fn top(h: &H, text: &str) -> f32 {
    h.get_all_by_label(text)
        .map(|n| n.rect().min.y)
        .fold(f32::MAX, f32::min)
}

fn show(result: Option<QueryResult<Vec<Problem>>>) -> H {
    let mut h = rig(Which::Problems, Vec::new(), result);
    h.run_steps(4);
    h
}

#[test]
fn problems_keep_the_engines_order_failing_before_stuck() {
    let h = show(Some(live(three())));
    // Two Failing rows, then the Stuck one, each below the one before.
    assert_eq!(h.get_all_by_label("Failing").count(), 2);
    h.get_by_label("Stuck");
    assert!(top(&h, "Node not ready") < top(&h, "Crash loop"));
    assert!(top(&h, "Crash loop") < top(&h, "Rollout stuck"));
    assert!(top(&h, "Failing") < top(&h, "Stuck"));
    for header in ["Severity", "Kind", "Object", "Why", "Since"] {
        h.get_by_label(header);
    }
    h.get_by_label("Node/node-a");
    h.get_by_label("Pod/gw-1");
    h.get_by_label("Deployment/gw");
    // The namespace sits under each namespaced object: the pod and the deployment.
    assert_eq!(h.get_all_by_label("payments").count(), 2);
    h.get_by_label("Ready is False: kubelet stopped posting status");
    // No "Ask why" on a row: Wave 7 step 0 wired only the pod crash notice's button (task E7 may
    // add this one). The pin stays, with this reason in place of "there is no assistant".
    assert!(h.query_by_label("Ask why").is_none());
    // provenance: derived from `design/mock/index.html` `#screen=problems`: the freshness line
    // is `header("Problems", "Cluster", "pods, nodes and releases")`, "Live, watching <sources>"
    // with the sources named, never a row count. The app's sources are the four watches
    // `ProblemSources` takes (pods, deployments, nodes, events); the mock's "releases" is not
    // built yet, and "deployments" and "events" are inputs the mock's line leaves out.
    h.get_by_label_contains("Live, watching pods, deployments, nodes and events");
    assert!(h.query_by_label_contains("3 problems").is_none());
}

#[test]
fn since_is_an_age_or_not_reported_never_the_objects_age() {
    let h = show(Some(live(three())));
    // 2, none and 52 minutes before the clock: "2m", "not reported", "52m" (kubectl HumanDuration).
    h.get_by_label("2m");
    h.get_by_label("not reported");
    h.get_by_label("52m");
}

#[test]
fn an_object_that_has_a_pod_detail_is_a_link_to_it() {
    let mut h = show(Some(live(three())));
    h.get_by_label("Pod/gw-1").click();
    h.run_steps(2);
    assert_eq!(
        h.state().problems.open,
        Some(Target::Pod {
            namespace: "payments".to_owned(),
            name: "gw-1".to_owned()
        })
    );
}

#[test]
fn a_partial_result_shows_what_is_missing_with_the_rows_it_has() {
    let h = show(Some(partial(
        three(),
        &[
            "events (still connecting)",
            "pods: namespace billing (forbidden)",
        ],
    )));
    h.get_by_label(
        "Problems may be incomplete: events (still connecting); pods: namespace billing (forbidden)",
    );
    h.get_by_label("Pod/gw-1");
    assert!(h.query_by_label_contains("No problems").is_none());
}

#[test]
fn an_empty_partial_result_is_never_the_all_clear() {
    let h = show(Some(partial(Vec::new(), &["pods (still connecting)"])));
    h.get_by_label("Problems may be incomplete: pods (still connecting)");
    h.get_by_label("No problems found in what could be read");
    assert!(h.query_by_label("No problems in this cluster").is_none());
    assert!(h.query_by_label("Severity").is_none());
}

#[test]
fn a_partial_result_that_names_nothing_still_says_so() {
    let h = show(Some(partial(Vec::new(), &[])));
    h.get_by_label("Problems may be incomplete: the backend did not say which parts are missing.");
    assert!(h.query_by_label("No problems in this cluster").is_none());
}

#[test]
fn no_answer_yet_is_connecting_not_no_problems() {
    let h = show(None);
    // Wave 18: the first read is a skeleton, named for what is read.
    h.get_by_label("Loading problems from lab");
    assert!(h.query_by_label_contains("No problems").is_none());
    // Wave 18 (owner decision 7): the skeleton wears the list's real headers, never rows.
    h.get_by_label("Severity");
    assert!(h.query_by_label("Pod/gw-1").is_none());
}

#[test]
fn a_result_the_engine_could_not_work_out_is_unsupported_with_its_reason() {
    let reason = "problems need at least one readable list; missing: pods (still connecting)";
    let h = show(Some(QueryResult::Unsupported {
        reason: reason.to_owned(),
    }));
    h.get_by_label("Listing problems is not supported here");
    h.get_by_label(reason);
    assert!(h.query_by_label_contains("No problems").is_none());
}

#[test]
fn an_empty_complete_live_result_is_the_all_clear() {
    let h = show(Some(live(Vec::new())));
    h.get_by_label("No problems in this cluster");
    h.get_by_label("The watches are connected and nothing in them is failing or stuck.");
    assert!(h.query_by_label_contains("incomplete").is_none());
}

#[test]
fn an_empty_complete_result_from_a_dropped_watch_says_it_is_the_last_state_seen() {
    let since = fixture_epoch() - Duration::from_mins(10);
    let h = show(Some(QueryResult::Value(Snapshot {
        value: Vec::new(),
        freshness: Freshness::Stale { since },
        scope: ResultScope::Complete,
    })));
    // 10 minutes before 08:00:00 UTC.
    h.get_by_label_contains("Stale since 07:50:00");
    h.get_by_label_contains("The last state seen had nothing failing or stuck.");
}

#[test]
fn problems_worked_out_from_stale_data_are_marked_stale_with_the_time() {
    let since = fixture_epoch() - Duration::from_mins(10);
    let mut problems = three();
    for p in &mut problems {
        p.freshness = Freshness::Stale { since };
    }
    let h = show(Some(QueryResult::Value(Snapshot {
        value: problems,
        freshness: Freshness::Stale { since },
        scope: ResultScope::Complete,
    })));
    h.get_by_label("Evidence");
    // One mark per problem, naming when the data stopped being current.
    assert_eq!(h.get_all_by_label("Stale since 07:50:00").count(), 3);
    h.get_by_label("Pod/gw-1");
}

#[test]
fn live_problems_carry_no_evidence_column() {
    let h = show(Some(live(three())));
    assert!(h.query_by_label("Evidence").is_none());
    assert!(!has(&h, "Stale"));
}

// provenance: derived from the kinds' definitions in kubecortex-core (docs on `ProblemKind`) and the
// mock's wording for the problems it shows; every kind has a word.
#[test]
fn every_kind_has_a_label_and_a_severity_word() {
    assert_eq!(kind_label(&ProblemKind::CrashLoop), "Crash loop");
    assert_eq!(kind_label(&ProblemKind::ImagePull), "Image pull failing");
    assert_eq!(
        kind_label(&ProblemKind::Pending { reason: None }),
        "Cannot be scheduled"
    );
    assert_eq!(
        kind_label(&ProblemKind::NodeUnreachable),
        "Node unreachable"
    );
    assert_eq!(
        kind_label(&ProblemKind::NodePressure {
            pressure: NodePressure::Memory
        }),
        "Memory pressure"
    );
    assert_eq!(
        kind_label(&ProblemKind::ReplicaFailure {
            reason: "FailedCreate\u{1b}".to_owned()
        }),
        "Replicas failing: FailedCreate"
    );
    assert_eq!(kind_label(&ProblemKind::Unavailable), "Unavailable");
    assert_eq!(severity_word(Severity::Failing), "Failing");
    assert_eq!(severity_word(Severity::Stuck), "Stuck");
}

// provenance: the demo staging cluster has failing pods and a stalled rollout (design/mock
// `PODS`, `DEPLOYS`), so the engine's answer has rows; their number is the engine's and not
// asserted here (rule E: no copying our own output).
#[test]
fn through_the_app_the_engines_problems_are_listed_and_there_is_no_all_clear() {
    use crate::app::tests::{harness_sized, has_label, wait_until};
    use kubecortex_api::FixtureBackend;
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Problems")
        .next()
        .expect("a Problems entry in the sidebar")
        .click();
    wait_until(&mut h, "the problems", |h| has_label(h, "Severity"));
    h.get_all_by_label("Failing")
        .next()
        .expect("a failing problem");
    assert!(h.query_by_label("No problems in this cluster").is_none());
}

// Wave 37: the grouped view. provenance: derived from design/mock/NOTES.md "Feature gaps" (the
// Problems rows: "N problems on node ...", a toggle between "By cause" and "One row each", one
// compact line for checks that could not run). The view is built by hand here; the grouping rules
// are pinned where they are made (`kubecortex_api::sre::view`).
mod by_cause {
    use super::*;
    use kubecortex_api::sre::{Cause, Member, ProblemsView, Shared, Unchecked};
    use kubecortex_core::sre::{DetectorKind, GroupKind, WhatChanged};

    fn view(causes: Vec<Cause>, unchecked: Vec<Unchecked>) -> ProblemsView {
        ProblemsView {
            legacy: three(),
            found: Vec::new(),
            causes,
            ran: (14, 15),
            unchecked,
        }
    }

    fn not_recorded() -> WhatChanged {
        WhatChanged::NotRecorded {
            reason: "nothing records changes yet".to_owned(),
        }
    }

    fn grouped() -> Vec<Cause> {
        vec![
            Cause {
                shared: Some(Shared {
                    kind: GroupKind::Node,
                    subject: "node-a".to_owned(),
                }),
                members: vec![Member::Problem(0), Member::Problem(1)],
                changes: not_recorded(),
            },
            Cause {
                shared: None,
                members: vec![Member::Problem(2)],
                changes: not_recorded(),
            },
        ]
    }

    fn drawn(view: ProblemsView) -> H {
        drawn_after(view, None)
    }

    /// Drawn for a user who last looked at `looked` (seconds since 1970), or for the first time.
    fn drawn_after(view: ProblemsView, looked: Option<i64>) -> H {
        let mut h = rig(Which::Problems, Vec::new(), Some(live(three())));
        if let Some(at) = looked {
            h.state()
                .api
                .settings_store()
                .update(|s| {
                    s.problems_seen.insert("lab".to_owned(), at);
                })
                .expect("settings are kept");
        }
        h.state_mut().problem_view = Some(live(view));
        h.run_steps(4);
        h
    }

    #[test]
    fn rows_that_share_a_cause_sit_under_one_heading_and_the_count_is_the_views() {
        let h = drawn(view(grouped(), Vec::new()));
        // provenance: derived from `mock_problems-by-cause` (`gpRow`/`SCREENS.problems` in
        // design/mock/index.html): a heading bar per cause, "<title>", "<n> problems · grouped by
        // same node", and the summary line "<n> problems in <c> causes, worst first. ...".
        h.get_by_label("Node node-a");
        h.get_by_label("2 problems \u{b7} grouped by same node");
        h.get_by_label_contains("3 problems in 2 causes, worst first.");
        h.get_by_label("By cause");
        h.get_by_label("One row each");
        // A row that shares nothing is its own cause, with a heading naming its object.
        assert_eq!(h.get_all_by_label("Node node-a").count(), 1);
        h.get_by_label("Deployment payments/gw");
        // No change source was read: said once, never as "nothing changed".
        assert_eq!(
            h.get_all_by_label_contains("What changed before each problem: not recorded")
                .count(),
            1
        );
        assert!(!has(&h, "nothing in the window"));
    }

    #[test]
    fn one_row_each_drops_the_headings_and_keeps_every_row() {
        let mut h = drawn(view(grouped(), Vec::new()));
        h.get_by_label("One row each").click();
        h.run_steps(4);
        assert!(!has(&h, "grouped by same node"));
        h.get_by_label("Node/node-a");
        h.get_by_label("Pod/gw-1");
        h.get_by_label("Deployment/gw");
    }

    #[test]
    fn checks_that_could_not_run_are_one_compact_line_and_an_empty_list_is_not_an_all_clear() {
        let unchecked = vec![Unchecked {
            detector: DetectorKind::KubeletSkew,
            why: vec!["not read yet".to_owned()],
            ran: false,
        }];
        let h = drawn(view(Vec::new(), unchecked));
        h.get_by_label_contains("1 check could not run (14 of 15 ran)");
        h.get_by_label("No problems found in what could be read");
        assert!(!has(&h, "nothing in them is failing or stuck"));
    }

    #[test]
    fn with_every_check_run_an_empty_view_is_the_all_clear() {
        let mut v = view(Vec::new(), Vec::new());
        v.legacy.clear();
        v.ran = (15, 15);
        let h = drawn(v);
        h.get_by_label("No problems in this cluster");
    }

    /// derived (rule: never a wrong number; owner fix 2026-12-09): every row sits under a heading
    /// that counts it, so each heading's "N problem(s)" equals the rows drawn under it.
    #[test]
    fn every_heading_counts_exactly_the_rows_under_it() {
        let h = drawn(view(grouped(), Vec::new()));
        let mut heads: Vec<(f32, usize)> = h
            .query_all_by_label_contains(" problem")
            .filter_map(|n| {
                use egui_kittest::kittest::NodeT as _;
                let node = n.accesskit_node();
                let label = node.label().or_else(|| node.value())?;
                let count = label.split(' ').next()?.parse::<usize>().ok()?;
                (label.contains("problem") && !label.contains(" in "))
                    .then_some((n.rect().min.y, count))
            })
            .collect();
        heads.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut rows = Vec::new();
        for object in ["Node/node-a", "Pod/gw-1", "Deployment/gw"] {
            rows.push(h.get_by_label(object).rect().min.y);
        }
        assert_eq!(heads.len(), 2, "one heading per cause: {heads:?}");
        for (i, (y, count)) in heads.iter().enumerate() {
            let next = heads.get(i + 1).map_or(f32::MAX, |n| n.0);
            let under = rows.iter().filter(|r| **r > *y && **r < next).count();
            assert_eq!(under, *count, "heading at {y}");
        }
        assert_eq!(rows.iter().filter(|r| **r < heads[0].0).count(), 0);
    }

    fn settle(h: &mut H) {
        h.run_steps(4);
    }

    fn looked_at(h: &H) -> Option<i64> {
        h.state()
            .api
            .settings_store()
            .settings()
            .problems_seen
            .get("lab")
            .copied()
    }

    #[test]
    fn a_first_look_marks_nothing_new_and_keeps_the_time_for_the_next_look() {
        // provenance: derived from `mock_problems-by-cause` (`gprob=first`): "First look at this
        // context: nothing is marked new." and no Mark as seen button.
        let mut h = drawn(view(grouped(), Vec::new()));
        settle(&mut h);
        h.get_by_label_contains("First look at this context: nothing is marked new.");
        assert!(!has(&h, "Mark as seen"));
        // Fixture epoch 08:00:00 UTC is 500000 h after 1970: 1_800_000_000 s.
        assert_eq!(looked_at(&h), Some(1_800_000_000));
    }

    #[test]
    fn a_problem_that_began_after_the_last_look_is_new_until_it_is_marked_seen() {
        // provenance: derived from `mock_problems-by-cause`: "You last looked at 13:55. 5 new
        // since then.", a New chip on the rows and the heading, and "Mark as seen". Here the
        // user looked at 07:50 (10 min before the 08:00 clock): the node began 2 min ago (new),
        // the deployment 52 min ago (not new), the pod has no known start (never new).
        let mut h = drawn_after(view(grouped(), Vec::new()), Some(1_800_000_000 - 600));
        h.get_by_label_contains("You last looked at 07:50. 1 new since then.");
        assert_eq!(h.get_all_by_label("New").count(), 2);
        h.get_by_label("Mark as seen").click();
        settle(&mut h);
        h.get_by_label_contains("0 new since then");
        assert!(!has(&h, "Mark as seen"));
        assert_eq!(looked_at(&h), Some(1_800_000_000));
    }
}
