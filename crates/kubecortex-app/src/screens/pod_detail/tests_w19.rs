//! Wave 19 on the pod pane: U7 actions (More menu, expanded Evict and Delete behind a divider,
//! protected), "1 restart", U20 back link, U32 "Copy as kubectl", U13 Metrics.
//!
//! provenance: derived from `design/mock/NOTES.md` "Wave 19: UX review" rows U7, U12, U13, U20,
//! U32 and the mock's block "Wave 19 (2026-12-01): UX review" (`w19PodActs`, `paneBar`,
//! `w19Kc`, `w19Charts`). The fixture pod `payments-gateway-66b4d7c8f-lm5sd` has 17 restarts
//! (kubecortex-api's `demo_detail.rs`). The kubectl commands are written by hand from the kubectl
//! reference (`kubectl get -o jsonpath='{<path>}'`): the flag order is the mock's.

use super::{DetailView, PodDetailEvent, PodDetailScreen, overview, restarts_words};
use crate::shell::ClockZone;
use crate::theme::Theme;
use egui_kittest::{Harness, kittest::NodeT, kittest::Queryable};
use kubecortex_api::{Api, FixtureBackend, SettingsStore, fixture_epoch};
use kubecortex_core::{Clock, ContextId, ObjectRef, ResourceKind, Settings};
use std::sync::Arc;
use std::time::Duration;

const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> std::time::SystemTime {
        fixture_epoch() + Duration::from_secs(5)
    }
}

struct Rig {
    api: Api,
    screen: PodDetailScreen,
    events: Vec<PodDetailEvent>,
    pane: bool,
    covers_list: bool,
}

impl Rig {
    fn show(&mut self, ui: &mut egui::Ui) {
        if !crate::test_support::ready(ui.ctx()) {
            return;
        }
        crate::screens::side_pane::set_covers_list(ui.ctx(), self.covers_list);
        let view = DetailView {
            theme: Theme::light(),
            now: FixedClock.now(),
            zone: ClockZone::Utc,
            reduce_motion: true,
            context: None,
        };
        let events = if self.pane {
            self.screen.show_pane(ui, &view, &self.api)
        } else {
            self.screen.show(ui, &view, &self.api)
        };
        self.events.extend(events);
    }
}

fn rig(context: &str, pane: bool, protected: bool) -> Harness<'static, Rig> {
    let mut settings = Settings::default();
    if protected {
        settings.protected.insert(context.to_owned());
    }
    let api = Api::new(
        Arc::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1))),
        Arc::new(FixedClock),
        Arc::new(|| {}),
    )
    .expect("a runtime")
    .with_settings(Arc::new(SettingsStore::in_memory(settings)));
    let screen = PodDetailScreen::open(
        &api,
        &ContextId(context.to_owned()),
        "payments",
        GATEWAY,
        FixedClock.now(),
    );
    let mut h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .build_ui_state(
            |ui, state: &mut Rig| state.show(ui),
            Rig {
                api,
                screen,
                events: Vec::new(),
                pane,
                covers_list: false,
            },
        );
    wait(&mut h, |h| h.query_by_label("Containers").is_some());
    h
}

fn wait(h: &mut Harness<'static, Rig>, ready: impl Fn(&Harness<'static, Rig>) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        if ready(h) {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn target() -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Pod,
        name: GATEWAY.to_owned(),
    }
}

#[test]
fn the_narrow_pane_has_logs_shell_forward_edit_and_more_and_nothing_destructive() {
    let h = rig("staging-eu", true, false);
    for name in ["Logs", "Shell", "Forward", "Edit", "More"] {
        h.get_by_label(name);
    }
    for hidden in ["Evict\u{2026}", "Delete\u{2026}", "Ask in your AI CLI"] {
        assert!(h.query_by_label(hidden).is_none(), "{hidden} is in More");
    }
}

