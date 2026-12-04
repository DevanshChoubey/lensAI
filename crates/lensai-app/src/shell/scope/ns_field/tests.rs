use super::list::text_line;
use super::*;
use crate::shell::scope::{begin, standalone};
use crate::theme::Theme;
use egui_kittest::{Harness, kittest::Queryable};
use lensai_core::{
    ContextId, Freshness, NamespacePhase, NamespaceRow, QueryResult, ResultScope, Snapshot,
};

fn names() -> Vec<String> {
    ["checkout", "payments", "payroll"]
        .iter()
        .map(|n| (*n).to_owned())
        .collect()
}

// provenance: derived from NOTES "Wave 20", N2: the text narrows the namespace list by
// containment, ignoring case; empty text lists all of them in the order given.
#[test]
fn typing_narrows_the_namespaces_by_containment_ignoring_case() {
    let all = names();
    assert_eq!(matching(&all, "").len(), 3);
    assert_eq!(matching(&all, "PAY"), vec!["payments", "payroll"]);
    assert_eq!(matching(&all, "  ments "), vec!["payments"]);
    assert_eq!(matching(&all, "zzz").len(), 0);
}

// provenance: derived from N3 and the engine's scope (one namespace or all): ticking another
// replaces the scope, ticking the one in scope clears it.
#[test]
fn ticking_replaces_the_scope_and_ticking_it_again_clears_it() {
    let one = NamespaceScope::One("payments".to_owned());
    assert_eq!(tick(&NamespaceScope::All, "payments"), one);
    assert_eq!(
        tick(&one, "checkout"),
        NamespaceScope::One("checkout".to_owned())
    );
    assert_eq!(tick(&one, "payments"), NamespaceScope::All);
}

// provenance: derived from N4 (Esc clears the text, then closes the list, then leaves) and N2
// (the list opens by itself while the text matches a namespace).
#[test]
fn the_list_opens_by_itself_only_while_the_text_matches() {
    assert!(list_shows(Open::Auto, true));
    assert!(!list_shows(Open::Auto, false));
    assert!(list_shows(Open::Shown, false));
    assert!(!list_shows(Open::Closed, true));
}

// provenance: rule A1 (never a wrong number): a count is shown when the rows hold the namespace,
// and 0 only when the rows cover every namespace; otherwise nothing.
#[test]
fn a_pod_count_is_known_only_when_the_rows_say_it() {
    let rows = vec![("payments".to_owned(), 5)];
    assert_eq!(count_for(&(0, false, rows.clone()), "payments"), Some(5));
    assert_eq!(count_for(&(0, false, rows.clone()), "checkout"), None);
    assert_eq!(count_for(&(0, true, rows), "checkout"), Some(0));
}

// provenance: copy from design/mock/index.html (`w20Menu`, the `.filt` line).
#[test]
fn the_text_line_says_it_hides_rows_and_does_not_change_the_watch() {
    let info = Info {
        noun: "pods",
        shown: 5,
        total: 15,
        by_namespace: true,
        hint: "Filter by name or namespace",
        to_rows: false,
    };
    assert_eq!(
        text_line(&info, "pay"),
        "Rows whose name or namespace contains \u{201c}pay\u{201d} are shown: 5 of 15 pods. \
         This hides rows; it does not change what lensAI watches."
    );
}

struct Fixture {
    scope: NamespaceScope,
    namespaces: QueryResult<Vec<NamespaceRow>>,
    picks: Vec<NamespaceScope>,
    text: String,
    with_filter: bool,
}

fn fixture(scope: NamespaceScope, with_filter: bool) -> Fixture {
    let rows = names()
        .into_iter()
        .map(|name| NamespaceRow {
            name,
            phase: NamespacePhase::Active,
            created: None,
        })
        .collect();
    Fixture {
        scope,
        namespaces: QueryResult::Value(Snapshot {
            value: rows,
            freshness: Freshness::Live,
            scope: ResultScope::Complete,
        }),
        picks: Vec::new(),
        text: String::new(),
        with_filter,
    }
}

fn harness(f: Fixture) -> Harness<'static, Fixture> {
    // Wide: under 1240 px the resting field is its token only (Y3).
    let wide = Harness::builder().with_size(egui::vec2(1300.0, 600.0));
    wide.build_ui_state(
        |ui, st: &mut Fixture| {
            let theme = Theme::light();
            let pass = ui.ctx().cumulative_pass_nr();
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    Id::new(COUNTS),
                    (
                        pass,
                        true,
                        vec![("payments".to_owned(), 5usize), ("payroll".to_owned(), 1)],
                    ),
                );
            });
            let context = ContextId("staging-eu".to_owned());
            let picked = begin(ui.ctx(), &context, &st.scope, Some(&st.namespaces));
            if let Some(scope) = picked {
                st.picks.push(scope.clone());
                st.scope = scope;
            }
            if st.with_filter {
                let spec = crate::shell::FilterSpec {
                    noun: "pods",
                    shown: 3,
                    total: 15,
                    by_namespace: true,
                    hint: None,
                    to_rows: false,
                };
                crate::shell::list_filter::show(
                    ui,
                    &theme,
                    None,
                    (Id::new("test-filter"), &mut st.text),
                    &spec,
                );
            } else {
                let free = ui.available_rect_before_wrap();
                standalone(ui, &theme, free);
            }
            crate::shell::list_filter::forget_focus(ui.ctx());
        },
        f,
    )
}

fn labelled(h: &Harness<'_, Fixture>, label: &str) -> usize {
    h.query_all_by_label(label).count()
}

