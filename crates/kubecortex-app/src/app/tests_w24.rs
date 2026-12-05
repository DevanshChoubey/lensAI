//! Wave 24 through the whole app: deletes, scales and restarts, a workload's logs, the pods' CPU
//! and memory with resizable columns, copying files, and debug containers.
//!
//! provenance: derived from the Wave 24 rows of `design/mock/NOTES.md` (approved 2026-12-05) and
//! `W24_DLG` in `design/mock/index.html`. Names and figures are the demo fixtures'.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::tests_h7_assistant::{frames, running, shown};
use super::tests_w21_isolation::{H, POD, id};
use super::*;
use crate::jobs::Job;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::{
    GatedPatchTarget, ObjectOp, ObjectRef, ResourceKind, Settings, WindowButtons,
};
use std::path::PathBuf;

const BUTTONS: [WindowButtons; 2] = [WindowButtons::Left, WindowButtons::Right];

struct Rig {
    h: H,
    backend: FixtureBackend,
    store: Arc<SettingsStore>,
}

/// The demo fixtures on the context bound to `alt`, with the window buttons on one side.
fn open_on(buttons: WindowButtons, backend: FixtureBackend, alt: Key) -> Rig {
    let store = Arc::new(SettingsStore::in_memory(Settings {
        window_buttons: buttons,
        ..Settings::default()
    }));
    let services = Services {
        settings: Some(Arc::clone(&store)),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(backend.clone()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc)
    .with_protected([id("prod-payments")]);
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the contexts", |h| has_label(h, "Pick a context"));
    h.key_press_modifiers(Modifiers::ALT, alt);
    wait_until(&mut h, "the context", |h| shown(h, "Live, watching"));
    Rig { h, backend, store }
}

fn staging(buttons: WindowButtons) -> Rig {
    open_on(buttons, FixtureBackend::demo(), Key::Num2)
}

fn object(kind: ResourceKind, namespace: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: id("staging-eu"),
        namespace: kind.is_namespaced().then(|| namespace.to_owned()),
        kind,
        name: name.to_owned(),
    }
}

fn pod() -> ObjectRef {
    object(ResourceKind::Pod, "checkout", POD)
}

fn see(h: &mut H, words: &str) {
    wait_until(h, words, |h| shown(h, words));
}

fn gone(h: &mut H, words: &str) {
    wait_until(h, &format!("{words} to go"), |h| !shown(h, words));
}

/// Presses the button whose whole label is `words`, once the layout has settled. The window's own
/// buttons, at the top, are not meant.
fn press(h: &mut H, words: &str) {
    frames(h, 4);
    h.get_all_by_role_and_label(egui::accesskit::Role::Button, words)
        .find(|button| button.rect().top() > 48.0)
        .expect("a button")
        .click();
    frames(h, 4);
}

fn is_off(h: &H, words: &str) -> bool {
    h.get_by_role_and_label(egui::accesskit::Role::Button, words)
        .accesskit_node()
        .is_disabled()
}

/// Replaces the text of the field `label`.
fn fill(h: &mut H, label: &str, text: &str) {
    let find = |h: &H| {
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, label)
            .rect()
            .center()
    };
    let at = find(h);
    h.hover_at(at);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, label)
        .focus();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, label)
        .type_text(text);
    h.run_steps(2);
}

fn pane_is_open(h: &H) -> bool {
    shown(h, "Close details") || shown(h, "Close deployment")
}

fn open_row(h: &mut H, nav: NavItem, name: &str) {
    running(h).go(nav);
    see(h, name);
    h.get_all_by_label(name).next().expect("a row").click();
    wait_until(h, "the pane", pane_is_open);
}

// A1, A2: the pane's Delete asks first, says what is lost, and only Delete deletes.
#[test]
fn a_statefulset_is_deleted_from_its_pane() {
    for buttons in BUTTONS {
        let Rig { mut h, backend, .. } = staging(buttons);
        open_row(&mut h, NavItem::StatefulSets, "fraud-score");
        press(&mut h, "Delete\u{2026}");
        see(&mut h, "Delete StatefulSet?");
        see(&mut h, "Dry run: the server accepts the delete");
        assert_eq!(backend.object_ops(), []);
        press(&mut h, "Delete");
        gone(&mut h, "Delete StatefulSet?");
        let done = backend.object_ops();
        assert_eq!(done.len(), 1);
        assert!(done.iter().all(|(op, target)| {
            *op == ObjectOp::Delete && target.name == "fraud-score" && target.kind == "StatefulSet"
        }));
    }
}

