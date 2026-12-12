//! The Compare screen: the whole app over the demo `FixtureBackend`, so a test goes the way the
//! user does (the sidebar, the pickers, the entry points) and reads what the screen says.
//! provenance: derived from `design/mock/index.html` (`SCREENS.compare` and the `w40cmp` states in
//! `design/mock/NOTES.md`) and rules C5, D7; the counts are hand-derived from the demo YAML in
//! `fixture_backend/compare_demo.rs` and the demo Secret key list (`demo_kinds::secrets`: a key's
//! size is its name's length times 9 bytes).

use crate::app::tests::{harness_sized, wait_until};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::FixtureBackend;
use std::time::Duration;

type AppH = Harness<'static, crate::app::App>;

/// Whether any node's label holds `text`; a name can be on a picker and in the table.
fn has_label(h: &AppH, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn start() -> AppH {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h
}

fn open_compare(h: &mut AppH) {
    // The sidebar entry sits below a 900-point window (Tools, near the end), where a click lands
    // outside it; Go to (Ctrl+K) reaches every screen the way a keyboard user would.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Compare");
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    wait_until(h, "the Compare screen", |h| has_label(h, "Object A"));
    h.run_steps(3);
}

/// Opens a picker by its label and takes `option`.
fn pick(h: &mut AppH, picker: &str, option: &str) {
    wait_until(h, picker, |h| has_label(h, picker));
    // The picker's button carries its label, and so may its caption: the button is the last.
    h.get_all_by_label_contains(picker).last().unwrap().click();
    wait_until(h, option, |h| h.query_all_by_label(option).next().is_some());
    h.get_all_by_label(option).next().unwrap().click();
    h.run_steps(4);
}

#[test]
fn nothing_picked_says_so_and_reads_nothing() {
    let mut h = start();
    open_compare(&mut h);
    assert!(has_label(&h, "Pick two objects of the same kind"));
}

#[test]
fn two_config_maps_line_up_with_the_noise_hidden_until_asked() {
    let mut h = start();
    open_compare(&mut h);
    pick(&mut h, "Kind of object A", "ConfigMap");
    pick(&mut h, "Kind of object B", "ConfigMap");
    pick(&mut h, "Name of object A", "payments/gateway-config");
    pick(&mut h, "Name of object B", "checkout/checkout-flags");
    // derived: visible differences are metadata.name, metadata.namespace, data.RETRY_MAX (5 / 3)
    // and data.NEW_CART (false / true): four; TIMEOUT_MS is the same. resourceVersion, uid and
    // creationTimestamp are the three noisy lines.
    wait_until(&mut h, "the summary", |h| {
        has_label(
            h,
            "4 lines differ between ConfigMap gateway-config and ConfigMap checkout-flags",
        )
    });
    assert!(has_label(&h, "3 lines are hidden"));
    assert!(has_label(&h, "Hidden:"));
    h.get_by_label_contains("Show managed and noisy fields")
        .click();
    h.run_steps(4);
    // The uid and resourceVersion differ too: six.
    assert!(has_label(&h, "6 lines differ between"));
    h.get_by_label_contains("Hide managed and noisy fields")
        .click();
    h.get_by_label("Differences only").click();
    h.run_steps(4);
    assert!(has_label(&h, "4 lines differ between"));
}

#[test]
fn swap_exchanges_the_two_sides() {
    let mut h = start();
    open_compare(&mut h);
    pick(&mut h, "Kind of object A", "ConfigMap");
    pick(&mut h, "Kind of object B", "ConfigMap");
    pick(&mut h, "Name of object A", "payments/gateway-config");
    pick(&mut h, "Name of object B", "checkout/checkout-flags");
    wait_until(&mut h, "the summary", |h| {
        has_label(h, "lines differ between ConfigMap gateway-config and")
    });
    h.get_by_label("Swap").click();
    wait_until(&mut h, "the swapped summary", |h| {
        has_label(
            h,
            "lines differ between ConfigMap checkout-flags and ConfigMap gateway-config",
        )
    });
}

#[test]
fn different_kinds_are_refused_in_words_before_anything_is_read() {
    let mut h = start();
    open_compare(&mut h);
    pick(&mut h, "Kind of object A", "ConfigMap");
    pick(&mut h, "Kind of object B", "Service");
    pick(&mut h, "Name of object A", "payments/gateway-config");
    pick(&mut h, "Name of object B", "checkout/checkout-api");
    wait_until(&mut h, "the refusal", |h| {
        has_label(h, "Different kinds cannot be compared")
    });
    assert!(has_label(&h, "Nothing was read."));
}

#[test]
fn two_secrets_compare_by_key_name_and_size_with_no_value_on_screen() {
    let mut h = start();
    open_compare(&mut h);
    pick(&mut h, "Kind of object A", "Secret");
    pick(&mut h, "Kind of object B", "Secret");
    pick(&mut h, "Name of object A", "payments/payments-gateway-db");
    pick(&mut h, "Name of object B", "checkout/checkout-api-tls");
    wait_until(&mut h, "the key table", |h| {
        has_label(h, "Key names and sizes only")
    });
    // derived: payments-gateway-db has host, user, password (36, 36 and 72 bytes: name length
    // times 9); checkout-api-tls has tls.crt and tls.key (63 bytes each); no key is shared.
    assert!(has_label(&h, "2 added, 3 removed, 0 changed, 0 the same"));
    assert!(has_label(&h, "72 bytes"));
    assert!(has_label(&h, "63 bytes"));
    // The fixture's scripted values all start with FICTIONAL-: none is drawn (rule D7).
    assert!(!has_label(&h, "FICTIONAL-"));
}

#[test]
fn a_deployment_pane_compares_with_another_deployment() {
    let mut h = start();
    h.get_all_by_label("Deployments")
        .next()
        .expect("a Deployments entry")
        .click();
    wait_until(&mut h, "the deployments", |h| has_label(h, "checkout-api"));
    h.get_by_label("checkout-api").click();
    wait_until(&mut h, "the pane", |h| has_label(h, "Compare with\u{2026}"));
    h.get_by_label_contains("Compare with").click();
    wait_until(&mut h, "side A", |h| {
        has_label(h, "Name of object A: checkout/checkout-api")
    });
    pick(&mut h, "Name of object B", "checkout/cart-worker");
    // derived, from the two fixtures (`workload::CHECKOUT_API`, `compare_demo::CART_WORKER`) and
    // `api::compare::yaml_lines` (one line per path, list items keyed by name):
    //   changed: metadata.name; the revision annotation ("12" / "7"); labels.app; spec.replicas
    //     (3 / 1); selector app; maxUnavailable (25% / 1); maxSurge (25% / 0); template label app = 8
    //   only on A: containers[api] name and image, containers[envoy] name and image = 4
    //   only on B: containers[worker] name and image = 2
    // resourceVersion, uid, creationTimestamp and status are noisy and hidden: 14 visible lines.
    wait_until(&mut h, "the summary", |h| {
        has_label(
            h,
            "14 lines differ between Deployment checkout-api and Deployment cart-worker",
        )
    });
}

#[test]
fn compare_in_pods_opens_the_two_ticked_pods_and_any_other_count_explains_itself() {
    let mut h = start();
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry")
        .click();
    wait_until(&mut h, "live pods", |h| {
        has_label(h, "Live, watching 17 pods")
    });
    h.run_steps(8);
    h.get_by_label("Select checkout-api-7d9f8c6b5-2xkqp")
        .click();
    h.run_steps(4);
    h.get_by_label("Compare selected").click();
    // derived (mock: any other count explains itself by toast, the button is not greyed).
    wait_until(&mut h, "the toast", |h| {
        has_label(h, "Tick exactly two pods to compare them (1 ticked).")
    });
    h.get_by_label("Select checkout-api-7d9f8c6b5-9wq4m")
        .click();
    h.run_steps(4);
    h.get_by_label("Compare selected").click();
    wait_until(&mut h, "the Compare screen", |h| has_label(h, "Object A"));
    wait_until(&mut h, "the summary", |h| {
        has_label(
            h,
            "between Pod checkout-api-7d9f8c6b5-2xkqp and Pod checkout-api-7d9f8c6b5-9wq4m",
        )
    });
}
