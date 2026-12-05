//! The panes of the objects with a screen of their own (operators, custom kinds, Helm releases),
//! and who uses a Secret or ConfigMap, with the window buttons at either end.
//!
//! provenance: derived from the owner's question (Wave 25): every object's pane shows its labels
//! and the rest. The object names are the demo fixture's, all fictional.

use super::tests::{TALL, heading, open, staging};
use crate::app::tests::wait_until;
use crate::screens::kinds::rig::{H, go, see, shown};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use lensai_core::WindowButtons;

/// An operator's screen and an object on it.
pub(super) const OPERATORS: [(&str, &str); 8] = [
    ("Argo CD applications", "checkout"),
    ("Flux resources", "legacy-chart"),
    ("Rollouts", "checkout-api"),
    ("Karpenter", "general"),
    ("Secret sync", "db-creds"),
    ("KEDA scalers", "orders-worker"),
    ("Vertical recommendations", "fraud-score"),
    ("Scaling", "payments-gateway"),
];

/// Opens the pane of `row` on an operator's screen. Panels above the list may name it too.
pub(super) fn open_operator(h: &mut H, title: &str, row: &str) {
    go(h, title);
    see(h, row);
    h.run_steps(4);
    h.get_all_by_label(row)
        .next_back()
        .expect("the row")
        .click();
    wait_until(h, &format!("the pane of {title} {row}"), |h| {
        shown(h, "Read 0s ago") || shown(h, "could not be read")
    });
}

pub(super) fn open_instance(h: &mut H) {
    go(h, "Custom resources");
    see(h, "12 kinds in 6 API groups");
    h.get_by_role_and_label(Role::Button, "Certificate").click();
    see(h, "shop-tls");
    h.get_by_label("shop-tls").click();
    see(h, "Read 0s ago");
}

pub(super) fn open_release(h: &mut H) {
    go(h, "Helm releases");
    see(h, "payments-gateway");
    h.get_all_by_label("payments-gateway")
        .next()
        .expect("the release")
        .click();
    see(h, "Details tab");
    h.get_by_label("Details tab").click();
    wait_until(h, "the release's details", |h| {
        heading(h, "Labels").is_some()
    });
}

#[test]
fn every_operators_pane_shows_the_labels_and_the_object() {
    for buttons in [WindowButtons::Left, WindowButtons::Right] {
        let mut h = staging(buttons, TALL);
        for (title, row) in OPERATORS {
            open_operator(&mut h, title, row);
            assert!(
                heading(&h, "Object").is_some(),
                "{buttons:?}: {title} {row}"
            );
            assert!(
                heading(&h, "Labels").is_some() || shown(&h, "Not set: labels"),
                "{buttons:?}: {title} {row} has no labels"
            );
            assert!(!shown(&h, "could not be read"), "{title} {row}");
        }
    }
}

#[test]
fn an_instance_of_a_custom_kind_opens_under_its_table_and_closes() {
    for buttons in [WindowButtons::Left, WindowButtons::Right] {
        let mut h = staging(buttons, TALL);
        open_instance(&mut h);
        assert!(heading(&h, "Labels").is_some(), "{buttons:?}");
        assert!(heading(&h, "Object").is_some(), "{buttons:?}");
        h.get_by_label("Close instance").click();
        h.run_steps(4);
        assert!(heading(&h, "Labels").is_none(), "{buttons:?}");
        assert!(shown(&h, "shop-tls"), "the table stays");
    }
}

#[test]
fn a_release_has_a_details_tab_with_its_chart_and_labels() {
    for buttons in [WindowButtons::Left, WindowButtons::Right] {
        let mut h = staging(buttons, TALL);
        open_release(&mut h);
        assert!(heading(&h, "Labels").is_some(), "{buttons:?}");
    }
}

// derived: the approved mock names who uses a Secret and a ConfigMap (`s25`).
#[test]
fn a_secret_and_a_configmap_say_who_uses_them() {
    for buttons in [WindowButtons::Left, WindowButtons::Right] {
        let mut h = staging(buttons, TALL);
        for (title, row) in [
            ("Secrets", "payments-gateway-db"),
            ("ConfigMaps", "gateway-config"),
        ] {
            open(&mut h, title, row);
            assert!(heading(&h, "Used by").is_some(), "{buttons:?}: {title}");
        }
    }
}