// Decision 1: deleting a namespace always needs its name typed.
#[test]
fn a_namespace_is_deleted_only_with_its_name_typed() {
    let Rig { mut h, backend, .. } = staging(WindowButtons::Right);
    let namespace = object(ResourceKind::Namespace, "", "checkout");
    running(&mut h).do_job(Job::Delete, namespace);
    see(&mut h, "Everything in the namespace is deleted");
    assert!(is_off(&h, "Delete"));
    h.ctx
        .memory_mut(|m| m.request_focus(egui::Id::new("ops-dialog-typed")));
    h.run_steps(2);
    h.input_mut()
        .events
        .push(egui::Event::Text("checkout".to_owned()));
    h.run_steps(3);
    assert!(!is_off(&h, "Delete"));
    press(&mut h, "Delete");
    gone(&mut h, "Everything in the namespace is deleted");
    assert_eq!(backend.object_ops().len(), 1);
}

// A4: the scale starts from the number the StatefulSet asks for now, 2 in the fixture's YAML.
#[test]
fn a_statefulset_is_scaled_and_restarted() {
    let Rig { mut h, backend, .. } = staging(WindowButtons::Right);
    open_row(&mut h, NavItem::StatefulSets, "fraud-score");
    press(&mut h, "Scale\u{2026}");
    see(&mut h, "It asks for 2 replicas now.");
    press(&mut h, "Next");
    see(&mut h, "Dry run:");
    press(&mut h, "Scale");
    gone(&mut h, "Scale StatefulSet");
    press(&mut h, "Restart\u{2026}");
    see(&mut h, "Restart StatefulSet?");
    see(&mut h, "Dry run:");
    press(&mut h, "Restart");
    gone(&mut h, "Restart StatefulSet?");
    let ops: Vec<ObjectOp> = backend.object_ops().into_iter().map(|(op, _)| op).collect();
    assert_eq!(ops, [ObjectOp::Scale { replicas: 2 }, ObjectOp::Restart]);
}

// A5, rule A11: production offers none of it, and says so.
#[test]
fn production_offers_no_change() {
    let Rig { mut h, .. } = open_on(WindowButtons::Right, FixtureBackend::demo(), Key::Num3);
    running(&mut h).go(NavItem::Deployments);
    frames(&mut h, 20);
    let row = running(&mut h)
        .deployments
        .as_ref()
        .and_then(Watch::latest)
        .and_then(|r| match &*r {
            QueryResult::Value(rows) => rows.value.first().map(|d| d.name.clone()),
            QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
        })
        .expect("a deployment");
    open_row(&mut h, NavItem::Deployments, &row);
    see(
        &mut h,
        "Not offered on production: scale, restart and delete. Production changes go through a \
         pull request.",
    );
    for words in ["Delete\u{2026}", "Scale", "Restart"] {
        assert!(h.query_by_label(words).is_none(), "{words}");
    }
    h.get_by_label("Logs");
}

