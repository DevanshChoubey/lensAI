//! "Open issue" on a Problems row, through the whole app over the demo fixtures (Wave 34 after
//! Wave 37).
//!
//! provenance: derived: docs/plans/wave-34.md and the mock (`design/mock/index.html`, the Problems
//! table: "Open issue" before the row's AI CLI button; `design/mock/NOTES.md` nav table, row
//! "Issue": "'Open issue' on a Problems or pod notice" opens the issue page; Esc goes back to the
//! SRE agent's list with the issue in the pane, as slice A's tests describe). The mock's button
//! always opens one fixed issue; the app draws it only where the engine has an open issue citing
//! the row's object (`Api::sre_issue_for`), and nowhere else (rule F7: no dead button).
//!
//! The rows are the engine's answer over the demo cluster; which objects they name is read from
//! that answer (an input here, not an expected value). The issues are scripted (fictional, rule
//! E7): each cites one row's object by hand, so a hand count gives the number of buttons.

use crate::app::tests::{TestClock, harness_over, has_label, wait_until};
use crate::app::tests_support::{running, shown};
use crate::app::tests_w26::Dir;
use crate::app::*;
use crate::screens::sre::fixture::issue;
use egui_kittest::kittest::Queryable;
use kubecortex_api::sre::{IssueBook, TriageService};
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::sre::{GroupKind, Issue, IssueId, IssueState, Severity};
use kubecortex_core::{ObjectRef, QueryResult, Settings};
use std::collections::BTreeMap;

type H = egui_kittest::Harness<'static, App>;

/// The app over the demo, with in-memory settings, a triage service that finds no command (fixed
/// `PATH`) and the SRE agent on, on the Problems screen of the second context once the grouped rows are drawn.
fn on_problems(dir: &Dir) -> H {
    let scratch = dir.bin().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let triage = TriageService::new(
        Vec::new(),
        Some(std::ffi::OsString::from(
            "/nonexistent/kubecortex-w34-problems",
        )),
        scratch,
    );
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        sre_triage: Some(Arc::new(triage)),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1600.0, 1200.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    // The agent is on: while it is off its screen shows no issue, so no row offers one.
    running(&mut h).api.sre_set_on(true);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the context live", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Problems")
        .next()
        .expect("a Problems entry in the sidebar")
        .click();
    wait_until(&mut h, "the grouped rows", |h| has_label(h, "By cause"));
    h
}

/// The objects that are each on exactly one row of the engine's grouped view, in order.
fn single_row_objects(h: &mut H) -> Vec<ObjectRef> {
    let Some((_, Some(QueryResult::Value(snapshot)))) = &running(h).problem_view.view else {
        panic!("the grouped view has a value");
    };
    let view = &snapshot.value;
    let mut rows: BTreeMap<ObjectRef, usize> = BTreeMap::new();
    let mut order = Vec::new();
    for object in view
        .causes
        .iter()
        .flat_map(|c| c.members.iter())
        .filter_map(|m| view.object(*m))
    {
        let n = rows.entry(object.clone()).or_insert(0);
        if *n == 0 {
            order.push(object.clone());
        }
        *n += 1;
    }
    order.into_iter().filter(|o| rows[o] == 1).collect()
}

/// A scripted issue `subject` whose one finding is about `object`, in `state`.
fn citing(subject: &str, object: &ObjectRef, state: IssueState) -> Issue {
    let mut i = issue(&object.context.0, subject, Severity::High, 60, 1);
    i.findings[0].object = object.clone();
    i.findings[0].namespace.clone_from(&object.namespace);
    i.namespace.clone_from(&object.namespace);
    i.state = state;
    i
}

fn put(h: &mut H, issues: Vec<Issue>) {
    running(h)
        .api
        .with_sre_issues(|b| *b = IssueBook::from_parts(issues, Vec::new()));
}

/// The label a row draws for `object` ("Kind/name").
fn row_label(object: &ObjectRef) -> String {
    format!("{}/{}", object.kind, object.name)
}

/// Whether `a` and `b` share some height (lie on one row).
fn same_row(a: egui::Rect, b: egui::Rect) -> bool {
    a.top() <= b.bottom() && b.top() <= a.bottom()
}

