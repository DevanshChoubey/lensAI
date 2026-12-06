//! Wave 19, U9 and the pod pane's back link, through the whole app: the sidebar's red counts come
//! from kubecortex-api's classification of the same list the total counts, and "Back to Pods (N)"
//! names the rows the list shows.
//! provenance: derived from design/mock/NOTES.md row U9 ("Pods 15 ●4 (3 failing, 1 pending;
//! tooltip says so)") and U20; the pods are fictional and the expected words are worked out by hand
//! in each test.

use super::tests::{harness_sized, has_label, wait_until};
use super::*;
use crate::screens::tests::{lab, pod, rows};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_core::{PodRow, ResultScope};

type H = Harness<'static, App>;

fn open(pods: kubecortex_api::Step<PodRow>, size: egui::Vec2) -> H {
    let (mut h, _clock) = harness_sized(lab(vec![pods]), size);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry in the sidebar")
        .click();
    h.run_steps(3);
    h
}

fn five_pods() -> Vec<PodRow> {
    vec![
        pod("web", "api-1", "Running", 0),
        pod("web", "api-2", "Running", 0),
        // The test helper gives every other status the Pending phase, as the cluster does for an
        // image that cannot be pulled; "Pending" itself is the plain waiting word.
        pod("web", "api-3", "ImagePullBackOff", 0),
        pod("web", "api-4", "CrashLoopBackOff", 3),
        pod("web", "api-5", "Pending", 0),
    ]
}

#[test]
fn the_pods_entry_has_a_red_count_that_says_what_it_counts() {
    // Hand count: api-3 and api-4 are not running and ready and show a failure word (2 failing),
    // api-5 shows the waiting word (1 pending), api-1 and api-2 are fine: 5 pods, 3 not ready.
    let h = open(rows(five_pods()), egui::vec2(1440.0, 900.0));
    assert!(has_label(
        &h,
        "5 pods in the namespaces shown, 3 not ready (2 failing, 1 pending)"
    ));
}

#[test]
fn a_list_with_no_bad_pod_has_a_total_and_no_red_count() {
    let h = open(
        rows(vec![pod("web", "api-1", "Running", 0)]),
        egui::vec2(1440.0, 900.0),
    );
    assert!(has_label(&h, "1 pods in the namespaces shown"));
    assert!(!has_label(&h, "not ready"));
}

#[test]
fn a_partial_list_has_neither_a_total_nor_a_red_count() {
    let h = open(
        kubecortex_api::Step::Rows(
            five_pods(),
            ResultScope::Partial {
                missing: vec!["namespace db: forbidden".to_owned()],
            },
        ),
        egui::vec2(1440.0, 900.0),
    );
    assert!(!has_label(&h, "pods in the namespaces shown"));
    assert!(!has_label(&h, "not ready"));
}

#[test]
fn the_back_link_names_the_rows_the_list_shows_with_the_filter_applied() {
    // A narrow window: the pane covers the list. 5 pods; the filter "api-" matches all 5, "api-3"
    // matches 1.
    let mut h = open(rows(five_pods()), egui::vec2(760.0, 900.0));
    h.get_by_label("api-3").click();
    h.run_steps(4);
    wait_until(&mut h, "the pane", |h| h.state().open_detail().is_some());
    h.run_steps(3);
    assert!(
        has_label(&h, "Back to Pods (5)"),
        "the count is the number of visible rows"
    );
}
