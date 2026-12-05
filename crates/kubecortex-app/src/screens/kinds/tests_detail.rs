//! The detail panel of a generic list, through the whole app.
//!
//! provenance: derived from `design/mock/index.html` (`kindDetail` and its `X` table: a service's
//! endpoints, an ingress's rules and TLS) and rule A1. The pods and secret a link names are the
//! demo fixture's (`demo.rs`: staging-eu's `checkout-api-7d9f8c6b5-2xkqp` backs the
//! `checkout-api` service by name; the ingress `shop` has TLS secret `shop-tls`).

use super::rig::{self, H, see, shown};
use crate::app::tests::wait_until;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use kubecortex_api::FixtureBackend;

fn open_row(h: &mut H, title: &str, row: &str) {
    rig::go(h, title);
    see(h, "Live, watching");
    h.get_by_label(row).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    see(h, "Close details");
}

fn staging() -> H {
    rig::open(FixtureBackend::demo(), egui::Key::Num2)
}

#[test]
fn a_service_detail_lists_its_facts_and_endpoints() {
    let mut h = staging();
    open_row(&mut h, "Services", "checkout-api");
    // The mock's row: ClusterIP 10.43.12.40, ports 80/TCP.
    see(&mut h, "10.43.12.40");
    see(&mut h, "Endpoints");
    see(&mut h, "checkout-api-7d9f8c6b5-2xkqp");
}

#[test]
fn a_link_in_a_detail_opens_its_target() {
    let mut h = staging();
    open_row(&mut h, "Services", "checkout-api");
    see(&mut h, "checkout-api-7d9f8c6b5-2xkqp");
    h.get_by_label("checkout-api-7d9f8c6b5-2xkqp").click();
    wait_until(&mut h, "the pod's detail", |h| {
        h.state().open_detail() == Some(("checkout", "checkout-api-7d9f8c6b5-2xkqp"))
    });
}

#[test]
fn an_ingress_detail_shows_its_rules_and_a_tls_link_that_opens_secrets() {
    let mut h = staging();
    open_row(&mut h, "Ingresses", "shop");
    see(&mut h, "shop.example.com");
    see(&mut h, "shop-tls");
    h.get_by_label("shop-tls").click();
    see(&mut h, "Values stay hidden");
}

#[test]
fn closing_the_detail_removes_the_panel_and_keeps_the_list() {
    let mut h = staging();
    open_row(&mut h, "Services", "checkout-api");
    h.get_by_label("Close details").click();
    wait_until(&mut h, "the panel to close", |h| {
        h.query_by_label("Close details").is_none()
    });
    assert!(shown(&h, "Live, watching 4 services"));
}

#[test]
fn a_detail_offers_edit_forward_and_delete() {
    // derived: no `Action` exists for deleting these kinds yet (`kubecortex_core::Action`), so a
    // Delete button would promise a change the app cannot make (rule A4). Edit is real since the
    // Edit YAML screen (task V) reads and applies through `Api::prepare_apply`, so the old pin
    // that the panel had no buttons became "Edit is the one button, and the note still says the
    // rest is not built yet".
    // Changed in the Wave 5 close-out (docs/interface-requests.md, "Forward hook"): a Service
    // also has Forward now, which opens the existing New forward dialog. Observed in
    // design/mock/index.html `kindDetail`: a service's actions are Edit, Forward and Delete.
    // Changed in Wave 24 (design/mock/NOTES.md, A1, approved 2026-12-05): Delete is built, so the
    // pin that the panel says it is not became the button itself.
    let mut h = staging();
    open_row(&mut h, "Services", "checkout-api");
    h.get_by_label("Delete\u{2026}");
    h.get_by_label("Edit");
    h.get_by_label("Forward");
    assert!(h.query_by_label_contains("not built yet").is_none());
}

#[test]
fn a_services_forward_opens_the_new_forward_dialog_filled_in_for_it() {
    // derived: the dialog's own fields (`FORMS.forward` in the mock) are service name and
    // namespace; Forward only fills them, the user types the ports (nothing is started).
    let mut h = staging();
    open_row(&mut h, "Services", "checkout-api");
    h.get_by_label("Forward").click();
    see(&mut h, "New port forward");
    see(&mut h, "Start forward");
    assert_eq!(
        h.get_by_role_and_label(Role::TextInput, "Service name")
            .value()
            .as_deref(),
        Some("checkout-api")
    );
    assert_eq!(
        h.get_by_role_and_label(Role::TextInput, "Namespace")
            .value()
            .as_deref(),
        Some("checkout")
    );
}

#[test]
fn a_pods_forward_opens_the_dialog_for_that_pod() {
    // derived: as above, for a pod: the toggle is on Pod and the name is the pod's.
    let mut h = staging();
    open_row(&mut h, "Services", "checkout-api");
    see(&mut h, "checkout-api-7d9f8c6b5-2xkqp");
    h.get_by_label("checkout-api-7d9f8c6b5-2xkqp").click();
    wait_until(&mut h, "the pod's detail", |h| {
        h.state().open_detail() == Some(("checkout", "checkout-api-7d9f8c6b5-2xkqp"))
    });
    see(&mut h, "Containers");
    h.get_by_label("Forward").click();
    see(&mut h, "New port forward");
    assert_eq!(
        h.get_by_role_and_label(Role::TextInput, "Pod name")
            .value()
            .as_deref(),
        Some("checkout-api-7d9f8c6b5-2xkqp")
    );
}