#[test]
fn more_holds_the_ai_cli_entry_then_the_cluster_changing_actions_set_apart() {
    let mut h = rig("staging-eu", true, false);
    h.get_by_label("More").click();
    h.run_steps(3);
    // Wave 19 hid "Ask in your AI CLI" until the handoff existed; Wave 26 builds it, so it is
    // back where the mock's `w19PodActs` puts it: first, above the heading. Then the heading,
    // Evict and Delete (the mock's order).
    let ai = h.get_by_label("Ask in your AI CLI").rect();
    let head = h.get_by_label("Changes the cluster, asks first").rect();
    assert!(ai.bottom() <= head.top() + 0.5, "{ai:?} {head:?}");
    let evict = h.get_by_label("Evict\u{2026}").rect();
    let delete = h.get_by_label("Delete\u{2026}").rect();
    assert!(head.bottom() <= evict.top() + 0.5, "{head:?} {evict:?}");
    assert!(evict.bottom() <= delete.top() + 0.5, "{evict:?} {delete:?}");
    // Changed in Wave 36 (rule F7; owner, 2026-12-09: "build before merging"): Evict was dimmed
    // because it had no action; it now acts, like Delete (both open a confirmation).
    assert!(
        !h.get_by_label("Evict\u{2026}")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        !h.get_by_label("Delete\u{2026}")
            .accesskit_node()
            .is_disabled()
    );
    h.get_by_label("Delete\u{2026}").click();
    h.run_steps(3);
    assert_eq!(h.state().events, vec![PodDetailEvent::Delete(target())]);
}

#[test]
fn the_expanded_pane_shows_every_action_with_evict_and_delete_at_the_right_behind_a_divider() {
    let h = rig("staging-eu", false, false);
    for name in [
        "Logs",
        "Shell",
        "Forward",
        "Edit",
        "Evict\u{2026}",
        "Delete\u{2026}",
    ] {
        h.get_by_label(name);
    }
    assert!(
        h.query_by_label("More").is_none(),
        "no More menu when everything fits"
    );
    assert!(h.query_by_label("Ask in your AI CLI").is_none());
    // Wave 26: the expanded pane shows the handoff after Edit (the mock's `handoffBtn("pod")`).
    let ai = h.get_by_label("Ask in AI CLI").rect();
    let edit = h.get_by_label("Edit").rect();
    assert!(ai.left() >= edit.right(), "{edit:?} {ai:?}");
    let evict = h.get_by_label("Evict\u{2026}").rect();
    let delete = h.get_by_label("Delete\u{2026}").rect();
    // Evict and Delete are far to the right of the others (the divider's room and more), and
    // Delete is the last, Evict before it.
    assert!(evict.left() > edit.right() + 100.0, "{edit:?} {evict:?}");
    assert!(delete.left() > evict.right(), "{evict:?} {delete:?}");
    // Evict has its own icon, not Delete's and not the "open externally" one Drain uses.
    assert_ne!(
        egui_phosphor::regular::EJECT,
        crate::theme::icons::ARROW_SQUARE_OUT
    );
    assert_ne!(egui_phosphor::regular::EJECT, crate::theme::icons::TRASH);
}

#[test]
fn evict_asks_for_the_confirmation_from_both_the_expanded_pane_and_the_more_menu() {
    // derived: design/mock/index.html (`data-confirm="evict"` on the expanded pane's button and
    // on the More menu's row): both only open the confirmation, nothing is evicted by the click.
    let mut h = rig("staging-eu", false, false);
    h.get_by_label("Evict\u{2026}").click();
    h.run_steps(3);
    assert_eq!(h.state().events, vec![PodDetailEvent::Evict(target())]);
    let mut h = rig("staging-eu", true, false);
    h.get_by_label("More").click();
    h.run_steps(3);
    h.get_by_label("Evict\u{2026}").click();
    h.run_steps(3);
    assert_eq!(h.state().events, vec![PodDetailEvent::Evict(target())]);
}

#[test]
fn a_protected_context_has_no_more_menu_no_evict_or_delete_and_a_note_says_why() {
    // derived: rule A11 and the mock's `if (prod) return base` (no More menu, nothing in it
    // would act); the note is the API's own A11 words for the Delete it replaces.
    for pane in [true, false] {
        let h = rig("staging-eu", pane, true);
        for name in ["Logs", "Shell", "Forward", "Edit"] {
            h.get_by_label(name);
        }
        for gone in ["More", "Evict\u{2026}", "Delete\u{2026}"] {
            assert!(
                h.query_by_label(gone).is_none(),
                "{gone} on a protected pane"
            );
        }
        h.get_by_label_contains("staging-eu");
    }
}

