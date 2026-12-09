//! provenance: derived: hand count of the scripted book below; group order, sort and the noise
//! button from `design/mock/index.html` `SCREENS.sre` and `design/mock/NOTES.md` "SRE agent
//! (2026-12-09)".
//!
//! The book (fictional): on `staging-eu` three open issues judged Needs attention (`a` High, 50 s
//! old; `b` Medium, 10 s; `c` High, 20 s), one Can wait (`d`), two Noise (`n1`, `n2`), one not
//! triaged (`e`, no record); on `kind-dev`, which nobody watches, one open Needs attention (`k`)
//! and one Noise (`kn`); one Needs attention issue dismissed (`x`) and one cleared (`y`), and
//! one snoozed (`s`).

use super::*;
use crate::screens::sre::fixture::{ago, issue, judged, not_triaged};
use kubecortex_core::sre::Severity;

fn book() -> Vec<Issue> {
    let attention = TriageVerdict::NeedsAttention;
    let mut x = judged(issue("staging-eu", "x", Severity::High, 90, 1), attention);
    x.state = IssueState::Dismissed {
        at: ago(5),
        reason: Some("on purpose".to_owned()),
    };
    let mut y = issue("staging-eu", "y", Severity::Low, 300, 1);
    y.state = IssueState::Cleared { since: ago(30) };
    let mut s = judged(issue("staging-eu", "s", Severity::High, 40, 1), attention);
    s.state = IssueState::Snoozed { until: ago(0) };
    vec![
        judged(issue("staging-eu", "a", Severity::High, 50, 2), attention),
        judged(issue("staging-eu", "b", Severity::Medium, 10, 1), attention),
        judged(issue("staging-eu", "c", Severity::High, 20, 3), attention),
        judged(
            issue("staging-eu", "d", Severity::Medium, 15, 1),
            TriageVerdict::CanWait,
        ),
        judged(
            issue("staging-eu", "n1", Severity::Low, 12, 1),
            TriageVerdict::Noise,
        ),
        judged(
            issue("staging-eu", "n2", Severity::Low, 13, 1),
            TriageVerdict::Noise,
        ),
        issue("staging-eu", "e", Severity::Medium, 8, 1),
        judged(issue("kind-dev", "k", Severity::Low, 70, 1), attention),
        judged(
            issue("kind-dev", "kn", Severity::Low, 70, 1),
            TriageVerdict::Noise,
        ),
        x,
        y,
        s,
    ]
}

fn subjects(rows: &[&Issue]) -> Vec<String> {
    rows.iter()
        .map(|i| i.subject.trim_start_matches("Deployment ").to_owned())
        .collect()
}

#[test]
fn needs_attention_is_the_sidebar_predicate_for_every_issue() {
    for i in book() {
        let in_group = i.state == IssueState::Open && Group::of(&i) == Group::NeedsAttention;
        assert_eq!(in_group, needs_attention(&i), "{}", i.id.as_str());
    }
}

#[test]
fn all_contexts_keep_every_open_issue_watched_or_not() {
    let book = book();
    let list = open_list(&book, &Filters::default());
    // a, b, c on staging-eu and k on kind-dev (hand count: 4); the dismissed x and snoozed s
    // are not open.
    assert_eq!(list.count(Group::NeedsAttention), 4);
    assert_eq!(list.count(Group::CanWait), 1);
    assert_eq!(list.count(Group::NotTriaged), 1);
    assert_eq!(list.count(Group::Noise), 0, "noise is hidden");
    assert_eq!(list.noise, 3, "n1, n2, kn");
    let order: Vec<Group> = list.groups.iter().map(|g| g.group).collect();
    assert_eq!(
        order,
        [Group::NeedsAttention, Group::CanWait, Group::NotTriaged]
    );
    assert_eq!(list.keys().len(), 6);
}

#[test]
fn rows_sort_by_severity_then_newest() {
    let book = book();
    let list = open_list(&book, &Filters::default());
    let first = list.groups.first().expect("the first group");
    // High: c (20 s) before a (50 s); then Medium b; then Low k.
    assert_eq!(subjects(&first.rows), ["c", "a", "b", "k"]);
    assert_eq!(first.heading(), "Needs attention, 4");
}

#[test]
fn the_noise_count_is_the_rows_shown_when_expanded_in_the_context_filter() {
    let mut filters = Filters {
        context: Some(ContextId("staging-eu".to_owned())),
        ..Filters::default()
    };
    let book = book();
    let hidden = open_list(&book, &filters);
    assert_eq!(hidden.noise, 2, "n1 and n2 on staging-eu");
    filters.noise = true;
    let shown = open_list(&book, &filters);
    assert_eq!(shown.count(Group::Noise), hidden.noise);
    assert_eq!(
        shown.groups.last().map(|g| g.group),
        Some(Group::Noise),
        "noise is drawn last"
    );
}

#[test]
fn a_verdict_segment_keeps_its_group_only() {
    let filters = Filters {
        verdict: VerdictFilter::CanWait,
        noise: true,
        ..Filters::default()
    };
    let book = book();
    let list = open_list(&book, &filters);
    let order: Vec<Group> = list.groups.iter().map(|g| g.group).collect();
    assert_eq!(order, [Group::CanWait]);
}

#[test]
fn the_not_triaged_heading_names_a_reason_all_its_rows_share() {
    let shared = vec![
        not_triaged(
            issue("kind-dev", "p", Severity::Low, 5, 1),
            "no command set",
        ),
        not_triaged(
            issue("kind-dev", "q", Severity::Low, 6, 1),
            "no command set",
        ),
    ];
    let list = open_list(&shared, &Filters::default());
    let group = list.groups.first().expect("one group");
    assert_eq!(group.heading(), "Not triaged, 2 · no command set");
    let mixed = vec![
        not_triaged(
            issue("kind-dev", "p", Severity::Low, 5, 1),
            "no command set",
        ),
        issue("kind-dev", "q", Severity::Low, 6, 1),
    ];
    let list = open_list(&mixed, &Filters::default());
    let group = list.groups.first().expect("one group");
    assert_eq!(group.heading(), "Not triaged, 2");
}

#[test]
fn cleared_and_dismissed_tabs_list_their_issues_and_snoozed_is_on_none() {
    let book = book();
    for (tab, want) in [(Tab::Cleared, "y"), (Tab::Dismissed, "x")] {
        let filters = Filters {
            tab,
            ..Filters::default()
        };
        assert_eq!(subjects(&done_list(&book, &filters)), [want], "{tab:?}");
    }
    let everywhere: usize = Tab::ALL
        .iter()
        .map(|tab| book.iter().filter(|i| tab.holds(&i.state)).count())
        .sum();
    assert_eq!(
        everywhere,
        book.len() - 1,
        "only the snoozed s is on no tab"
    );
}

#[test]
fn the_context_choices_are_the_watched_ones_and_any_with_an_issue() {
    let watched = [ContextId("staging-eu".to_owned())];
    let choices = context_choices(&watched, &book());
    assert_eq!(
        choices,
        [
            ContextId("kind-dev".to_owned()),
            ContextId("staging-eu".to_owned())
        ]
    );
}
