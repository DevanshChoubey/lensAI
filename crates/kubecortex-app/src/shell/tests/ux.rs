//! The UX recheck's context issues (UXR-C1 to C4 in `docs/plans/ux-recheck.md`), over the mock's
//! long context set (`LONG_CTX` in `design/mock/index.html`). The ARNs use AWS's documentation
//! account ids (111122223333, 444455556666), never a real account (rule E7).

use super::*;

/// The mock's eight long contexts, in its order (`LONG_CTX`).
pub(super) const LONG: [&str; 8] = [
    "arn:aws:eks:eu-west-1:111122223333:cluster/payments",
    "arn:aws:eks:us-east-1:111122223333:cluster/payments",
    "arn:aws:eks:eu-west-1:111122223333:cluster/orders",
    "arn:aws:eks:eu-west-1:444455556666:cluster/orders",
    "arn:aws:eks:us-east-1:444455556666:cluster/data-platform-prod",
    "arn:aws:eks:us-east-1:444455556666:cluster/data-platform-dev",
    "gke_example-data_europe-west4_analytics",
    "team-a-shared-services-admin@corp-k8s-07.example.internal",
];

/// The unrecognised name the mock opens with `ctxcur=7`.
const UNPARSED: &str = "team-a-shared-services-admin@corp-k8s-07.example.internal";

/// The mock's four demo contexts followed by its long set, as the app builds them.
pub(super) fn long_contexts() -> Vec<ContextView> {
    let mut infos: Vec<ContextInfo> = ["kind-dev", "staging-eu", "prod-payments", "edge-lab"]
        .iter()
        .map(|n| info(n, "https://10.4.0.1:6443"))
        .collect();
    infos.extend(LONG.iter().map(|n| info(n, "https://api.example.com:6443")));
    crate::shell::context_views_of(&infos, |_| (false, RailStatus::not_opened()))
}

fn long_fixture(current: &str) -> Fixture {
    let mut f = Fixture::new();
    f.contexts = long_contexts();
    f.current = Some(ContextId(current.to_owned()));
    f
}

// derived: UXR-C1: the card names the context by its display name, never cut without a tooltip,
// with a middle ellipsis for a name `ContextDisplay` does not recognise. The drawn form must keep
// both ends ("team-a-…internal") and stay inside the 232 px sidebar. Wave 28 removed the 72 px
// rail before it (the bound was 72 + 232 = 304); it is now kittest's 8 px margin + 232 = 240.
#[test]
fn the_sidebar_card_cuts_a_long_name_in_the_middle_and_stays_in_the_card() {
    let h = harness(long_fixture(UNPARSED));
    // The card's name is the first label that starts like the name and was cut.
    let node = h
        .query_all_by_label_contains("team-a")
        .filter(|n| n.rect().left() < 240.0)
        .find(|n| {
            n.accesskit_node()
                .value()
                .is_some_and(|v| v.contains('\u{2026}'))
        })
        .expect("a cut name");
    let shown = node.accesskit_node().value().unwrap_or_default();
    assert!(shown.contains('\u{2026}'), "{shown}");
    assert!(shown.starts_with("team-a"), "{shown}");
    assert!(shown.ends_with("internal"), "{shown}");
    assert!(node.rect().right() <= 240.0, "{:?}", node.rect());
}

// derived: Wave 20 N7 (approved mock): the context chip by the field is gone, so the cut name it
// drew (`mid(c.name, 32)`: head 16, tail 15) is not on the page; the context's tab group names it.
#[test]
fn the_context_is_named_by_its_tab_group_and_not_by_a_chip() {
    let h = harness(long_fixture(UNPARSED));
    assert!(
        h.query_by_label("team-a-shared-se\u{2026}xample.internal")
            .is_none()
    );
    h.get_by_label_contains(&format!("Cluster {UNPARSED}, "));
}

// derived: UXR-C1: an EKS ARN shows its cluster name ("payments"), never the ARN, on the card and
// on its tab group (N7: the chip is gone); the ARN is kept for the tooltip.
#[test]
fn an_arn_context_is_named_by_its_cluster_on_the_card_and_tab_group() {
    let h = harness(long_fixture(LONG[0]));
    assert!(h.query_all_by_label(LONG[0]).next().is_none());
    assert!(h.query_all_by_label("payments").count() >= 1);
    h.get_by_label_contains("Cluster payments, ");
}

// derived: UXR-C2 and the mock's `LONG_CTX` (`rail`, `ini`): the rail draws the label kubecortex-core
// assigned, so the two "payments" clusters read "pay·euw1" and "pay·use1", with PE and PU.
#[test]
fn rail_tiles_carry_labels_that_tell_contexts_apart() {
    let views = long_contexts();
    let got: Vec<(&str, &str)> = views
        .iter()
        .map(|v| (v.rail.as_str(), v.short.as_str()))
        .collect();
    assert_eq!(got[1], ("staging", "SE"));
    assert_eq!(got[4], ("pay\u{b7}euw1", "PE"));
    assert_eq!(got[5], ("pay\u{b7}use1", "PU"));
    assert_eq!(got[11], ("team", "TA"));
    for (i, a) in got.iter().enumerate() {
        for b in got.iter().skip(i + 1) {
            assert_ne!(a, b);
        }
    }
}

