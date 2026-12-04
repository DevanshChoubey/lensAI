//! Wave 19 (U22, U26): the pane is "This context", picked with the app's own dropdown, and the
//! Metrics source help follows the selected segment; External URL carries a "later" tag.
//!
//! provenance: derived from design/mock/NOTES.md "Wave 19: UX review (2026-12-01)" rows U22 and
//! U26 and the block "U22, U26: Settings > This context" in design/mock/index.html (the exact
//! words, read 2026-12-01). Contexts and the Service are fictional (rule E7).

use super::tests::{data, disabled, open, shown};
use super::{Action, Change, ContextMetrics, Pane};
use egui_kittest::kittest::Queryable;
use lensai_core::{ContextId, MetricsSource, MetricsSourceView, MetricsTransport};

fn two_contexts(first: MetricsSource) -> super::tests::H {
    let mut data = data();
    data.metrics = vec![
        ContextMetrics {
            id: ContextId("staging-eu".to_owned()),
            name: "staging-eu".to_owned(),
            view: MetricsSourceView::unchecked(first),
        },
        ContextMetrics {
            id: ContextId("prod-payments".to_owned()),
            name: "prod-payments".to_owned(),
            view: MetricsSourceView::unchecked(MetricsSource::Off),
        },
    ];
    open(Pane::Context, data)
}

#[test]
fn the_pane_is_named_this_context() {
    assert_eq!(Pane::Context.title(), "This context");
    let h = two_contexts(MetricsSource::Auto);
    assert!(shown(
        &h,
        "The settings on this page apply to the context picked here only."
    ));
}

#[test]
fn the_context_is_picked_with_the_apps_own_dropdown() {
    let mut h = two_contexts(MetricsSource::Auto);
    // The dropdown button names the current context; the other one is not listed until it opens.
    h.get_by_label("Context: staging-eu").click();
    h.run_steps(3);
    h.get_by_label("prod-payments").click();
    h.run_steps(3);
    // The pane now shows prod-payments, whose setting is Off.
    h.get_by_label("Context: prod-payments");
    assert!(shown(
        &h,
        "Off: no Prometheus is looked for or queried on prod-payments."
    ));
}

#[test]
fn the_help_under_metrics_source_follows_the_selected_segment() {
    let h = two_contexts(MetricsSource::Auto);
    assert!(shown(
        &h,
        "Auto: lensAI looks for a Prometheus Service in staging-eu and asks you to confirm it before any chart is drawn."
    ));
    assert!(!shown(&h, "Off: no Prometheus"));

    let h = two_contexts(MetricsSource::InCluster {
        namespace: "monitoring".to_owned(),
        service: "kube-prom-prometheus".to_owned(),
        port: 9090,
        transport: MetricsTransport::ServiceProxy,
    });
    assert!(shown(
        &h,
        "In-cluster Service: history comes from monitoring/kube-prom-prometheus, the Service you confirmed."
    ));
    assert!(!shown(&h, "Auto: lensAI looks for"));
}

#[test]
fn external_url_carries_a_later_tag_and_a_reason() {
    let h = two_contexts(MetricsSource::Auto);
    assert!(disabled(&h, "External URL"));
    assert!(shown(
        &h,
        "External URL (later): a URL you type for this context (Thanos, Mimir, a hosted Prometheus). The Offline switch will block it."
    ));
}

#[test]
fn compact_rows_28_px_is_a_setting_off_by_default_that_sends_its_change() {
    // provenance: derived from design/mock/NOTES.md U19 and owner decision 6: 28 px rows are the
    // "Compact rows (28 px)" setting, off until the owner chooses it.
    let mut h = open(Pane::Appearance, data());
    assert!(shown(&h, "Compact rows (28 px)"));
    h.get_by_label("Compact rows (28 px)").click();
    h.run_steps(2);
    assert_eq!(
        h.state().actions,
        vec![Action::Set(Change::CompactRows(true))]
    );
}

#[test]
fn compact_rows_shows_on_when_the_setting_is_on_and_a_click_turns_it_off() {
    let mut data = data();
    data.settings.compact_rows = true;
    let mut h = open(Pane::Appearance, data);
    h.get_by_label("Compact rows (28 px)").click();
    h.run_steps(2);
    assert_eq!(
        h.state().actions,
        vec![Action::Set(Change::CompactRows(false))]
    );
}

// Wave 22, Y4. provenance: derived from design/mock/NOTES.md row Y4 and the task: the setting
// "Window buttons: Left (in the rail) / Right (end of the top bar)" sits in Appearance, the
// default is Left on Linux and macOS and Right on Windows, and a choice sends its change.
#[cfg(not(target_os = "macos"))]
#[test]
fn window_buttons_is_an_appearance_setting_that_sends_its_change() {
    let mut data = data();
    data.settings.window_buttons = lensai_core::WindowButtons::Left;
    let mut h = open(Pane::Appearance, data);
    assert!(shown(&h, "Window buttons"));
    h.get_by_label("Right (end of the top bar)").click();
    h.run_steps(2);
    assert_eq!(
        h.state().actions,
        vec![Action::Set(Change::WindowButtons(
            lensai_core::WindowButtons::Right
        ))]
    );
}

// provenance: as above, and the macOS rule: the system draws its own buttons there, so both
// choices are off with the reason shown.
#[cfg(target_os = "macos")]
#[test]
fn window_buttons_are_off_on_macos_where_the_system_draws_them() {
    let h = open(Pane::Appearance, data());
    assert!(disabled(&h, "Left (in the rail)"));
    assert!(disabled(&h, "Right (end of the top bar)"));
}