#[test]
fn only_a_row_an_open_issue_cites_has_open_issue_and_it_opens_that_issue() {
    let dir = Dir::new("w34-problems-open");
    let mut h = on_problems(&dir);
    let objects = single_row_objects(&mut h);
    assert!(
        objects.len() >= 2,
        "the demo's grouped view has two objects on one row each"
    );
    let (cited, other) = (&objects[0], &objects[1]);
    put(&mut h, vec![citing("alpha", cited, IssueState::Open)]);
    wait_until(&mut h, "the button", |h| has_label(h, "Open issue"));
    // Hand count: one open issue citing one object that is on one row: one button.
    assert_eq!(h.get_all_by_label("Open issue").count(), 1);
    let button = h.get_by_label("Open issue").rect();
    let row = h.get_by_label(&row_label(cited)).rect();
    assert!(same_row(button, row), "the button is on the cited row");
    let other_row = h.get_by_label(&row_label(other)).rect();
    assert!(!same_row(button, other_row), "and not on another row");
    // The mock's order: "Open issue", then "AI CLI".
    let ai = h
        .get_all_by_label_contains("AI CLI")
        .map(|n| n.rect())
        .find(|r| same_row(*r, row))
        .expect("the row's AI CLI button");
    assert!(button.right() <= ai.left(), "Open issue comes first");

    h.get_by_label("Open issue").click();
    let id = IssueId::new(&cited.context, GroupKind::Owner, "alpha");
    wait_until(&mut h, "the issue page", |h| has_label(h, "Summary"));
    assert_eq!(running(&mut h).shell.current(), NavItem::SreAgent);
    assert!(running(&mut h).screens.sre_expanded(), "shown as the page");
    assert_eq!(running(&mut h).screens.sre_open_issue(), Some(id));
    // Esc goes back to the list, the issue beside it in the pane.
    h.key_press(egui::Key::Escape);
    wait_until(&mut h, "the list and pane", |h| has_label(h, "Close issue"));
    assert!(!running(&mut h).screens.sre_expanded());
}

#[test]
fn a_row_with_no_open_issue_has_no_button_even_when_a_dismissed_issue_cites_it() {
    let dir = Dir::new("w34-problems-none");
    let mut h = on_problems(&dir);
    let objects = single_row_objects(&mut h);
    let cited = objects.first().expect("a row");
    let dismissed = IssueState::Dismissed {
        at: crate::screens::sre::fixture::ago(0),
        reason: None,
    };
    // A dismissed issue cites the row; an open one cites a pod on no row.
    let elsewhere = ObjectRef {
        name: "nowhere-0".to_owned(),
        ..cited.clone()
    };
    put(
        &mut h,
        vec![
            citing("bravo", cited, dismissed),
            citing("charlie", &elsewhere, IssueState::Open),
        ],
    );
    wait_until(&mut h, "the cited row", |h| has_label(h, &row_label(cited)));
    assert!(
        running(&mut h).api.sre_issue_for(&elsewhere).is_some(),
        "the open issue is in the book"
    );
    assert!(!shown(&h, "Open issue"), "no row has the button");
    assert!(shown(&h, "AI CLI"), "the rows' other button is drawn");
}

#[test]
fn with_the_agent_off_no_row_offers_an_issue() {
    let dir = Dir::new("w34-problems-off");
    let mut h = on_problems(&dir);
    let objects = single_row_objects(&mut h);
    let cited = objects.first().expect("a row").clone();
    put(&mut h, vec![citing("delta", &cited, IssueState::Open)]);
    wait_until(&mut h, "the button while on", |h| {
        has_label(h, "Open issue")
    });
    // Off: the SRE agent's screen shows the Off state and no issue, so the button would lead
    // nowhere (rule F7).
    running(&mut h).api.sre_set_on(false);
    wait_until(&mut h, "the button gone", |h| !has_label(h, "Open issue"));
    assert!(has_label(&h, &row_label(&cited)), "the row is still drawn");
}

// derived: docs/plans/wave-34.md ("Show N hidden as noise": a Noise issue is kept, only hidden in
// the list): an open issue judged Noise still has a page, so its row's button opens it.
#[test]
fn an_open_issue_judged_noise_still_opens_from_its_row() {
    let dir = Dir::new("w34-problems-noise");
    let mut h = on_problems(&dir);
    let objects = single_row_objects(&mut h);
    let cited = objects.first().expect("a row").clone();
    let noise = crate::screens::sre::fixture::judged(
        citing("echo", &cited, IssueState::Open),
        kubecortex_core::sre::TriageVerdict::Noise,
    );
    put(&mut h, vec![noise]);
    wait_until(&mut h, "the button", |h| has_label(h, "Open issue"));
    h.get_by_label("Open issue").click();
    wait_until(&mut h, "the issue page", |h| has_label(h, "Summary"));
    assert!(running(&mut h).screens.sre_expanded(), "shown as the page");
    assert_eq!(
        running(&mut h).screens.sre_open_issue(),
        Some(IssueId::new(&cited.context, GroupKind::Owner, "echo"))
    );
}