// L1, L2: every pod and container of the workload; JSON lines as a message and fields, and as they
// came with the chip off.
#[test]
fn a_workloads_logs_have_every_pod_and_readable_json() {
    for buttons in BUTTONS {
        let Rig { mut h, .. } = staging(buttons);
        open_row(&mut h, NavItem::Deployments, "checkout-api");
        press(&mut h, "Logs");
        see(&mut h, "Logs: checkout-api");
        see(&mut h, "INFO order accepted  order=7730  ms=18");
        see(
            &mut h,
            "WARN upstream slow  upstream=payments-gateway  ms=2104",
        );
        see(&mut h, "POST /api/checkout 202");
        // A line that is not whole JSON is shown as it came.
        see(&mut h, r#"{"msg":"cut off in the mid"#);
        h.get_all_by_label_contains("order=7730")
            .next()
            .expect("the line")
            .click();
        see(&mut h, "\"order\": 7730");
        h.key_press(Key::J);
        see(&mut h, r#""msg":"order accepted","order":7730"#);
        h.key_press(Key::Escape);
        gone(&mut h, "Logs: checkout-api");
        assert!(pane_is_open(&h), "Esc goes back to the pane");
    }
}

// "Open logs in new tab": the tab of the workload shows its logs, and shows them again after
// another tab.
#[test]
fn a_workloads_logs_stay_in_its_own_tab() {
    let Rig { mut h, .. } = staging(WindowButtons::Right);
    let deployment = object(ResourceKind::Deployment, "checkout", "checkout-api");
    running(&mut h).open_object_tab(NavItem::Deployments, &deployment, true);
    see(&mut h, "Logs: checkout-api");
    running(&mut h).go(NavItem::Pods);
    gone(&mut h, "Logs: checkout-api");
    running(&mut h).open_object_tab(NavItem::Deployments, &deployment, false);
    see(&mut h, "Logs: checkout-api");
}

// U1 to U3: the metrics server's figures, and a dash where it has none. 128m and 402 MiB are the
// fixture's figures for this pod.
#[test]
fn the_pods_list_has_cpu_and_memory() {
    let Rig { mut h, .. } = staging(WindowButtons::Right);
    running(&mut h).go(NavItem::Pods);
    see(&mut h, "128m");
    see(&mut h, "402 MiB");
    see(&mut h, "\u{2013}");
}

// W1, decision 2: the edge of a header is dragged, the width is saved, and a double click puts the
// column back.
#[test]
fn a_column_is_resized_and_remembered() {
    for buttons in BUTTONS {
        let Rig { mut h, store, .. } = staging(buttons);
        running(&mut h).go(NavItem::Pods);
        see(&mut h, "Resize Status");
        let edge = |h: &H| h.get_by_label("Resize Status").rect().center();
        let from = edge(&h);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.hover_at(from);
        h.run_steps(2);
        h.input_mut().events.push(button(from, true));
        h.run_steps(2);
        let to = from + egui::vec2(40.0, 0.0);
        h.hover_at(to);
        h.run_steps(2);
        // The column is 158 wide, and the drag added 40.
        see(&mut h, "198 px");
        h.input_mut().events.push(button(to, false));
        h.run_steps(4);
        assert_eq!(store.settings().pods_columns.get("status"), Some(&198));
        let at = edge(&h);
        h.hover_at(at);
        h.run_steps(2);
        for _ in 0..2 {
            h.input_mut().events.push(button(at, true));
            h.input_mut().events.push(button(at, false));
            h.step();
        }
        h.run_steps(4);
        assert_eq!(store.settings().pods_columns.get("status"), None);
    }
}

/// A folder of this test's own, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let at = std::env::temp_dir().join(format!("kubecortex-w24-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("a folder");
        Self(at)
    }

    fn path(&self) -> &str {
        self.0.to_str().expect("UTF-8")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// F1, F2: files come out of a pod, and a local file in the way is asked about.
#[test]
fn files_are_copied_from_a_pod_and_never_replace_one_unasked() {
    for buttons in BUTTONS {
        let folder = Folder::new("from");
        let mine = folder.0.join("checkout/access.log");
        std::fs::create_dir_all(folder.0.join("checkout")).unwrap();
        std::fs::write(&mine, "mine").unwrap();
        let Rig { mut h, .. } = staging(buttons);
        running(&mut h).do_job(Job::CopyFiles, pod());
        see(&mut h, "Container: api");
        fill(
            &mut h,
            "File or folder in the container",
            "/var/log/checkout",
        );
        fill(&mut h, "Save in this folder", folder.path());
        press(&mut h, "Copy");
        see(&mut h, "Replace access.log?");
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine");
        press(&mut h, "Keep both");
        see(&mut h, "Copied 2 files");
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine");
        let orders = folder.0.join("checkout/2026-12-05/orders.log");
        assert_eq!(std::fs::read_to_string(orders).unwrap(), "order 7731\n");
        press(&mut h, "Close");
        gone(&mut h, "Copied 2 files");
    }
}

// F3: a container with no tar says so, and another can be picked.
#[test]
fn a_container_with_no_tar_says_so() {
    let folder = Folder::new("notar");
    let Rig { mut h, .. } = staging(WindowButtons::Right);
    running(&mut h).do_job(Job::CopyFiles, pod());
    see(&mut h, "Container: api");
    frames(&mut h, 4);
    h.get_by_label("Container: api").click();
    press(&mut h, "proxy");
    fill(&mut h, "File or folder in the container", "/var/log");
    fill(&mut h, "Save in this folder", folder.path());
    press(&mut h, "Copy");
    see(&mut h, "This container has no tar");
    press(&mut h, "Pick another");
    see(&mut h, "Container: proxy");
}

// F4: copying into a pod is a change, so it is confirmed; cancelling goes back to the form.
#[test]
fn a_copy_into_a_pod_is_confirmed() {
    let folder = Folder::new("into");
    let file = folder.0.join("prices.json");
    std::fs::write(&file, "{}").unwrap();
    let Rig { mut h, backend, .. } = staging(WindowButtons::Right);
    running(&mut h).do_job(Job::CopyFiles, pod());
    see(&mut h, "Container: api");
    press(&mut h, "To the pod");
    fill(
        &mut h,
        "File or folder on this computer",
        file.to_str().unwrap(),
    );
    press(&mut h, "Next");
    see(&mut h, "Copy into the pod?");
    see(&mut h, "prices.json");
    h.key_press(Key::Escape);
    see(&mut h, "Folder in the container");
    assert_eq!(backend.received_files().len(), 0);
    press(&mut h, "Next");
    see(&mut h, "There is no dry run for a copy");
    press(&mut h, "Copy");
    gone(&mut h, "Copy into the pod?");
    frames(&mut h, 4);
    assert!(!shown(&h, "Folder in the container"), "the form is over");
    let sent = backend.received_files();
    assert_eq!(sent.len(), 1);
    assert!(sent.iter().all(|r| r.into == "/tmp"));
}

// E1, E2: the container is added after a confirmation, and a shell opens in it by itself.
#[test]
fn a_debug_container_is_added_and_its_shell_opens() {
    for buttons in BUTTONS {
        let Rig { mut h, .. } = staging(buttons);
        running(&mut h).do_job(Job::Debug, pod());
        see(&mut h, "See the processes of: api");
        press(&mut h, "Next");
        see(&mut h, "Add a debug container?");
        see(&mut h, "It cannot be removed");
        assert_eq!(running(&mut h).w5.dock.rows().len(), 0);
        press(&mut h, "Add container");
        wait_until(&mut h, "the shell", |h| {
            let Mode::Running(r) = &h.state().mode else {
                return false;
            };
            r.w5.dock.rows().len() == 1
        });
        assert!(!running(&mut h).w24.modal());
    }
}

// E3: an image no node can pull is said, and another can be tried.
#[test]
fn a_debug_image_that_cannot_be_pulled_is_said() {
    let backend = FixtureBackend::demo_with(|s| s.ops.missing_images.push("nowhere:1".to_owned()));
    let Rig { mut h, .. } = open_on(WindowButtons::Right, backend, Key::Num2);
    running(&mut h).do_job(Job::Debug, pod());
    see(&mut h, "See the processes of: api");
    fill(&mut h, "Image", "nowhere:1");
    press(&mut h, "Next");
    see(&mut h, "It cannot be removed");
    press(&mut h, "Add container");
    see(&mut h, "The debug container did not start");
    see(&mut h, "ImagePullBackOff");
    press(&mut h, "Try another image");
    see(&mut h, "See the processes of: api");
}

// Rule A5: a form for one context does not stay open over another.
#[test]
fn another_context_closes_the_forms() {
    let Rig { mut h, .. } = staging(WindowButtons::Right);
    running(&mut h).do_job(Job::Debug, pod());
    running(&mut h).open_context(id("prod-payments"));
    frames(&mut h, 4);
    assert!(!running(&mut h).w24.modal());
}

// Rule A5: a custom object's menu can outlive its context; its Delete is for that context only.
#[test]
fn a_custom_object_of_another_context_is_not_deleted() {
    let Rig { mut h, .. } = staging(WindowButtons::Right);
    let target = |context: &str| GatedPatchTarget {
        context: id(context),
        group: "shop.example.com".to_owned(),
        version: "v1".to_owned(),
        kind: "Coupon".to_owned(),
        plural: "coupons".to_owned(),
        namespace: Some("checkout".to_owned()),
        name: "spring".to_owned(),
    };
    crate::menu::ask(&h.ctx, crate::menu::Ask::DeleteCustom(target("kind-dev")));
    frames(&mut h, 4);
    assert!(!shown(&h, "Delete Coupon?"));
    crate::menu::ask(&h.ctx, crate::menu::Ask::DeleteCustom(target("staging-eu")));
    see(&mut h, "Delete Coupon?");
}
