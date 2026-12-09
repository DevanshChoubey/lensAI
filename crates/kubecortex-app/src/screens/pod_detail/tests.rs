//! The detail screen over `FixtureBackend` (rule E4: no network, no wall clock). Rows are
//! fictional (rule E7).
//!
//! provenance: derived from `design/mock/index.html` (contract, rule F5: `detailPane`) and rules
//! A1, A2, A3, D4, D10. The fixture's values are the mock's: kubecortex-api's `demo_detail.rs` states
//! them (`CrashLoopBackOff` pod `payments-gateway-66b4d7c8f-lm5sd`, 17 restarts, 52m old, last
//! ended with `Error`, exit code 1, two minutes before the fixture epoch). Ages are kubectl's
//! `HumanDuration` by hand: under two minutes it counts seconds (60 s is `60s`), then whole
//! minutes (120 s is `2m`, 180 s is `3m`).

use super::{DetailTab, DetailView, PodDetailEvent, PodDetailScreen, Read, ReadState};
use crate::app::App;
use crate::app::tests::{TestClock, harness_sized, has_label, wait_until};
use crate::shell::ClockZone;
use crate::theme::Theme;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use kubecortex_api::{
    Api, BoxFuture, ClusterBackend, FixtureBackend, LogRequest, LogSink, Scenario, WatchSink,
    fixture_epoch,
};
use kubecortex_core::{
    Action, ActionOutcome, Clock, ContextId, DeploymentRow, DryRun, EventRow, NamespaceRow,
    NodeRow, ObjectRef, PodDetail, PodRow, QueryError, QueryErrorKind, QueryResult, ReadScope,
    ResourceKind, Target,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

type AppHarness = Harness<'static, App>;

pub(super) const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);
pub(super) const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";

/// Opens `staging-eu` (Alt+2) and its Pods screen on the demo fixtures.
fn staging_pods() -> (AppHarness, Arc<TestClock>) {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, clock) = harness_sized(backend, WIDE);
    open_staging_pods(&mut h);
    (h, clock)
}

pub(super) fn open_staging_pods(h: &mut AppHarness) {
    wait_until(h, "the context list", |h| has_label(h, "Pick a context"));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry in the sidebar or tab bar")
        .click();
    wait_until(h, "live pods", |h| has_label(h, "Live, watching 17 pods"));
}

/// Selects the gateway pod and presses Enter, as the user does.
fn open_gateway(h: &mut AppHarness) {
    h.get_by_label(GATEWAY).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_until(h, "the detail", |h| has_label(h, "Collapse"));
}

fn open_tab(h: &mut AppHarness, tab: &str) {
    h.get_by_label(&format!("{tab} tab")).click();
    h.run_steps(2);
}

#[test]
fn enter_on_a_selected_pod_opens_its_detail_and_esc_goes_back() {
    let (mut h, _clock) = staging_pods();
    assert_eq!(h.state().open_detail(), None);
    open_gateway(&mut h);
    assert_eq!(h.state().open_detail(), Some(("payments", GATEWAY)));
    // The header: where the pod is, its name and the backend's status word and counts.
    h.get_by_label("Pod in");
    wait_until(&mut h, "the pod read", |h| has_label(h, "0/1 ready, 17"));
    h.get_by_label_contains("0/1 ready, 17 restarts, 52m");
    // derived: the owner's feedback and the mock's Esc rule (expanded to pane to closed): the
    // first Esc leaves the pane beside the list, the second closes it.
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().open_detail(), Some(("payments", GATEWAY)));
    h.get_by_label("Close pod");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().open_detail(), None);
    h.get_by_label("Live, watching 17 pods");
}

#[test]
fn double_clicking_a_row_opens_its_detail() {
    let (mut h, _clock) = staging_pods();
    // The harness steps frames 250 ms apart, so a double click needs a wider window than egui's
    // 300 ms. Let the earlier click (on the sidebar) age out first, or the second click on the
    // row would count as a triple click.
    h.run_steps(16);
    h.ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 1.0);
    h.get_by_label(GATEWAY).click();
    h.step();
    h.get_by_label(GATEWAY).click();
    h.step();
    h.run_steps(2);
    assert_eq!(h.state().open_detail(), Some(("payments", GATEWAY)));
}