// provenance: NOTES Wave 20, N1 and N5: with no namespace in scope the field reads "All
// namespaces"; a screen with no list filter gets the same field with "Pick namespaces".
#[test]
fn a_screen_without_a_list_filter_gets_the_field_with_its_scope_token() {
    let mut h = harness(fixture(NamespaceScope::All, false));
    h.run();
    h.get_by_label("Namespace scope: All namespaces");
    h.get_by_label("Filter the namespace list");
    assert_eq!(labelled(&h, "Namespace scope: All namespaces"), 1);
}

// provenance: N3: ticking scopes at once (no Apply), the list closes and the text clears.
#[test]
fn ticking_a_namespace_scopes_at_once() {
    let mut h = harness(fixture(NamespaceScope::All, false));
    h.run();
    h.get_by_label("Namespace scope: All namespaces").click();
    h.run();
    h.get_by_label("Namespace scope");
    h.get_by_label("payments").click();
    h.run();
    assert_eq!(
        h.state().picks,
        vec![NamespaceScope::One("payments".to_owned())]
    );
    h.get_by_label("Namespace scope: payments");
    assert_eq!(labelled(&h, "checkout"), 0, "the list closed");
}

// provenance: N2 and N3: typing text that matches namespaces lists them, and Enter scopes to
// the first match.
#[test]
fn typing_lists_matching_namespaces_and_enter_scopes_to_the_first() {
    let mut h = harness(fixture(NamespaceScope::All, false));
    h.run();
    h.get_by_label("Filter the namespace list").click();
    h.run();
    h.get_by_label("Filter the namespace list").type_text("pay");
    h.run();
    assert_eq!(
        h.get_by_label("Filter the namespace list")
            .value()
            .as_deref(),
        Some("pay")
    );
    h.get_by_label("payments");
    h.get_by_label("payroll");
    assert_eq!(labelled(&h, "checkout"), 0, "narrowed by the text");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(
        h.state().picks,
        vec![NamespaceScope::One("payments".to_owned())]
    );
    assert_eq!(h.state().picks.len(), 1);
}

// provenance: N1 (each token has its own x) and N4 (Backspace in an empty field removes the last
// token).
#[test]
fn the_x_and_backspace_in_an_empty_field_clear_the_scope() {
    let mut h = harness(fixture(NamespaceScope::One("payments".to_owned()), false));
    h.run();
    h.get_by_label("Remove payments from the scope").click();
    h.run();
    assert_eq!(h.state().picks, vec![NamespaceScope::All]);
    h.state_mut().picks.clear();
    h.state_mut().scope = NamespaceScope::One("checkout".to_owned());
    h.run();
    h.get_by_label("Filter the namespace list").click();
    h.run();
    h.key_press(egui::Key::Backspace);
    h.run();
    assert_eq!(h.state().picks, vec![NamespaceScope::All]);
}

// provenance: N4: Esc clears the text, then closes the list, then leaves the field.
#[test]
fn escape_clears_the_text_then_closes_the_list_then_leaves() {
    let mut h = harness(fixture(NamespaceScope::All, false));
    h.run();
    h.get_by_label("Namespaces (N)").click();
    h.run();
    h.get_by_label("Filter the namespace list").click();
    h.run();
    h.get_by_label("Filter the namespace list").type_text("pay");
    h.run();
    assert_eq!(labelled(&h, "payments"), 1);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(
        h.get_by_label("Filter the namespace list")
            .value()
            .as_deref(),
        Some("")
    );
    assert_eq!(
        labelled(&h, "checkout"),
        1,
        "the list stays open, listing all"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(
        labelled(&h, "checkout"),
        0,
        "the second Esc closed the list"
    );
}

// provenance: N1 and N2 on a list screen: one field, named for the rows; typing shows what the
// text does (it hides rows) and the namespaces it matches with their pod counts.
#[test]
fn on_a_list_screen_it_is_one_field_and_says_the_text_only_hides_rows() {
    let mut h = harness(fixture(NamespaceScope::All, true));
    h.run();
    h.run();
    assert_eq!(
        labelled(&h, "Namespace scope: All namespaces"),
        1,
        "one token"
    );
    assert_eq!(labelled(&h, "Filter pods"), 1, "one text field");
    assert_eq!(labelled(&h, "Filter the namespace list"), 0);
    h.get_by_label("Filter pods").click();
    h.run();
    h.get_by_label("Filter pods").type_text("pay");
    h.run();
    h.get_by_label_contains("This hides rows; it does not change what lensAI watches.");
    h.get_by_label("payments");
    h.get_by_label("payroll");
    h.get_by_label("3 of 15");
}

// provenance: derived from the engine's scope (`NamespaceScope::All | One`): the list rows are a
// single-choice mark (a radio), not a checkbox, and the choice in scope is the selected one.
// Picking another namespace replaces the first, visibly. Several at once are a pending owner
// decision (the mock draws checkboxes), so none is offered.
#[test]
fn the_namespace_rows_are_single_choice_and_picking_another_replaces_the_scope() {
    use egui_kittest::kittest::NodeT;
    let mut h = harness(fixture(NamespaceScope::One("payments".to_owned()), false));
    h.run_steps(2);
    h.get_by_label("Namespace scope: payments").click();
    h.run_steps(3);
    for name in ["checkout", "payments", "payroll"] {
        let node = h.get_by_label(name);
        assert_eq!(
            node.accesskit_node().role(),
            egui::accesskit::Role::RadioButton,
            "{name}"
        );
    }
    assert_eq!(
        h.get_by_label("payments").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    assert_ne!(
        h.get_by_label("checkout").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    h.get_by_label("checkout").click();
    h.run_steps(3);
    assert_eq!(
        h.state().scope,
        NamespaceScope::One("checkout".to_owned()),
        "the second pick replaced the first"
    );
}