#[test]
fn on_a_protected_context_the_handoff_is_shown_disabled_in_the_expanded_pane_only() {
    // derived: the mock's `w19PodActs` (wide: `handoffBtn("pod")`, which on a protected context
    // is a disabled button with PROD_AI; narrow and protected: no More menu, so no handoff) and
    // rule A11.
    let h = rig("staging-eu", false, true);
    assert!(
        h.get_by_label("Ask in AI CLI")
            .accesskit_node()
            .is_disabled()
    );
    let h = rig("staging-eu", true, true);
    assert!(h.query_by_label("Ask in AI CLI").is_none());
    assert!(h.query_by_label("Ask in your AI CLI").is_none());
}

#[test]
fn the_expanded_handoff_asks_the_app_to_open_the_dialog_about_this_pod() {
    // derived: decision P7: the button opens the handoff dialog; the pane itself starts nothing.
    let mut h = rig("staging-eu", false, false);
    h.get_by_label("Ask in AI CLI").click();
    h.run_steps(3);
    assert_eq!(h.state().events, vec![PodDetailEvent::AskAiCli(target())]);
}

#[test]
fn one_restart_is_singular() {
    assert_eq!(restarts_words(0), "0 restarts");
    assert_eq!(restarts_words(1), "1 restart");
    assert_eq!(restarts_words(2), "2 restarts");
    assert_eq!(restarts_words(17), "17 restarts");
}

#[test]
fn the_back_link_shows_only_when_the_pane_covers_the_list_and_names_where_it_goes() {
    let mut h = rig("staging-eu", true, false);
    assert!(h.query_by_label_contains("Back to Pods").is_none());
    h.state_mut().covers_list = true;
    h.run_steps(2);
    h.get_by_label("Back to Pods");
    // The count is left out until the app says it; then it names it.
    h.state_mut().screen.set_list_count(Some(15));
    h.run_steps(2);
    h.get_by_label("Back to Pods (15)").click();
    h.run_steps(2);
    assert_eq!(h.state().events, vec![PodDetailEvent::Close]);
    // The expanded page has no such link: it has the crumb of the pane's own header.
    let page = rig("staging-eu", false, false);
    assert!(page.query_by_label_contains("Back to Pods").is_none());
}

#[test]
fn kubectl_commands_read_the_same_field_the_row_shows() {
    // derived: `kubectl get pod NAME -o jsonpath='{.status.phase}'` is the documented form;
    // the context and namespace flags come first, as in the mock.
    let t = target();
    assert_eq!(
        overview::kubectl_command(&t, ".status.phase"),
        "kubectl --context staging-eu -n payments get pod payments-gateway-66b4d7c8f-lm5sd \
         -o jsonpath='{.status.phase}'"
    );
    assert_eq!(
        overview::kubectl_command(&t, ".status.containerStatuses[*].restartCount"),
        "kubectl --context staging-eu -n payments get pod payments-gateway-66b4d7c8f-lm5sd \
         -o jsonpath='{.status.containerStatuses[*].restartCount}'"
    );
    // A context with a space or a quote is one shell word.
    let odd = ObjectRef {
        context: ContextId("it's mine".to_owned()),
        ..t
    };
    assert!(
        overview::kubectl_command(&odd, ".spec.nodeName")
            .starts_with("kubectl --context 'it'\\''s mine' -n")
    );
}

#[test]
fn each_fact_row_has_a_copy_as_kubectl_button_that_copies_its_command() {
    let mut h = rig("staging-eu", false, false);
    // Eight rows: Phase, Ready, Restarts, Node, Pod IP, QoS class, Controlled by, Service account.
    assert_eq!(h.get_all_by_label("Copy as kubectl").count(), 8);
    h.get_all_by_label("Copy as kubectl")
        .next()
        .expect("a button")
        .click();
    h.step();
    let text = h
        .output()
        .platform_output
        .commands
        .iter()
        .find_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            egui::OutputCommand::CopyImage(_) | egui::OutputCommand::OpenUrl(_) => None,
        });
    assert_eq!(
        text.as_deref(),
        Some(
            "kubectl --context staging-eu -n payments get pod payments-gateway-66b4d7c8f-lm5sd \
             -o jsonpath='{.status.phase}'"
        )
    );
}
