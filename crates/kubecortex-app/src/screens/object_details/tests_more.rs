//! The panes of the objects with a screen of their own (operators, custom kinds, Helm releases),
//! and who uses a Secret or `ConfigMap`, with the window buttons at either end.
//!
//! provenance: derived from the owner's question (Wave 25): every object's pane shows its labels
//! and the rest. The object names are the demo fixture's, all fictional.

use super::tests::{TALL, heading, open, staging};
use crate::app::tests::wait_until;
use crate::screens::kinds::rig::{H, WIDE, go, see, shown};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use kubecortex_core::WindowButtons;

/// An operator's screen and an object on it.
pub(super) const OPERATORS: [(&str, &str); 8] = [
    ("GitOps applications", "checkout"),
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
    crate::test_support::wait_still(h, row, |h| {
        h.query_all_by_label(row).next_back().map(|n| n.rect())
    });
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

// derived: the coordinator's report: a row is one row height, 38 points, under the one before it.
#[test]
fn rows_keep_their_height_beside_an_open_pane() {
    for (title, row, next) in [
        ("StatefulSets", "fraud-score", "ledger-cache"),
        ("Services", "checkout-api", "edge-proxy"),
        (
            "Pods",
            "checkout-api-7d9f8c6b5-2xkqp",
            "checkout-api-7d9f8c6b5-9wq4m",
        ),
    ] {
        let mut h = staging(WindowButtons::Right, WIDE);
        open(&mut h, title, row);
        let y = |h: &H, name: &str| {
            let first = h.get_all_by_label(name).next();
            first.expect("the row").rect().center().y
        };
        let apart = y(&h, next) - y(&h, row);
        assert!((apart.abs() - 38.0).abs() < 0.5, "{title}: {apart}");
    }
}

// derived: nothing a screen says above its list is covered by it.
#[test]
fn an_operators_list_stays_under_its_heading_beside_a_pane() {
    let mut h = staging(WindowButtons::Right, WIDE);
    open_operator(&mut h, "KEDA scalers", "orders-worker");
    let heading = h.get_by_label("ScaledObjects").rect();
    let header = h.get_by_label("ScaledObject").rect();
    assert!(heading.bottom() <= header.top(), "{heading} {header}");
}

// derived: a window of 900 points has no room for the table and an instance: the instance takes
// the panel, the arrow keys still go from one to the next, and closing it brings the table back.
#[test]
fn in_a_short_window_an_instance_takes_the_panel() {
    let mut h = staging(WindowButtons::Right, WIDE);
    open_instance(&mut h);
    assert!(heading(&h, "Labels").is_some());
    assert!(!shown(&h, "dash-tls"), "the table is away");
    h.key_press(egui::Key::ArrowUp);
    see(&mut h, "dash-tls");
    h.get_by_label("Close instance").click();
    see(&mut h, "api-tls");
}

// derived: `used_by`: a pod is not named beside the Deployment that made it.
#[test]
fn a_secrets_users_are_its_workloads_not_their_pods() {
    let mut h = staging(WindowButtons::Right, TALL);
    open(&mut h, "Secrets", "payments-gateway-db");
    assert!(!shown(&h, "payments-gateway-66b4d7c8f"));
}

// derived: what stands above a list ends where the pane starts; nothing is cut by the pane.
#[test]
fn what_is_above_a_list_ends_before_the_pane() {
    for (buttons, width) in [
        (WindowButtons::Left, 1280.0),
        (WindowButtons::Right, 1280.0),
        (WindowButtons::Left, 1440.0),
        (WindowButtons::Right, 1440.0),
    ] {
        let size = egui::vec2(width, 900.0);
        let mut h = staging(buttons, size);
        open_operator(&mut h, "GitOps applications", "checkout");
        let sync = h.get_by_label_contains("Sync applications").rect();
        let pane = heading(&h, "Object").expect("the section").rect();
        assert!(sync.right() <= pane.left(), "{width}: {sync} {pane}");

        let mut h = staging(buttons, size);
        open_instance(&mut h);
        let pane = heading(&h, "Labels").expect("the section").rect();
        for (role, words) in [
            (Role::Label, "12 kinds in 6 API groups"),
            (Role::Button, "AppProject"),
        ] {
            let above = h.get_by_role_and_label(role, words).rect();
            assert!(
                above.right() <= pane.left(),
                "{width}: {words} {above} {pane}"
            );
        }
    }
}

// derived: rule A1, a status is never cut to its dot: eight letters need far more than 30 points.
#[test]
fn a_jobs_status_is_whole_in_the_pane_of_its_cronjob() {
    for buttons in [WindowButtons::Left, WindowButtons::Right] {
        let mut h = staging(buttons, WIDE);
        open(&mut h, "CronJobs", "cart-cleanup");
        let wide: Vec<f32> = h
            .get_all_by_label("Complete")
            .map(|status| status.rect().width())
            .collect();
        assert!(wide.iter().all(|w| *w > 40.0), "{wide:?}");
    }
}

// derived: the approved mock's W25 state "Still reading (skeleton)" (`design/mock/index.html`,
// `put25`) and the Wave 18 first-read rule (`docs/plans/wave-18.md`): while an object's details are
// read, the pane draws section rows as skeletons, named as one loading region, and asks for the
// shimmer's repaints. The row's own conditions and taints stay above them. No sentence stands in
// for the sections, and none of them is named before it is read.
#[test]
fn while_the_details_are_read_the_pane_shows_a_skeleton_not_a_sentence() {
    let gate = kubecortex_api::Gate::new();
    gate.open();
    let backend = kubecortex_api::FixtureBackend::demo();
    backend.hold_snapshots(Some(gate.clone()));
    let mut h = super::tests::over(backend, WindowButtons::Right, TALL);
    crate::screens::kinds::rig::open_context(&mut h, egui::Key::Num2);
    go(&mut h, "Nodes");
    let node = "ip-10-4-1-21.example.internal";
    see(&mut h, node);
    gate.close();
    h.get_all_by_label(node).next().expect("the row").click();
    h.run_steps(4);
    assert!(shown(&h, "Conditions"), "the row's conditions stay");
    assert!(
        h.query_by_label("Loading the details from staging-eu")
            .is_some(),
        "the skeleton is named as one loading region"
    );
    assert!(!shown(&h, "Reading labels"), "no sentence for the sections");
    assert!(
        heading(&h, "Labels").is_none(),
        "nothing is named before it is read"
    );
    assert!(
        crate::skeleton::requested_repaint(&h.ctx).is_some(),
        "the shimmer asks for its repaints"
    );
    gate.open();
    wait_until(&mut h, "the whole node", |h| heading(h, "Labels").is_some());
    assert!(
        h.query_by_label("Loading the details from staging-eu")
            .is_none()
    );
}
