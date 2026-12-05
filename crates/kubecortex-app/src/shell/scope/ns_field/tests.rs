use super::list::text_line;
use super::*;
use crate::shell::scope::{begin, standalone};
use crate::theme::Theme;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_core::{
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

// provenance: derived from NOTES "Wave 23", Z1: a tick adds a namespace to the ones in scope, a
// tick on one in scope takes only that one out, and with the last one gone it is all namespaces.
// Z7: the eleventh tick does nothing.
#[test]
fn a_tick_adds_a_namespace_and_a_tick_on_one_in_scope_takes_it_out() {
    let one = NamespaceScope::One("payments".to_owned());
    assert_eq!(tick(&NamespaceScope::All, "payments"), one);
    let two = tick(&one, "checkout");
    assert_eq!(two.names(), ["payments", "checkout"]);
    assert_eq!(
        tick(&two, "payments"),
        NamespaceScope::One("checkout".to_owned())
    );
    assert_eq!(tick(&one, "payments"), NamespaceScope::All);
    let ten = (0..10).fold(NamespaceScope::All, |s, n| tick(&s, &format!("ns-{n}")));
    assert_eq!(ten.names().len(), 10);
    assert_eq!(tick(&ten, "ns-10"), ten);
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
         This hides rows; it does not change what KubeCortex AI watches."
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

// provenance: N3 and Wave 23 Z1: ticking scopes at once (no Apply); the list stays for the next.
#[test]
fn ticking_a_namespace_scopes_at_once() {
    let mut h = harness(fixture(NamespaceScope::All, false));
    h.run();
    h.get_by_label("Namespace scope: All namespaces").click();
    h.run();
    h.get_by_label("all 3 in scope");
    h.get_by_label("payments").click();
    h.run();
    assert_eq!(
        h.state().picks,
        vec![NamespaceScope::One("payments".to_owned())]
    );
    h.get_by_label("Namespace scope: payments");
    assert_eq!(labelled(&h, "checkout"), 1, "the list stays open");
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(labelled(&h, "checkout"), 0, "Esc closes it");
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
    h.get_by_label_contains("This hides rows; it does not change what KubeCortex AI watches.");
    h.get_by_label("payments");
    h.get_by_label("payroll");
    h.get_by_label("3 of 15");
}

// provenance: NOTES "Wave 23", Z1 and Z7: the rows are checkboxes; several can be ticked; the
// heading counts them; at ten the others are off and the footer says so.
#[test]
fn the_rows_are_checkboxes_and_several_can_be_ticked() {
    use egui_kittest::kittest::NodeT;
    let mut h = harness(fixture(NamespaceScope::One("payments".to_owned()), false));
    h.run_steps(2);
    h.get_by_label("Namespace scope: payments").click();
    h.run_steps(3);
    let ticked = |h: &Harness<'_, Fixture>, name: &str| {
        let node = h.get_by_label(name);
        let node = node.accesskit_node();
        assert_eq!(node.role(), egui::accesskit::Role::CheckBox, "{name}");
        node.toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!(ticked(&h, "payments"));
    assert!(!ticked(&h, "checkout"));
    h.get_by_label("checkout").click();
    h.run_steps(4);
    assert_eq!(h.state().scope.names(), ["payments", "checkout"]);
    h.get_by_label("2 of 3 in scope");
}

fn several(names: &[&str]) -> NamespaceScope {
    let names = names.iter().map(|n| (*n).to_owned()).collect();
    NamespaceScope::of(names).expect("a valid scope")
}

// provenance: NOTES "Wave 23", Z1 and N4: the x removes its own namespace; Backspace in an empty
// field removes the last one; Enter adds the first match to the ones in scope.
#[test]
fn the_x_backspace_and_enter_change_one_namespace_of_several() {
    let all = ["checkout", "payments", "payroll"];
    let mut h = harness(fixture(several(&all), false));
    h.run();
    h.get_by_label("And payments, payroll");
    h.get_by_label("Remove checkout from the scope").click();
    h.run();
    assert_eq!(h.state().scope, several(&["payments", "payroll"]));
    h.get_by_label("Filter the namespace list").click();
    h.run();
    h.key_press(egui::Key::Backspace);
    h.run();
    assert_eq!(h.state().scope, several(&["payments"]));
    h.get_by_label("Filter the namespace list").type_text("pay");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(
        h.state().scope,
        several(&["payments"]),
        "the first match is in scope already, and Enter never removes"
    );
    h.get_by_label("Filter the namespace list")
        .type_text("check");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().scope, several(&["payments", "checkout"]));
}

// provenance: NOTES "Wave 23", Z7 and the mock's footer: at ten the other boxes are off.
#[test]
fn at_ten_the_other_namespaces_are_off_and_the_list_points_to_all() {
    use egui_kittest::kittest::NodeT;
    let ten: Vec<String> = (0..9).map(|n| format!("team-{n}")).collect();
    let mut ten: Vec<&str> = ten.iter().map(String::as_str).collect();
    ten.push("payments");
    let full = several(&ten);
    let mut h = harness(fixture(full.clone(), false));
    h.run();
    h.get_by_label("Namespaces (N)").click();
    h.run();
    h.get_by_label("10 at most. For more, use All namespaces");
    assert!(h.get_by_label("checkout").accesskit_node().is_disabled());
    assert!(!h.get_by_label("payments").accesskit_node().is_disabled());
    h.get_by_label("checkout").click();
    h.run();
    assert_eq!(h.state().scope, full);
    h.get_by_label("All namespaces").click();
    h.run();
    assert_eq!(h.state().scope, NamespaceScope::All);
    assert_eq!(labelled(&h, "checkout"), 0, "the choice is made");
}
