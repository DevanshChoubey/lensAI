//! The Port forwards screen driven through the whole app over the demo fixtures (rule E4: no
//! network, no wall clock), and the form's checks on their own. All names are fictional (E7).
//!
//! provenance: derived from `design/mock/index.html` (contract, F5): `FORWARDS` (three rows:
//! `svc/checkout-api` in checkout on 127.0.0.1:8080 to port 80, `pod/fraud-score-0` in payments on
//! 127.0.0.1:9100 to 9100, `svc/metrics-relay` in monitoring to 9090, Reconnecting), `SCREENS.forwards`
//! (columns, the Copy URL and Stop buttons, the 127.0.0.1 line), `FORMS.forward` (remote and local
//! port, Start forward), and rules A1, A3, A5, C5 and D1. The ages are the demo's: 12 minutes and
//! 4 minutes are printed as such by kubectl's `HumanDuration`, and one hour as `60m` (under
//! three hours it counts minutes), not the mock's "1h".

use super::form::{Form, TargetKind, taken_ports};
use crate::app::App;
use crate::app::tests::{TestClock, harness_over, has_label, wait_until};
use egui::accesskit::Role;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::FixtureBackend;
use kubecortex_core::{
    ContextId, ForwardId, ForwardState, ForwardSummary, ObjectRef, QueryError, QueryErrorKind,
    ResourceKind,
};
use std::net::SocketAddr;
use std::sync::Arc;

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// staging-eu of the demo, open on Port forwards with the mock's three forwards.
fn forwards() -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(FixtureBackend::demo()), clock, Arc::new(|| {}))
        .with_zone(crate::shell::ClockZone::Utc)
        .with_demo_forwards();
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h.key_press(egui::Key::F);
    h.run_steps(3);
    h
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn type_into(h: &mut H, label: &str, text: &str) {
    h.get_by_role_and_label(Role::TextInput, label).click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, label)
        .type_text(text);
    h.run_steps(2);
}

fn open_dialog(h: &mut H) {
    h.get_by_label("New forward").click();
    h.run_steps(3);
}

#[test]
fn the_list_has_the_mocks_columns_and_three_rows() {
    // derived: SCREENS.forwards columns; the first column of each row is the target.
    let h = forwards();
    for text in [
        "Target",
        "Namespace",
        "Local address",
        "Remote port",
        "State",
        "Open for",
        "3 forwards across all clusters",
        "svc/checkout-api",
        "pod/fraud-score-0",
        "svc/metrics-relay",
        "checkout",
        "payments",
        "monitoring",
        "127.0.0.1:8080",
        "127.0.0.1:9100",
        "Forwards listen on 127.0.0.1 only. They stop when the app quits.",
    ] {
        assert!(shown(&h, text), "{text} is not on the screen");
    }
}

#[test]
fn each_row_says_how_long_it_has_been_open() {
    // derived: the demo opens the forwards 12 minutes, 4 minutes and one hour before the clock;
    // kubectl's HumanDuration prints 12m, 4m and (minutes under three hours) 60m.
    let h = forwards();
    for age in ["12m", "4m", "60m"] {
        assert!(h.query_all_by_label(age).next().is_some(), "{age}");
    }
}