// derived: UXR-C4: with a dozen contexts the tiles scroll between Home and the bottom group, which
// stays on screen, and the current context is scrolled into view. The window is 700 px high.
// Changed in Wave 28 (was `the_rail_scrolls_its_tiles_keeps_settings_and_shows_the_current_one`):
// derived: Wave 28 mock, owner approved 2026-12-06: the rail and its tiles are gone; Settings sits
// in the sidebar's foot, pinned to the bottom (`.nav-foot{position:sticky;bottom:0}`), so it stays
// on screen with a dozen contexts, and the current context is the one the card names.
#[test]
fn a_dozen_contexts_keep_settings_on_screen_and_the_card_names_the_current_one() {
    let mut h = harness(long_fixture(UNPARSED));
    h.run_steps(3);
    let settings = h.get_by_label("Settings").rect();
    assert!(settings.bottom() <= 700.0, "{settings:?}");
    let card = h.get_by_label("Switch context (C)").rect();
    assert!(
        card.top() >= 0.0 && card.bottom() <= settings.top(),
        "{card:?}"
    );
    assert!(
        h.query_all_by_label_contains("team-a")
            .any(|n| card.contains_rect(n.rect())),
        "the card names the current context"
    );
}

// derived: UXR-C3 and the mock's `ctxsw` menu: clicking the card opens "Switch context", whose rows
// carry the full kubeconfig name cut by `mid(c.full, 46)`: head ceil(45/2) = 23, tail 22, so
// "arn:aws:eks:eu-west-1:1" + "…" + "23333:cluster/payments".
#[test]
fn clicking_the_card_opens_the_switcher_with_the_full_names_cut() {
    let mut h = harness(long_fixture(LONG[0]));
    h.get_by_label("Switch context (C)").click();
    h.run();
    h.get_by_label("Switch context");
    h.get_by_label("arn:aws:eks:eu-west-1:1\u{2026}23333:cluster/payments");
    h.get_by_label("arn:aws:eks:us-east-1:1\u{2026}23333:cluster/payments");
    h.get_by_label("Manage connections");
}

// derived: UXR-C3: the search covers the name, where it runs and the full name; "orders" leaves
// the two orders clusters, Enter switches to the first, and the switcher closes.
#[test]
fn searching_the_switcher_and_pressing_enter_switches_to_the_first_match() {
    let mut h = harness(long_fixture(LONG[0]));
    h.get_by_label("Switch context (C)").click();
    h.run();
    // Wave 20: the header has its namespace field too; the switcher's search holds the focus.
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .find(|n| n.accesskit_node().is_focused())
        .expect("the switcher search has the focus")
        .type_text("orders");
    h.run();
    assert_eq!(h.query_all_by_label("Switch to orders").count(), 2);
    assert!(h.query_all_by_label("Switch to payments").next().is_none());
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(
        h.state().events,
        vec![ShellEvent::ContextSelected(ContextId(LONG[2].to_owned()))]
    );
    assert!(h.query_all_by_label("Switch context").next().is_none());
}

// derived: UXR-C3: Esc closes the switcher without switching; `open_switcher` (the `C` key) opens
// it again.
#[test]
fn esc_closes_the_switcher_and_open_switcher_reopens_it() {
    let mut h = harness(long_fixture(LONG[0]));
    h.get_by_label("Switch context (C)").click();
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_all_by_label("Switch context").next().is_none());
    assert_eq!(h.state().events, Vec::<ShellEvent>::new());
    crate::shell::open_switcher(&h.ctx);
    h.run();
    h.get_by_label("Switch context");
}

// derived: UXR-F1 and the mock's `tideHtml`: the line always ends in a labelled action. Snapshot:
// "Refresh F5" ("Read this list again (F5)"); stale: "Reconnect now"; disconnected: "Reconnect";
// live: none.
#[test]
fn the_freshness_line_ends_in_a_labelled_action_per_state() {
    let later = t0() + Duration::from_mins(4);
    let snapshot = Some(value(
        Freshness::Snapshot { at: t0() },
        ResultScope::Complete,
    ));
    line_harness(snapshot, None, later).get_by_label("Refresh (F5)");
    let stale = Some(value(
        Freshness::Stale { since: t0() },
        ResultScope::Complete,
    ));
    line_harness(stale, None, later).get_by_label("Reconnect now");
    let down = QueryResult::Error(QueryError {
        kind: QueryErrorKind::ConnectionFailed,
        target: Target {
            context: ContextId("edge-lab".to_owned()),
            namespace: None,
            kind: "Pod".to_owned(),
            name: None,
        },
        message: "connection refused".to_owned(),
    });
    line_harness(Some(down), None, later).get_by_label("Reconnect");
    let live = Some(value(Freshness::Live, ResultScope::Complete));
    let h = line_harness(live, None, later);
    assert!(h.query_by_label("Reconnect").is_none());
    assert!(h.query_by_label("Refresh (F5)").is_none());
}

// derived: UXR-F1: the button asks the app for a refresh, which it takes once.
#[test]
fn clicking_the_lines_action_asks_the_app_to_refresh_once() {
    let later = t0() + Duration::from_mins(4);
    let snapshot = Some(value(
        Freshness::Snapshot { at: t0() },
        ResultScope::Complete,
    ));
    let mut h = line_harness(snapshot, None, later);
    assert!(!crate::shell::take_refresh_request(&h.ctx));
    h.get_by_label("Refresh (F5)").click();
    h.run();
    assert!(crate::shell::take_refresh_request(&h.ctx));
    assert!(!crate::shell::take_refresh_request(&h.ctx));
}