#[test]
fn the_overview_shows_each_containers_state_and_its_last_termination() {
    let (mut h, _clock) = staging_pods();
    open_gateway(&mut h);
    wait_until(&mut h, "the pod read", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.get_by_label("gateway");
    h.get_by_label("registry.example.com/payments-gateway:7.0.0");
    h.get_by_label("Waiting");
    h.get_by_label_contains(&format!(
        "CrashLoopBackOff: back-off 5m0s restarting failed container=gateway pod={GATEWAY}_payments"
    ));
    h.get_by_label("Ready: no. Restarts: 17.");
    // The fixture's last termination: Error, exit code 1, finished two minutes before the
    // epoch the test clock stands at (120 s is `2m`).
    h.get_by_label("Last termination: Error, exit code 1, finished 2m ago");
    // Status facts from PodDetail.
    h.get_by_label("10.42.1.34");
    h.get_by_label("Burstable");
    h.get_by_label("ReplicaSet payments-gateway-66b4d7c8f");
    // Since Wave 25 the rest is the whole object's: conditions in a table, labels in two columns.
    wait_until(&mut h, "the whole pod", |h| has_label(h, "Not set:"));
    // The service account, and the `app` label.
    assert_eq!(h.get_all_by_label("payments-gateway").count(), 2);
    // Conditions, as the server sent them, with their reasons.
    h.get_by_label("PodScheduled");
    let unready = "ContainersNotReady: containers with unready status: [gateway]";
    assert_eq!(
        h.get_all_by_label(unready).count(),
        2,
        "Ready, ContainersReady"
    );
    // Labels and annotations are values, not blanks.
    h.get_by_label("team");
    h.get_by_label("payments-core");
    h.get_by_label("Annotations").scroll_to_me();
    h.run_steps(3);
    h.get_by_label("Annotations").click();
    h.run_steps(3);
    h.get_by_label("prometheus.io/scrape");
}

#[test]
fn a_pod_with_two_containers_lists_both_with_their_states() {
    let (mut h, _clock) = staging_pods();
    h.get_by_label("checkout-api-7d9f8c6b5-2xkqp").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_until(&mut h, "the pod read", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.get_by_label("api");
    h.get_by_label("proxy");
    // The header pill, the Phase fact, and one pill per container.
    assert_eq!(h.get_all_by_label("Running").count(), 4);
    assert_eq!(h.get_all_by_label_contains("Started 3h12m ago.").count(), 2);
}

#[test]
fn a_container_with_no_state_says_the_server_reported_none() {
    let (mut h, _clock) = staging_pods();
    h.get_by_label("fraud-score-1").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_until(&mut h, "the pod read", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.get_by_label("The server reported no state for this container.");
    h.get_by_label("not assigned yet");
    h.get_by_label_contains("0/4 nodes are available");
}

#[test]
fn the_yaml_tab_shows_the_text_as_received_with_line_numbers() {
    let (mut h, _clock) = staging_pods();
    open_gateway(&mut h);
    open_tab(&mut h, "YAML");
    wait_until(&mut h, "the yaml read", |h| has_label(h, "apiVersion"));
    // kubecortex-api's fixture YAML starts with these lines (demo_detail.rs `render_yaml`).
    h.get_by_label("apiVersion: v1");
    h.get_by_label("kind: Pod");
    h.get_by_label(&format!("  name: {GATEWAY}"));
    h.get_by_label("  namespace: payments");
    h.get_by_label("1");
    h.get_by_label("2");
    h.get_by_label("Copy");
    h.get_by_label_contains("Read only.");
}

#[test]
fn the_events_tab_shows_only_this_pods_events_with_a_warning_pill_and_ages() {
    let (mut h, _clock) = staging_pods();
    open_gateway(&mut h);
    open_tab(&mut h, "Events");
    wait_until(&mut h, "the events", |h| {
        has_label(h, "Live, watching 2 events")
    });
    h.get_by_label("Warning");
    h.get_by_label("BackOff");
    h.get_by_label("Back-off restarting failed container gateway");
    h.get_by_label("\u{d7}212");
    // The BackOff event was last seen one minute before the epoch: 60 s is `60s` (under two
    // minutes kubectl counts seconds). The Normal one, three minutes: `3m`.
    h.get_by_label("60s");
    h.get_by_label("Normal");
    h.get_by_label("Pulled");
    h.get_by_label("3m");
    // Events about other pods in the fixture are not shown.
    assert!(!has_label(&h, "ledger-sync"));
    assert!(!has_label(&h, "FailedScheduling"));
    // Column headers.
    for header in ["Type", "Reason", "Message", "Count", "Last seen"] {
        h.get_by_label(header);
    }
}

#[test]
fn the_read_is_a_snapshot_that_says_how_old_it_is_and_refresh_reads_again() {
    let (mut h, clock) = staging_pods();
    open_gateway(&mut h);
    wait_until(&mut h, "the pod read", |h| {
        has_label(h, "Pod: snapshot, read 0s ago")
    });
    clock.advance(12);
    h.run_steps(2);
    h.get_by_label_contains("Pod: snapshot, read 12s ago");
    h.get_by_label("Refresh").click();
    wait_until(&mut h, "the second read", |h| {
        has_label(h, "Pod: snapshot, read 0s ago")
    });
}

#[test]
fn a_context_without_detail_says_unsupported_for_the_pod_and_the_yaml() {
    // kind-dev (Alt+1) scripts no pod detail: the fixture answers Unsupported (the coordinator's
    // brief and fixture_backend/io.rs `get_pod`).
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let (mut h, _clock) = harness_sized(backend, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry")
        .click();
    wait_until(&mut h, "live pods", |h| {
        h.query_by_label("hello-web-5d8f7b6c9-4vq2k").is_some()
    });
    h.get_by_label("hello-web-5d8f7b6c9-4vq2k").click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_until(&mut h, "the unsupported state", |h| {
        has_label(h, "Reading this pod is not supported here")
    });
    h.get_by_label_contains("the fixture has no detail for pod default/hello-web-5d8f7b6c9-4vq2k");
    open_tab(&mut h, "YAML");
    h.get_by_label("Reading this pod's YAML is not supported here");
}

/// A clock the tests of a bare screen move by hand.
#[derive(Default)]
struct Tick(std::sync::atomic::AtomicU64);

impl Clock for Tick {
    fn now(&self) -> std::time::SystemTime {
        fixture_epoch() + Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

/// Opens the detail screen for `name` in a bare harness (no app around it), over `backend`.
struct Bare {
    api: Api,
    screen: PodDetailScreen,
    clock: Arc<Tick>,
    events: Vec<PodDetailEvent>,
}

impl Bare {
    fn show(&mut self, ui: &mut egui::Ui) {
        if !crate::test_support::ready(ui.ctx()) {
            return;
        }
        let view = DetailView {
            theme: Theme::light(),
            now: self.clock.now(),
            zone: ClockZone::Utc,
            reduce_motion: true,
            context: None,
        };
        let events = self.screen.show(ui, &view, &self.api);
        self.events.extend(events);
    }
}

fn bare(
    backend: impl ClusterBackend,
    context: &str,
    namespace: &str,
    name: &str,
) -> Harness<'static, Bare> {
    let clock = Arc::new(Tick::default());
    let api = Api::new(Arc::new(backend), clock.clone(), Arc::new(|| {})).expect("a runtime");
    let screen = PodDetailScreen::open(
        &api,
        &ContextId(context.to_owned()),
        namespace,
        name,
        clock.now(),
    );
    Harness::builder().with_size(WIDE).build_ui_state(
        |ui, state: &mut Bare| state.show(ui),
        Bare {
            api,
            screen,
            clock,
            events: Vec::new(),
        },
    )
}

fn wait_bare(
    h: &mut Harness<'static, Bare>,
    what: &str,
    ready: impl Fn(&Harness<'static, Bare>) -> bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        if ready(h) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn bare_has(h: &Harness<'static, Bare>, text: &str) -> bool {
    h.query_by_label_contains(text).is_some()
}

fn demo_bare(name: &str) -> Harness<'static, Bare> {
    bare(
        FixtureBackend::demo_dropping_after(Duration::from_hours(1)),
        "staging-eu",
        "payments",
        name,
    )
}

#[test]
fn delete_returns_the_event_and_changes_nothing_itself() {
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.get_by_label("Delete\u{2026}").click();
    h.run_steps(2);
    let expected = ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Pod,
        name: GATEWAY.to_owned(),
    };
    assert_eq!(h.state().events, vec![PodDetailEvent::Delete(expected)]);
}

#[test]
fn a_container_logs_button_returns_open_logs_for_that_container() {
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.get_by_label("Logs of container gateway").click();
    h.run_steps(2);
    assert_eq!(
        h.state().events,
        vec![PodDetailEvent::OpenLogs {
            container: "gateway".to_owned()
        }]
    );
}

// provenance: derived from `gateway_logs()` in kubecortex-api's `demo_detail.rs`, which is the mock's
// FATAL row: three lines (INFO, WARN, FATAL) and then the server ends the stream. The Logs tab
// used to hold a placeholder; the logs view (task J) replaced it, so this test now states what
// the tab shows instead.
#[test]
fn the_logs_tab_streams_the_pods_log_and_says_when_it_ended() {
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.get_by_label("Logs tab").click();
    wait_bare(&mut h, "the end of the log", |h| {
        h.query_by_label("Stream ended").is_some()
    });
    h.get_by_label("14:06:40.118 INFO  payments-gateway 7.0.0 starting");
    h.get_by_label(
        "14:06:41.002 FATAL dial tcp ledger-db.example.com:5432: connect: connection refused",
    );
    assert_eq!(h.state().screen.tab(), DetailTab::Logs);
}

#[test]
fn an_unscripted_pod_is_unsupported_on_every_tab_never_an_empty_section() {
    // provenance: derived from rule A1; the fixture reports a pod without a script as
    // Unsupported with this reason (fixture_backend/io.rs `get_pod`).
    let mut h = demo_bare("no-such-pod-1");
    wait_bare(&mut h, "the unsupported state", |h| {
        bare_has(h, "Reading this pod is not supported here")
    });
    h.get_by_label_contains(
        "the fixture has no detail for pod payments/no-such-pod-1 on staging-eu",
    );
    h.get_by_label("Status not read");
    h.get_by_label("Not read");
    h.get_by_label("YAML tab").click();
    h.run_steps(2);
    h.get_by_label("Reading this pod's YAML is not supported here");
    h.get_by_label("Events tab").click();
    // The events watch for a pod nothing is about is a live, empty value: it says what it rests on.
    wait_bare(&mut h, "the events state", |h| {
        bare_has(h, "No events about no-such-pod-1")
    });
    h.get_by_label_contains("The watch is connected and found none.");
}

#[test]
fn a_refresh_keeps_the_pod_on_screen_and_says_it_is_reading_again() {
    // provenance: derived from owner decision 5 (docs/plans/wave-18.md) and rule A1 (a view that
    // has data keeps it while it is read again): the pod read is still a value, the new ticket is
    // out, and the line says so.
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    let bare = h.state_mut();
    bare.screen
        .refresh(&bare.api, kubecortex_api::fixture_epoch());
    assert!(
        matches!(
            bare.screen.pod.state,
            ReadState::Done(QueryResult::Value(_))
        ),
        "the shown pod is replaced by nothing"
    );
    assert!(bare.screen.pod.ticket.is_some(), "the new read is out");
    assert!(bare.screen.pod.is_again());
}

#[test]
fn the_line_of_a_pod_read_again_names_when_the_shown_pod_was_read() {
    // provenance: derived from owner decision 5 (docs/plans/wave-18.md): "Reading again", the
    // pod as read 12 s ago (the Tick clock is `fixture_epoch` + 12 s, the read at the epoch).
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    let bare = h.state_mut();
    bare.screen
        .refresh(&bare.api, kubecortex_api::fixture_epoch());
    bare.clock.0.store(12, Ordering::SeqCst);
    let view = DetailView {
        theme: Theme::light(),
        now: bare.clock.now(),
        zone: ClockZone::Utc,
        reduce_motion: true,
        context: None,
    };
    let line = bare.screen.pod_line(&view);
    assert_eq!(
        (line.lead.as_str(), line.rest.as_str()),
        ("Pod: reading again", ", as read 12s ago")
    );
}

fn read_with<T>(result: QueryResult<T>) -> Read<T> {
    Read {
        ticket: None,
        state: ReadState::Done(result),
    }
}

fn error(kind: QueryErrorKind, message: &str) -> QueryError {
    QueryError {
        kind,
        target: Target {
            context: ContextId("staging-eu".to_owned()),
            namespace: Some("payments".to_owned()),
            kind: "Pod".to_owned(),
            name: Some(GATEWAY.to_owned()),
        },
        message: message.to_owned(),
    }
}

#[test]
fn a_forbidden_read_is_the_forbidden_state_and_a_lost_one_is_an_error() {
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.state_mut().screen.pod = read_with(QueryResult::Error(error(
        QueryErrorKind::Forbidden,
        "pods \"x\" is forbidden",
    )));
    h.run_steps(2);
    h.get_by_label("You cannot read this pod here");
    h.get_by_label_contains("RBAC refusal, not an empty object");
    assert!(h.query_by_label("Containers").is_none());

    h.state_mut().screen.pod = Read {
        ticket: None,
        state: ReadState::Lost,
    };
    h.run_steps(2);
    h.get_by_label("The read of this pod stopped before it answered");
}

#[test]
fn every_failure_kind_has_its_own_words() {
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    for (kind, title) in [
        (QueryErrorKind::AuthExpired, "Sign in to this context again"),
        (
            QueryErrorKind::ConnectionFailed,
            "Cannot reach this context",
        ),
        (
            QueryErrorKind::NotServed,
            "This cluster does not serve pods",
        ),
        (
            QueryErrorKind::BadKubeconfig,
            "The kubeconfig entry for this context cannot be used",
        ),
        (QueryErrorKind::Other, "Could not read this pod"),
    ] {
        h.state_mut().screen.pod = read_with(QueryResult::Error(error(kind, "boom")));
        h.run_steps(2);
        h.get_by_label(title);
        h.get_by_label("boom");
    }
}

#[test]
fn a_long_annotation_keeps_its_whole_value_in_the_widget() {
    // The cut is visual (rule: never alter the value). The label's text is the full value.
    let long = format!("{{\"apiVersion\":\"v1\",\"data\":\"{}\"}}", "x".repeat(900));
    let backend = long_annotation_backend(&long);
    let mut h = bare(backend, "lab", "web", "api-1");
    wait_bare(&mut h, "the pod", |h| bare_has(h, "Annotations"));
    // Since Wave 25 a long value starts folded, says its size and opens whole.
    wait_bare(&mut h, "the whole pod", |h| bare_has(h, "Not set:"));
    h.get_by_label("Annotations").click();
    h.run_steps(3);
    h.get_by_label("example.com/last-applied");
    h.get_by_label_contains("Show all (").click();
    h.run_steps(3);
    h.get_by_label(&long);
}

fn long_annotation_backend(value: &str) -> FixtureBackend {
    let info = kubecortex_core::ContextInfo {
        id: ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    };
    let row = PodRow {
        namespace: "web".to_owned(),
        name: "api-1".to_owned(),
        phase: kubecortex_core::PodPhase::Running,
        status: "Running".to_owned(),
        ready: kubecortex_core::ReadyCount { ready: 1, total: 1 },
        restarts: 0,
        node: Some("node-a.example.com".to_owned()),
        created: fixture_epoch().checked_sub(Duration::from_hours(1)),
    };
    let detail = PodDetail {
        row,
        labels: std::collections::BTreeMap::new(),
        annotations: std::collections::BTreeMap::from([(
            "example.com/last-applied".to_owned(),
            value.to_owned(),
        )]),
        containers: Vec::new(),
        conditions: Vec::new(),
        owner: None,
        pod_ip: None,
        qos_class: None,
        service_account: None,
    };
    let scenario = Scenario {
        pod_details: [(("web".to_owned(), "api-1".to_owned()), detail)].into(),
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info, scenario)])
}

#[test]
fn a_pod_with_nothing_to_list_says_so_in_each_section() {
    let backend = long_annotation_backend("v");
    let mut h = bare(backend, "lab", "web", "api-1");
    wait_bare(&mut h, "the pod", |h| bare_has(h, "Annotations"));
    h.get_by_label("The pod spec lists no containers.");
    // Since Wave 25 one line names everything that is empty.
    wait_bare(&mut h, "the whole pod", |h| bare_has(h, "Not set:"));
    h.get_by_label_contains("Not set: labels, conditions, finalizers.");
    h.get_by_label("not assigned yet");
    h.get_by_label("no controller");
}

// provenance: derived from rule D4 (switching context cancels streams). The spy wraps the
// fixture backend and records when the events watch's future is dropped.
struct Spy {
    inner: FixtureBackend,
    events_dropped: Arc<AtomicBool>,
}

struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl ClusterBackend for Spy {
    kubecortex_api::delegate_wave4_reads!(self, inner);
    kubecortex_api::delegate_reveal!(self, inner);
    kubecortex_api::delegate_wave5!(self, inner);
    kubecortex_api::delegate_wave6!(self, inner);

    fn list_contexts(
        &self,
    ) -> Result<Vec<kubecortex_core::ContextInfo>, kubecortex_api::BackendError> {
        self.inner.list_contexts()
    }
    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        self.inner.watch_namespaces(context, sink)
    }
    fn watch_pods(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture {
        self.inner.watch_pods(context, scope, sink)
    }
    fn prepare(
        &self,
        action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        self.inner.prepare(action, target)
    }
    fn execute(
        &self,
        action: &Action,
        target: &ObjectRef,
        resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        self.inner.execute(action, target, resource_version)
    }
    fn get_pod(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>> {
        self.inner.get_pod(context, namespace, name)
    }
    fn get_yaml(&self, target: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        self.inner.get_yaml(target)
    }
    fn watch_events(
        &self,
        context: ContextId,
        scope: ReadScope,
        involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        let guard = DropFlag(Arc::clone(&self.events_dropped));
        let inner = self.inner.watch_events(context, scope, involved, sink);
        Box::pin(async move {
            let _guard = guard;
            inner.await;
        })
    }
    fn watch_deployments(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<DeploymentRow>,
    ) -> BoxFuture {
        self.inner.watch_deployments(context, scope, sink)
    }

    fn watch_nodes(&self, context: ContextId, sink: WatchSink<NodeRow>) -> BoxFuture {
        self.inner.watch_nodes(context, sink)
    }

    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        self.inner.stream_logs(request, sink)
    }
}

fn spied_app() -> (AppHarness, Arc<AtomicBool>) {
    let dropped = Arc::new(AtomicBool::new(false));
    let backend = Spy {
        inner: FixtureBackend::demo_dropping_after(Duration::from_hours(1)),
        events_dropped: Arc::clone(&dropped),
    };
    let clock = Arc::new(Tick::default());
    let app = App::new(Arc::new(backend), clock, Arc::new(|| {})).with_zone(ClockZone::Utc);
    let h = Harness::builder().with_size(WIDE).build_ui_state(
        |ui, app: &mut App| {
            if crate::test_support::ready(ui.ctx()) {
                app.show(ui);
            }
        },
        app,
    );
    (h, dropped)
}

#[test]
fn switching_context_closes_the_detail_and_drops_the_events_watch() {
    let (mut h, dropped) = spied_app();
    open_staging_pods(&mut h);
    open_gateway(&mut h);
    assert!(h.state().open_detail().is_some());
    assert!(
        !dropped.load(Ordering::SeqCst),
        "the watch runs while the detail is shown"
    );
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    crate::app::tests::wait_ring(&mut h, "kind-dev", "live"); // derived: Wave 28 mock
    assert_eq!(h.state().open_detail(), None);
    wait_until(&mut h, "the watch to stop", |_| {
        dropped.load(Ordering::SeqCst)
    });
}

#[test]
fn leaving_the_pods_screen_closes_the_detail_and_drops_the_events_watch() {
    let (mut h, dropped) = spied_app();
    open_staging_pods(&mut h);
    open_gateway(&mut h);
    // derived: the expanded pane's Collapse button returns to list plus pane; the pane's close button then
    // drops the detail and its watch.
    h.get_by_label("Collapse").click();
    h.run_steps(3);
    assert!(h.state().open_detail().is_some());
    h.get_by_label("Close pod").click();
    wait_until(&mut h, "the watch to stop", |_| {
        dropped.load(Ordering::SeqCst)
    });
    assert_eq!(h.state().open_detail(), None);
}

// provenance: derived from the coordinator's brief and rule A4: Delete in the detail header opens
// the confirmation naming the target and the effect; nothing is deleted by the click itself.
#[test]
fn delete_in_the_detail_header_opens_the_confirmation_dialog() {
    let (mut h, _clock) = staging_pods();
    open_gateway(&mut h);
    h.get_by_label("Delete\u{2026}").click();
    wait_until(&mut h, "the dialog", |h| has_label(h, "Delete pod?"));
    let effect = format!("Deletes pod {GATEWAY} in payments on staging-eu.");
    wait_until(&mut h, "the effect", |h| has_label(h, &effect));
}

// provenance: derived. The fixture's gateway waits in CrashLoopBackOff, its last termination was
// exit code 1, and the pod row says 17 restarts, so the notice's words follow from those fields.
#[test]
fn a_crash_looping_container_gets_the_notice_above_status() {
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.get_by_label("Container gateway keeps crashing");
    h.get_by_label("Exit code 1, 17 restarts");
}

#[test]
fn the_l_key_and_the_logs_button_open_logs_and_y_shows_the_yaml() {
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.key_press(egui::Key::L);
    h.run_steps(2);
    assert_eq!(h.state().screen.tab(), DetailTab::Logs);
    assert_eq!(
        h.state().events,
        vec![PodDetailEvent::OpenLogs {
            container: "gateway".to_owned()
        }]
    );
    h.key_press(egui::Key::Y);
    h.run_steps(2);
    assert_eq!(h.state().screen.tab(), DetailTab::Yaml);
}

#[test]
fn the_pods_bar_offers_esc_close_beside_the_pane_and_esc_back_when_expanded() {
    // derived: the mock's hint bar (design/mock/index.html, `Esc Close` chip with a pane open;
    // NOTES.md, Object side pane) and the owner's expand rule.
    let (mut h, _clock) = staging_pods();
    h.run_steps(3);
    // Wave 19 U24: with no row selected there is nothing for Esc to close.
    assert!(h.query_by_label("Esc: Close").is_none());
    open_gateway(&mut h);
    h.get_by_label("Esc: Back");
    assert!(h.query_by_label("Esc: Close").is_none());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.get_by_label("Esc: Close");
}

#[test]
fn the_expanded_page_has_no_crumb_title_or_back_button() {
    // derived: the mock's expanded page (`.expanded-page`) starts with the pane bar and the
    // pod's own header; it has no "Pods / ns" crumb and no second title above it.
    let (mut h, _clock) = staging_pods();
    open_gateway(&mut h);
    h.get_by_label("Collapse");
    assert!(h.query_by_label_contains("Pods / ").is_none());
    assert!(h.query_by_label("Back to Pods").is_none());
}

#[test]
fn while_the_pod_is_first_read_the_buttons_are_disabled_with_their_reason_and_bars_stand_in() {
    // provenance: derived from owner decision 4 (docs/plans/wave-18.md): real buttons drawn
    // disabled, hover text "Available once the pod has been read"; and rule A1: the pane names
    // the pod that was clicked, but its status and facts are bars until they are read.
    let mut h = demo_bare(GATEWAY);
    wait_bare(&mut h, "the pod", |h| {
        h.query_by_label("Containers").is_some()
    });
    h.state_mut().screen.pod = Read {
        ticket: None,
        state: ReadState::Pending,
    };
    h.run_steps(3);
    // The request's own words stay: the kind, the namespace and the name.
    h.get_by_label(GATEWAY);
    h.get_by_label("Pod in");
    h.get_by_label("Loading this pod from this context");
    assert!(h.query_by_label("Containers").is_none());
    assert!(h.query_by_label_contains("ready,").is_none());
    for name in [
        "Logs",
        "Shell",
        "Forward",
        "Edit",
        "Evict\u{2026}",
        "Delete\u{2026}",
    ] {
        assert!(
            h.get_by_label(name).accesskit_node().is_disabled(),
            "{name}"
        );
    }
    h.get_by_label("Logs").hover();
    h.run_steps(3);
    h.get_by_label("Available once the pod has been read");
}
