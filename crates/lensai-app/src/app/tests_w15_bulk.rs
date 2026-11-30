//! Wave 15: ticking Argo CD applications and syncing several at once, with the list filter. Ticks
//! the filter hides stay ticked and are counted, and Sync covers every ticked application. Driven
//! through the whole app over the demo fixtures (rule E4); names are the fixture's, fictional
//! (rule E7).
//!
//! provenance for the whole module: derived from the approved mock (`design/mock/index.html` at
//! 15fb0ad: `SCREENS["argo-apps"]`'s toolbar, `hiddenSel = sel.filter(k => !shown.some(...))`,
//! the "Select <name>" boxes, `delivConfirm("argo-sync-bulk")` and
//! `DELIV_NOTE["argo-sync-bulk"]`; `design/mock/NOTES.md`, "List filter on Argo CD, Flux, Secrets
//! and Helm (Wave 15)": "Hidden ticked rows stay ticked and count in the toolbar (N selected, M
//! hidden by the filter). Sync covers all ticked rows; the confirmation lists each name").
//! Counts are hand-derived from the demo's `staging-eu` Applications (`lensai-api`
//! `fixture_backend/delivery_data.rs`): catalog, checkout, search, batch-jobs, legacy-api,
//! mystery and preview-7, all in `argocd`; only checkout's name contains "check".

use super::tests::{harness_sized, has_label, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::NodeT as _, kittest::Queryable};
use lensai_api::FixtureBackend;
use std::collections::BTreeSet;
use std::time::Duration;

type H = Harness<'static, App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// staging-eu's Argo CD applications over `backend`, all 7 listed.
fn argo(backend: FixtureBackend) -> H {
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the context", |h| has_label(h, "Live, watching"));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .find(|n| n.accesskit_node().is_focused())
        .expect("the palette's field")
        .type_text("Argo CD applications");
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    wait_until(&mut h, "the applications", |h| {
        has_label(h, "Filter applications") && shown(h, "preview-7")
    });
    h
}

fn demo() -> FixtureBackend {
    FixtureBackend::demo_dropping_after(Duration::from_hours(1))
}

fn tick(h: &mut H, name: &str) {
    h.get_by_label(&format!("Select {name}")).click();
    h.run_steps(3);
}

fn ticked(h: &H, name: &str) -> bool {
    h.get_by_label(&format!("Select {name}"))
        .accesskit_node()
        .toggled()
        .is_some_and(|t| t == egui::accesskit::Toggled::True)
}

fn filter(h: &mut H, text: &str) {
    h.key_press(egui::Key::Slash);
    h.run_steps(2);
    h.get_by_label("Filter applications").type_text(text);
    h.run_steps(3);
}

/// The list's button whose label (after its icon) ends with `text`.
fn bar_button<'h>(h: &'h H, text: &'h str) -> egui_kittest::Node<'h> {
    h.query_all_by_label_contains(text)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with(&format!(" {text}")))
        })
        .expect("the toolbar's button")
}

fn disabled(h: &H, text: &str) -> bool {
    bar_button(h, text).accesskit_node().is_disabled()
}

#[test]
fn with_nothing_ticked_the_toolbar_asks_for_ticks_and_sync_is_off() {
    let h = argo(demo());
    assert!(shown(&h, "Tick applications to sync several at once"));
    assert!(disabled(&h, "Sync applications"));
    assert!(!ticked(&h, "catalog"));
}

#[test]
fn ticking_counts_and_names_the_button() {
    let mut h = argo(demo());
    tick(&mut h, "catalog");
    assert!(shown(&h, "1 selected"));
    assert!(!disabled(&h, "Sync 1 application"));
    tick(&mut h, "checkout");
    assert!(ticked(&h, "catalog") && ticked(&h, "checkout"));
    assert!(shown(&h, "2 selected"));
    assert!(!shown(&h, "hidden by the filter"));
    assert!(!disabled(&h, "Sync 2 applications"));
    // A tick is the box's click, not the row's: no pane opened.
    assert!(!shown(&h, "Application in argocd"));
}