#[test]
fn states_are_the_engines_words_and_a_reconnecting_forward_has_no_url() {
    // derived: SCREENS.forwards: "Active" and "Reconnecting, pod restarted". A forward that is
    // not listening has no address to copy or open (the buttons are off), but can be stopped.
    let h = forwards();
    assert_eq!(h.query_all_by_label("Active").count(), 2);
    h.get_by_label("Reconnecting, pod restarted");
    for verb in ["Copy URL", "Open"] {
        let name = format!("{verb} svc/metrics-relay");
        let reconnecting = h.get_by_label(&name);
        assert!(reconnecting.accesskit_node().is_disabled(), "{verb}");
        let name = format!("{verb} svc/checkout-api");
        let active = h.get_by_label(&name);
        assert!(!active.accesskit_node().is_disabled(), "{verb}");
    }
    assert!(
        !h.get_by_label("Stop svc/metrics-relay")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn stop_stops_the_forward_and_remove_takes_it_off_the_list() {
    // derived: plan, Port forwards: "can be stopped"; a stopped forward stays listed until
    // forgotten (`Api::forget_forward`).
    let mut h = forwards();
    h.get_by_label("Stop pod/fraud-score-0").click();
    h.run_steps(3);
    h.get_by_label("Stopped");
    assert_eq!(h.query_all_by_label("Active").count(), 1);
    assert!(h.query_by_label("Stop pod/fraud-score-0").is_none());
    h.get_by_label("Remove pod/fraud-score-0").click();
    h.run_steps(3);
    assert!(!shown(&h, "pod/fraud-score-0"));
    assert!(shown(&h, "2 forwards across all clusters"));
}

#[test]
fn copy_url_puts_the_engines_url_on_the_clipboard() {
    // derived: `ForwardSummary::url`, "http://127.0.0.1:8080" for the mock's first row.
    let mut h = forwards();
    h.get_by_label("Copy URL svc/checkout-api").click();
    h.run_steps(1);
    let copied = h.output().platform_output.commands.iter().any(|command| {
        matches!(command, egui::OutputCommand::CopyText(text) if text == "http://127.0.0.1:8080")
    });
    assert!(copied);
    h.run_steps(2);
    h.get_by_label("Copied svc/checkout-api");
}

#[test]
fn open_asks_the_system_to_open_the_url() {
    // derived: `ForwardSummary::url` for the mock's second row.
    let mut h = forwards();
    h.get_by_label("Open pod/fraud-score-0").click();
    h.run_steps(1);
    let opened = h.output().platform_output.commands.iter().any(|command| {
        matches!(command, egui::OutputCommand::OpenUrl(open) if open.url == "http://127.0.0.1:9100")
    });
    assert!(opened);
}

#[test]
fn new_forward_opens_a_form_with_no_confirmation_wording() {
    // derived: FORMS.forward: "New port forward", Remote port, Local port, "Start forward",
    // "Listens on 127.0.0.1 only"; a forward is not a cluster change (plan), so no dry run or
    // typed name appears.
    let mut h = forwards();
    open_dialog(&mut h);
    for text in [
        "New port forward",
        "Remote port",
        "Local port",
        "Start forward",
        "Listens on 127.0.0.1 only",
    ] {
        assert!(shown(&h, text), "{text} is not on the screen");
    }
    assert!(!shown(&h, "Dry run"));
}

#[test]
fn start_with_empty_fields_shows_the_problems_inline_and_starts_nothing() {
    // derived: the form's checks (form.rs): a name and a remote port are required.
    let mut h = forwards();
    open_dialog(&mut h);
    h.get_by_label("Start forward").click();
    h.run_steps(3);
    assert!(shown(&h, "Enter the name of the service."));
    assert!(shown(&h, "Enter the port to forward to."));
    assert!(shown(&h, "Enter the name of the namespace."));
    assert!(shown(&h, "3 forwards across all clusters"));
}

#[test]
fn a_port_out_of_range_and_a_taken_local_port_are_named() {
    // derived: TCP ports are 1 to 65535; the demo holds 127.0.0.1:8080 for svc/checkout-api.
    let mut h = forwards();
    open_dialog(&mut h);
    type_into(&mut h, "Remote port", "70000");
    type_into(&mut h, "Local port", "8080");
    h.run_steps(2);
    h.get_by_label("Start forward").click();
    h.run_steps(3);
    assert!(shown(&h, "Ports go from 1 to 65535."));
    assert!(shown(&h, "Port 8080 is used by svc/checkout-api."));
}

#[test]
fn a_valid_form_starts_a_forward_and_closes() {
    // derived: plan: `start_forward` returns at once and the OS picks the port when none is
    // given; the new row is a fourth one, for the service of the demo's `forward_pods`.
    let mut h = forwards();
    open_dialog(&mut h);
    type_into(&mut h, "Namespace", "checkout");
    type_into(&mut h, "Service name", "checkout-api");
    type_into(&mut h, "Remote port", "80");
    h.get_by_label("Start forward").click();
    wait_until(&mut h, "a fourth forward", |h| {
        has_label(h, "4 forwards across all clusters")
    });
    assert!(!shown(&h, "New port forward"));
    wait_until(&mut h, "it to be active", |h| {
        h.query_all_by_label("Active").count() == 3
    });
}

#[test]
fn escape_closes_only_the_dialog() {
    // derived: the dialog is a modal; Esc closes it and the screen stays.
    let mut h = forwards();
    open_dialog(&mut h);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!shown(&h, "New port forward"));
    assert!(shown(&h, "svc/checkout-api"));
}

#[test]
fn the_keys_of_the_screens_wait_for_the_dialog() {
    // derived: keymap rule that a modal holds the Go keys; focus is on a button, not a field.
    let mut h = forwards();
    open_dialog(&mut h);
    h.get_by_label("Forward to a pod").click();
    h.run_steps(2);
    h.key_press(egui::Key::P);
    h.run_steps(3);
    assert!(shown(&h, "New port forward"));
    assert!(!shown(&h, "Live, watching 17 pods"));
}

#[test]
fn a_dialog_made_in_one_context_closes_when_another_opens() {
    // derived: rule A5; a form names a target of the context it was opened in.
    let mut h = forwards();
    open_dialog(&mut h);
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    open_dialog(&mut h);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    h.run_steps(4);
    assert!(!shown(&h, "New port forward"));
}

#[test]
fn text_fields_are_text_inputs() {
    let mut h = forwards();
    open_dialog(&mut h);
    assert_eq!(h.query_all_by_role(Role::TextInput).count(), 4);
}

// ---- the form on its own ----

fn context() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn filled(name: &str, remote: &str, local: &str) -> Form {
    let mut form = Form::new(context(), Some("checkout"));
    form.name = name.to_owned();
    form.remote = remote.to_owned();
    form.local = local.to_owned();
    form
}

#[test]
fn a_filled_form_makes_the_request() {
    // derived: the target is the service in the namespace, in the form's context; an empty local
    // port is `None` (the OS picks).
    let request = filled("checkout-api", "80", "").request(&[]);
    let request = request.expect("a request");
    assert_eq!(request.remote_port, 80);
    assert_eq!(request.local_port, None);
    assert_eq!(request.target.kind, ResourceKind::Service);
    assert_eq!(request.target.namespace.as_deref(), Some("checkout"));
    assert_eq!(request.target.context, context());
    let mut pod = filled("fraud-score-0", "9100", "9101");
    pod.kind = TargetKind::Pod;
    let request = pod.request(&[]).expect("a request");
    assert_eq!(request.target.kind, ResourceKind::Pod);
    assert_eq!(request.local_port, Some(9101));
}

#[test]
fn ports_must_be_1_to_65535() {
    // derived: TCP port numbers are 16 bits and 0 is not forwardable (`check_request` refuses 0).
    for text in ["0", "65536", "99999"] {
        assert!(filled("a", text, "").remote_problem().is_some(), "{text}");
        assert!(
            filled("a", "80", text).local_problem(&[]).is_some(),
            "{text}"
        );
    }
    for text in ["1", "80", "65535"] {
        assert!(filled("a", text, "").remote_problem().is_none(), "{text}");
    }
    assert!(filled("a", "", "").remote_problem().is_some());
    assert!(filled("a", "80", "").local_problem(&[]).is_none());
}

#[test]
fn digits_only_and_at_most_five() {
    let mut form = filled("a", "8o80x1234567", "-1");
    form.sanitize();
    assert_eq!(form.remote, "88012");
    assert_eq!(form.local, "1");
}

#[test]
fn names_follow_the_dns_1123_rule() {
    // derived: kubernetes.io/docs/concepts/overview/working-with-objects/names/ (read
    // 2026-11-29): lowercase alphanumerics, '-' and '.', starting and ending alphanumeric.
    for good in ["checkout-api", "fraud-score-0", "a", "my.pod-1"] {
        assert!(filled(good, "80", "").name_problem().is_none(), "{good}");
    }
    for bad in ["", "Checkout", "-api", "api-", "a b", "api_1", ".x"] {
        assert!(filled(bad, "80", "").name_problem().is_some(), "{bad}");
    }
}

#[test]
fn a_taken_port_names_the_forward_that_holds_it() {
    let summary = |id: u64, state: ForwardState, requested: Option<u16>| ForwardSummary {
        id: ForwardId(id),
        target: ObjectRef {
            context: context(),
            namespace: Some("checkout".to_owned()),
            kind: ResourceKind::Service,
            name: format!("svc-{id}"),
        },
        remote_port: 80,
        requested_local_port: requested,
        state,
        held_local: None,
        opened_at: std::time::UNIX_EPOCH,
    };
    let active = ForwardState::Active {
        local: SocketAddr::from(([127, 0, 0, 1], 8080)),
        pod: "p".to_owned(),
    };
    let failed = ForwardState::Failed(QueryError {
        kind: QueryErrorKind::Other,
        target: kubecortex_core::Target {
            context: context(),
            namespace: None,
            kind: "Service".to_owned(),
            name: None,
        },
        message: "address in use".to_owned(),
    });
    let rows = [
        summary(1, active, None),
        summary(2, ForwardState::Stopped, Some(9000)),
        summary(3, failed, Some(9001)),
        summary(
            4,
            ForwardState::Reconnecting {
                reason: "pod restarted".to_owned(),
            },
            Some(9090),
        ),
    ];
    // An active forward holds its bound port, a reconnecting one keeps the port it asked for;
    // stopped and failed ones hold nothing.
    let taken = taken_ports(&rows);
    assert_eq!(
        taken,
        vec![
            (8080, "svc/svc-1".to_owned()),
            (9090, "svc/svc-4".to_owned())
        ]
    );
    assert_eq!(
        filled("a", "80", "9090").local_problem(&taken).as_deref(),
        Some("Port 9090 is used by svc/svc-4.")
    );
    assert!(filled("a", "80", "9000").local_problem(&taken).is_none());
}