#[test]
fn a_ticked_row_the_filter_hides_stays_ticked_and_is_counted() {
    let mut h = argo(demo());
    tick(&mut h, "catalog");
    tick(&mut h, "checkout");
    filter(&mut h, "check");
    h.get_by_label("1 of 7");
    assert!(shown(&h, "2 selected, 1 hidden by the filter"));
    assert!(
        h.query_by_label("Select catalog").is_none(),
        "catalog is hidden"
    );
    h.get_all_by_label("Clear filter")
        .next()
        .expect("the field's clear button")
        .click();
    h.run_steps(3);
    assert!(ticked(&h, "catalog"), "the hidden tick was kept");
    assert!(shown(&h, "2 selected"));
}

#[test]
fn clear_drops_every_tick() {
    let mut h = argo(demo());
    tick(&mut h, "catalog");
    tick(&mut h, "search");
    h.get_by_label("Clear").click();
    h.run_steps(3);
    assert!(shown(&h, "Tick applications to sync several at once"));
    assert!(!ticked(&h, "catalog") && !ticked(&h, "search"));
}

#[test]
fn sync_covers_every_ticked_application_including_those_the_filter_hides() {
    let backend = demo();
    let mut h = argo(backend.clone());
    tick(&mut h, "catalog");
    tick(&mut h, "checkout");
    filter(&mut h, "check");
    assert!(shown(&h, "2 selected, 1 hidden by the filter"));
    bar_button(&h, "Sync 2 applications").click();
    h.run_steps(3);
    wait_until(&mut h, "the bulk confirmation", |h| {
        h.state().ops_bulk().is_some()
    });
    assert_eq!(
        h.state().ops_bulk(),
        Some(vec!["catalog".to_owned(), "checkout".to_owned()]),
        "the confirmation lists each ticked application, hidden or shown"
    );
    assert!(shown(&h, "Sync 2 applications?"));
    assert!(shown(
        &h,
        "Asks Argo CD to sync 2 applications, each to the Git revision it shows. Each is a \
         separate request: one refusal does not stop the others."
    ));
    // Each application is named in the dialog, with its own dry run. The dialog's button is the
    // verb alone; the toolbar's has its icon in front.
    wait_until(&mut h, "both dry runs", |h| {
        shown(h, "Server dry run: accepted for 2 of 2.")
    });
    assert!(shown(&h, "argocd/catalog"));
    assert!(shown(&h, "argocd/checkout"));
    h.get_all_by_label("Sync 2 applications")
        .next_back()
        .expect("the dialog's button")
        .click();
    wait_until(&mut h, "the dialog to close", |h| {
        h.state().ops_bulk().is_none()
    });
    let synced: BTreeSet<String> = backend
        .applied_patches()
        .into_iter()
        .map(|p| {
            format!(
                "{}/{}",
                p.target.namespace.unwrap_or_default(),
                p.target.name
            )
        })
        .collect();
    assert_eq!(
        synced,
        BTreeSet::from(["argocd/catalog".to_owned(), "argocd/checkout".to_owned()]),
        "one sync request per ticked application, and no other"
    );
    assert!(shown(
        &h,
        "Sync requested for each application. The controller decides what it applies; each row \
         updates when it reports"
    ));
    // The mock's confirm handler only closes and toasts: the ticks stay (`S.asel` is untouched).
    assert!(shown(&h, "2 selected, 1 hidden by the filter"));
}

#[test]
fn cancel_sends_nothing_and_keeps_the_ticks() {
    let backend = demo();
    let mut h = argo(backend.clone());
    tick(&mut h, "batch-jobs");
    tick(&mut h, "legacy-api");
    bar_button(&h, "Sync 2 applications").click();
    wait_until(&mut h, "the bulk confirmation", |h| {
        h.state().ops_bulk().is_some()
    });
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().ops_bulk(), None);
    assert!(backend.applied_patches().is_empty(), "nothing was sent");
    assert!(shown(&h, "2 selected"));
}
