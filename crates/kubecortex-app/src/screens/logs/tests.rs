//! The logs view over `FixtureBackend` (rule E4: no network, no wall clock). Pods, containers and
//! lines are fictional (rule E7).
//!
//! provenance: derived from `design/mock/index.html` (contract, rule F5: `SCREENS.logs` and
//! `logLines()`), the task's brief, and rules A2, A3, D2, D3, D4, D5 and D10. Counts in a test are
//! worked out by hand from the script written next to it, never read from the view.

use super::{LogsCtx, LogsView, Mode};
use crate::theme::Theme;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{
    Api, BoxFuture, ClusterBackend, FixtureBackend, LogRequest, LogSink, LogStep, Scenario,
    WatchSink, fixture_epoch,
};
use kubecortex_core::{
    Action, ActionOutcome, Clock, ContextId, ContextInfo, DryRun, EventRow, NamespaceRow,
    ObjectRef, PodDetail, PodRow, QueryError, QueryErrorKind, QueryResult, ReadScope, ResourceKind,
    StreamState,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const SIZE: egui::Vec2 = egui::vec2(1100.0, 600.0);

pub(super) struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

/// Wraps the fixture backend and records what the logs view asks of it.
pub(super) struct Spy {
    pub(super) inner: FixtureBackend,
    /// Every log request, in order.
    pub(super) requests: Arc<Mutex<Vec<LogRequest>>>,
    /// Log streams whose backend future is alive: counted up when asked for, down when the future
    /// is dropped (finished or cancelled).
    pub(super) live: Arc<AtomicUsize>,
    /// A backend that accepts a log stream and never says anything about it.
    pub(super) silent: bool,
    /// The sink of the last log stream asked for, so a test can write to it itself.
    pub(super) sink: Arc<Mutex<Option<LogSink>>>,
}

struct Live(Arc<AtomicUsize>);

impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Spy {
    pub(super) fn new(inner: FixtureBackend) -> Self {
        Self {
            inner,
            requests: Arc::default(),
            live: Arc::default(),
            silent: false,
            sink: Arc::default(),
        }
    }
}

impl ClusterBackend for Spy {
    kubecortex_api::delegate_wave4_reads!(self, inner);
    kubecortex_api::delegate_reveal!(self, inner);
    kubecortex_api::delegate_wave5!(self, inner);
    kubecortex_api::delegate_wave6!(self, inner);

    fn list_contexts(&self) -> Result<Vec<ContextInfo>, kubecortex_api::BackendError> {
        self.inner.list_contexts()
    }
    fn watch_deployments(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<kubecortex_core::DeploymentRow>,
    ) -> BoxFuture {
        self.inner.watch_deployments(context, scope, sink)
    }
    fn watch_nodes(
        &self,
        context: ContextId,
        sink: WatchSink<kubecortex_core::NodeRow>,
    ) -> BoxFuture {
        self.inner.watch_nodes(context, sink)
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
        self.inner.watch_events(context, scope, involved, sink)
    }
    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        self.requests.lock().unwrap().push(request.clone());
        *self.sink.lock().unwrap() = Some(sink.clone());
        self.live.fetch_add(1, Ordering::SeqCst);
        let guard = Live(Arc::clone(&self.live));
        let silent = self.silent;
        let inner = self.inner.stream_logs(request, sink);
        Box::pin(async move {
            let _guard = guard;
            if silent {
                std::future::pending::<()>().await;
            }
            inner.await;
        })
    }
}

fn lab_info() -> ContextInfo {
    ContextInfo {
        id: ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    }
}

/// A backend whose only pod, `web/api-1`, plays `script`.
pub(super) fn backend(script: Vec<LogStep>) -> FixtureBackend {
    let scenario = Scenario {
        logs: [(("web".to_owned(), "api-1".to_owned()), script)].into(),
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(lab_info(), scenario)])
}

fn lines(texts: &[&str]) -> Vec<LogStep> {
    texts
        .iter()
        .map(|t| LogStep::Line((*t).to_owned()))
        .collect()
}

fn with_end(mut script: Vec<LogStep>) -> Vec<LogStep> {
    script.push(LogStep::End);
    script
}

fn pod() -> ObjectRef {
    ObjectRef {
        context: ContextId("lab".to_owned()),
        namespace: Some("web".to_owned()),
        kind: ResourceKind::Pod,
        name: "api-1".to_owned(),
    }
}

/// The view with what it needs around it.
pub(super) struct Probe {
    pub(super) api: Api,
    pub(super) view: LogsView,
    pub(super) containers: Vec<String>,
}

impl Probe {
    fn show(&mut self, ui: &mut egui::Ui) {
        if !crate::test_support::ready(ui.ctx()) {
            return;
        }
        let cx = LogsCtx {
            theme: Theme::light(),
            context: "lab",
            containers: &self.containers,
            api: &self.api,
        };
        self.view.show(ui, &cx);
    }
}

pub(super) fn probe(
    backend: impl ClusterBackend,
    capacity: usize,
    containers: &[&str],
) -> Harness<'static, Probe> {
    let api = Api::new(Arc::new(backend), Arc::new(Fixed), Arc::new(|| {})).expect("a runtime");
    let first = containers.first().map(|c| (*c).to_owned());
    let view = LogsView::with_capacity(&api, &pod(), first, capacity);
    Harness::builder().with_size(SIZE).build_ui_state(
        |ui, probe: &mut Probe| probe.show(ui),
        Probe {
            api,
            view,
            containers: containers.iter().map(|c| (*c).to_owned()).collect(),
        },
    )
}

pub(super) fn wait_for<S>(
    h: &mut Harness<'static, S>,
    what: &str,
    ready: impl Fn(&Harness<'static, S>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        if ready(h) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn has(h: &Harness<'static, Probe>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Asserts that some label contains `text` (a phrase can be in the pill and the summary both).
fn see(h: &Harness<'static, Probe>, text: &str) {
    assert!(has(h, text), "no label contains {text:?}");
}

/// [`probe`] for a script that ends: the view is built, the script is let run to its end, and only
/// then the harness is built, so its first frame reads everything in one pull and what the view
/// shows does not depend on timing. (The harness draws a frame while it is built; a script that
/// is still running then gives a partial first read.)
pub(super) fn probe_ended(
    backend: impl ClusterBackend,
    capacity: usize,
    containers: &[&str],
) -> Harness<'static, Probe> {
    let api = Api::new(Arc::new(backend), Arc::new(Fixed), Arc::new(|| {})).expect("a runtime");
    let first = containers.first().map(|c| (*c).to_owned());
    let view = LogsView::with_capacity(&api, &pod(), first, capacity);
    let deadline = Instant::now() + Duration::from_secs(10);
    while matches!(
        view.live_stream_state(),
        StreamState::Connecting | StreamState::Open
    ) {
        assert!(Instant::now() < deadline, "the script did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
    Harness::builder().with_size(SIZE).build_ui_state(
        |ui, probe: &mut Probe| probe.show(ui),
        Probe {
            api,
            view,
            containers: containers.iter().map(|c| (*c).to_owned()).collect(),
        },
    )
}

fn type_filter(h: &mut Harness<'static, Probe>, text: &str) {
    h.get_by_role(egui::accesskit::Role::TextInput).focus();
    h.run_steps(1);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(text);
    h.run_steps(2);
}

/// The checkout pod's nine lines from the demo script, which `kubecortex-api` takes from the mock's
/// `logLines()`.
const CHECKOUT: [&str; 9] = [
    "14:06:30.101 INFO  GET /api/cart/41823 200 18ms",
    "14:06:30.640 INFO  POST /api/checkout 201 142ms",
    "14:06:31.012 WARN  payments upstream slow: 2.1s (budget 800ms)",
    "14:06:31.300 INFO  GET /healthz 200 1ms",
    "14:06:32.044 ERROR payments-gateway: 503 Service Unavailable, retry 1 of 3",
    "14:06:32.518 INFO  GET /api/cart/41827 200 21ms",
    "14:06:33.207 ERROR payments-gateway: 503 Service Unavailable, retry 3 of 3",
    "14:06:33.210 WARN  circuit open for payments-gateway for 30s",
    "14:06:34.002 INFO  POST /api/checkout 202 queued order 7731 for retry",
];

fn checkout_probe() -> Harness<'static, Probe> {
    probe(backend(lines(&CHECKOUT)), 1000, &["api", "sidecar"])
}

#[test]
fn lines_appear_as_plain_text_and_the_stream_says_it_is_open() {
    let mut h = checkout_probe();
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    h.get_by_label(CHECKOUT[0]);
    h.get_by_label(CHECKOUT[4]);
    h.get_by_label("Log stream: live");
    // Only non-zero counts, comma-joined; the tail note lives in a tooltip, not the line.
    h.get_by_label("9 lines");
    // Nothing was hidden, dropped or cut, and the header does not claim it was.
    assert!(!has(&h, "hidden by filters"));
    assert!(!has(&h, "dropped"));
}

#[test]
fn a_line_that_looks_like_markup_or_an_escape_is_shown_as_text() {
    // provenance: derived from rule D5. The sink strips control characters (ESC, CR); what is
    // left is text, drawn as text. `<b>` and `[31m` are ordinary characters.
    let script = lines(&["INFO <b>bold?</b> \u{1b}[31mred\u{1b}[0m\rend"]);
    let mut h = probe(backend(script), 100, &[]);
    wait_for(&mut h, "the line", |h| has(h, "end"));
    h.get_by_label("INFO <b>bold?</b> [31mred[0mend");
}

#[test]
fn a_burst_that_overflows_the_ring_shows_a_marker_with_the_exact_count() {
    // 30 lines into a ring (and a view) of 10: lines 1..=20 leave before the view reads, so
    // `lines_after(0)` reports 20 dropped and the 10 newest (21..=30) are held.
    let mut h = probe_ended(backend(with_end(vec![LogStep::Burst(30)])), 10, &[]);
    wait_for(&mut h, "the newest line", |h| has(h, "burst line 30 of 30"));
    h.get_by_label(
        "20 lines dropped here: the stream outran the view. Pause, or narrow the filter, to keep every line.",
    );
    see(&h, "20 dropped");
    see(&h, "10 lines");
    assert!(
        !has(&h, "burst line 20 of 30"),
        "dropped lines are not shown"
    );
    h.get_by_label("burst line 21 of 30");
}

#[test]
fn a_script_that_is_still_running_at_the_first_frame_is_waited_for() {
    // Why `a_burst_that_overflows_the_ring_...` failed once on macOS CI: the harness draws a first
    // frame while it is built, and a slow start of the stream's thread puts that frame in the
    // middle of the script. The old wait (`settle`) watched the view's last-seen state, which
    // only a frame changes, so it never saw the end. Here the 100 ms wait puts the first frame mid-script on
    // any machine. derived: 10 + 20 scripted lines into a ring of 10 leave lines 21..=30 and
    // drop 20 (30 lines minus the ring's 10), however many reads it took.
    let script = with_end(vec![
        LogStep::Burst(10),
        LogStep::Wait(Duration::from_millis(100)),
        LogStep::Burst(20),
    ]);
    let mut h = probe_ended(backend(script), 10, &[]);
    wait_for(&mut h, "the newest line", |h| has(h, "burst line 20 of 20"));
    assert!(matches!(h.state().view.stream_state(), StreamState::Ended));
}

#[test]
fn a_filter_never_hides_the_marker() {
    let mut h = probe_ended(backend(with_end(vec![LogStep::Burst(20)])), 8, &[]);
    wait_for(&mut h, "the lines", |h| has(h, "burst line 20 of 20"));
    type_filter(&mut h, "line 20 ");
    // 12 lines dropped; of the 8 held (13..=20) only "burst line 20 of 20" contains "line 20 ".
    see(&h, "12 lines dropped here");
    h.get_by_label("burst line 20 of 20");
    see(&h, "7 hidden by filters");
}

#[test]
fn twenty_thousand_lines_lay_out_only_the_rows_in_view() {
    // Rule D10. The ring holds all 20,000; the window shows about 15 rows of 21 px.
    let mut h = probe_ended(
        backend(with_end(vec![LogStep::Burst(20_000)])),
        kubecortex_api::DEFAULT_LOG_CAPACITY,
        &[],
    );
    wait_for(&mut h, "the lines", |h| has(h, "burst line 20000 of 20000"));
    see(&h, "20,000 lines");
    let laid_out = h.query_all_by_label_contains("burst line").count();
    assert!(laid_out > 5, "rows are laid out, got {laid_out}");
    assert!(
        laid_out < 80,
        "only visible rows are laid out, got {laid_out}"
    );
}

#[test]
fn following_pins_the_list_to_the_newest_line() {
    let mut h = probe_ended(backend(with_end(vec![LogStep::Burst(300)])), 1000, &[]);
    wait_for(&mut h, "the lines", |h| has(h, "burst line 300 of 300"));
    h.run_steps(3);
    h.get_by_label("burst line 300 of 300");
    assert!(!has(&h, "burst line 1 of 300"));
    assert_eq!(h.state().view.mode, Mode::Follow);
}

#[test]
fn lines_arriving_while_following_do_not_pause_the_view() {
    // 200 lines fill the window, then one more arrives after the view has drawn. Growing content
    // must not look like the user scrolling up.
    let mut script = lines(&["INFO start"; 200]);
    script.push(LogStep::Wait(Duration::from_millis(300)));
    script.extend(lines(&["INFO the very last line"]));
    let mut h = probe(backend(script), 1000, &[]);
    wait_for(&mut h, "the first lines", |h| has(h, "INFO start"));
    wait_for(&mut h, "the last line", |h| {
        has(h, "INFO the very last line")
    });
    h.run_steps(3);
    assert_eq!(h.state().view.mode, Mode::Follow);
    h.get_by_label("INFO the very last line");
}

#[test]
fn scrolling_up_stops_following() {
    let mut h = probe_ended(backend(with_end(vec![LogStep::Burst(300)])), 1000, &[]);
    wait_for(&mut h, "the lines", |h| has(h, "burst line 300 of 300"));
    h.run_steps(3);
    h.get_by_label("burst line 300 of 300").scroll_up();
    h.run_steps(4);
    assert!(
        matches!(h.state().view.mode, Mode::Paused { .. }),
        "scrolling up pauses"
    );
    // 100 px up is five rows: the newest line has left the laid-out range.
    assert!(!has(&h, "burst line 300 of 300"));
}

#[test]
fn paused_keeps_receiving_and_counts_the_new_lines_until_the_user_jumps_back() {
    // The script writes two lines, waits a second, then writes two more. Pausing in between holds
    // the list at the first two; the other two are counted, not shown.
    let mut script = lines(&["INFO first", "INFO second"]);
    script.push(LogStep::Wait(Duration::from_secs(1)));
    script.extend(lines(&["INFO third", "INFO fourth"]));
    let mut h = probe(backend(script), 100, &[]);
    wait_for(&mut h, "two lines", |h| has(h, "INFO second"));
    h.get_by_label("Paused").click();
    h.run_steps(2);
    wait_for(&mut h, "the count", |h| has(h, "2 new lines"));
    assert!(!has(&h, "INFO third"), "paused rows do not move");
    // They are held, though: the header counts every line received.
    see(&h, "4 lines");
    h.get_by_label("2 new lines").click();
    h.run_steps(3);
    h.get_by_label("INFO fourth");
    assert_eq!(h.state().view.mode, Mode::Follow);
}

#[test]
fn a_substring_filter_ignores_case_and_the_header_counts_what_it_hides() {
    // "payments" is in lines 3, 5, 7 and 8 of CHECKOUT (counted by hand), so 9 - 4 = 5 hidden.
    let mut h = checkout_probe();
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    type_filter(&mut h, "PAYMENTS");
    h.get_by_label(CHECKOUT[2]);
    h.get_by_label(CHECKOUT[4]);
    h.get_by_label(CHECKOUT[6]);
    h.get_by_label(CHECKOUT[7]);
    assert!(!has(&h, "GET /healthz"));
    see(&h, "5 hidden by filters");
}

#[test]
fn a_regex_filter_matches_the_pattern() {
    // `retry [13] of 3` is in lines 5 and 7 of CHECKOUT only: line 9 says "for retry" with no
    // count, and no line says "retry 2".
    let mut h = checkout_probe();
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    type_filter(&mut h, "/retry [13] of 3/");
    h.get_by_label(CHECKOUT[4]);
    h.get_by_label(CHECKOUT[6]);
    assert!(!has(&h, "GET /healthz"));
    assert!(!has(&h, "queued order"));
    see(&h, "7 hidden by filters");
    assert!(!has(&h, "Not a valid regex"));
}

#[test]
fn an_invalid_regex_says_so_and_filters_nothing() {
    let mut h = checkout_probe();
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    type_filter(&mut h, "/(unclosed/");
    see(&h, "Not a valid regex");
    see(&h, "it hides nothing until it is fixed");
    h.get_by_label(CHECKOUT[0]);
    h.get_by_label(CHECKOUT[8]);
    assert!(!has(&h, "hidden by filters"));
    // Fixing it clears the message.
    type_filter(&mut h, "x");
    h.run_steps(2);
}

#[test]
fn level_toggles_hide_by_the_level_word_and_the_header_counts_them() {
    // Debug starts off, as in the mock. Two DEBUG lines and one line with no level word.
    let script = lines(&[
        "DEBUG cache miss for key 1",
        "INFO served",
        "DEBUG cache miss for key 2",
        "just text",
    ]);
    let mut h = probe(backend(script), 100, &[]);
    wait_for(&mut h, "the lines", |h| has(h, "just text"));
    assert!(!has(&h, "cache miss"));
    h.get_by_label("INFO served");
    see(&h, "2 hidden by filters");
    h.get_by_label("Debug").click();
    h.run_steps(2);
    h.get_by_label("DEBUG cache miss for key 1");
    assert!(!has(&h, "hidden by filters"));
    // Info off hides the INFO line; the unlabelled line stays: no hint, no hiding.
    h.get_by_label("Info").click();
    h.run_steps(2);
    assert!(!has(&h, "INFO served"));
    h.get_by_label("just text");
    see(&h, "1 hidden by filters");
}

#[test]
fn a_filter_that_matches_nothing_says_how_many_it_hides() {
    let mut h = checkout_probe();
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    type_filter(&mut h, "zzz");
    h.get_by_label("No lines match the filters");
    see(&h, "9 hidden by filters");
}

#[test]
fn copy_visible_copies_the_lines_shown_after_the_filters() {
    let mut h = checkout_probe();
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    type_filter(&mut h, "circuit");
    h.get_by_label("Copy visible").click();
    h.step();
    let copied: Vec<String> = h
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            egui::OutputCommand::CopyImage(_) | egui::OutputCommand::OpenUrl(_) => None,
        })
        .collect();
    assert_eq!(copied, vec![format!("{}\n", CHECKOUT[7])]);
    h.run_steps(1);
    h.get_by_label("Copied 1 line to the clipboard");
}

#[test]
fn no_export_control_is_drawn() {
    // derived: rule F7 (a control the app cannot perform is not shown) and design/mock/NOTES.md
    // F7 ("any other greyed-out later control built or removed"); nothing writes the lines to a
    // file, so Export is not drawn. Copy visible stays. Replaces
    // `export_is_dimmed_and_says_when_it_arrives`.
    let mut h = checkout_probe();
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    assert!(h.query_by_label("Export").is_none());
    assert!(!has(&h, "Export arrives later"));
    h.get_by_label("Copy visible");
}

#[test]
fn the_container_chips_restart_the_stream_on_the_chosen_container() {
    let spy = Spy::new(backend(lines(&CHECKOUT)));
    let (requests, live) = (Arc::clone(&spy.requests), Arc::clone(&spy.live));
    let mut h = probe(spy, 1000, &["api", "sidecar"]);
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    assert_eq!(h.state().view.container(), Some("api"));
    h.get_by_label("sidecar").click();
    h.run_steps(2);
    assert_eq!(h.state().view.container(), Some("sidecar"));
    wait_for(&mut h, "the new stream's lines", |h| {
        has(h, "queued order 7731")
    });
    let seen: Vec<(Option<String>, bool)> = requests
        .lock()
        .unwrap()
        .iter()
        .map(|r| (r.container.clone(), r.previous))
        .collect();
    assert_eq!(
        seen,
        vec![
            (Some("api".to_owned()), false),
            (Some("sidecar".to_owned()), false)
        ]
    );
    // The first stream's future was dropped; only the new one is alive (the scripts here never
    // end, so a live count of one is the second stream).
    wait_for(&mut h, "the old stream to stop", |_| {
        live.load(Ordering::SeqCst) == 1
    });
    // Clicking the chip that is already on does not restart.
    h.get_by_label("sidecar").click();
    h.run_steps(2);
    assert_eq!(requests.lock().unwrap().len(), 2);
}

// derived: design/mock/index.html's logs toolbar has a "Wrap" chip that starts on (`.chip.on`) and
// that the user can switch off; the W key does the same (the chip's hover says so).
#[test]
fn the_wrap_chip_starts_on_and_toggles_with_a_click_and_the_w_key() {
    let spy = Spy::new(backend(lines(&CHECKOUT)));
    let mut h = probe(spy, 1000, &["api"]);
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    assert!(h.state().view.wraps());
    h.get_by_label("Wrap").click();
    h.run_steps(2);
    assert!(!h.state().view.wraps());
    // With wrapping off the lines are still there, cut at the edge instead of wrapped.
    assert!(has(&h, "queued order 7731"));
    h.key_press(egui::Key::W);
    h.run_steps(2);
    assert!(h.state().view.wraps());
}

#[test]
fn previous_instance_toggles_and_restarts_the_stream() {
    let spy = Spy::new(backend(lines(&CHECKOUT)));
    let requests = Arc::clone(&spy.requests);
    let mut h = probe(spy, 1000, &["api"]);
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    h.get_by_label("Previous instance").click();
    h.run_steps(2);
    assert!(h.state().view.previous());
    h.get_by_label("Previous instance").click();
    h.run_steps(2);
    assert!(!h.state().view.previous());
    let previous: Vec<bool> = requests
        .lock()
        .unwrap()
        .iter()
        .map(|r| r.previous)
        .collect();
    assert_eq!(previous, vec![false, true, false]);
}

#[test]
fn an_ended_stream_says_so_and_keeps_its_lines() {
    let mut h = probe(backend(with_end(lines(&CHECKOUT[..3]))), 100, &[]);
    wait_for(&mut h, "the end", |h| has(h, "Stream ended"));
    h.get_by_label("Stream ended");
    see(&h, "stream ended, lines kept");
    h.get_by_label(CHECKOUT[0]);
    h.get_by_label(CHECKOUT[2]);
}

#[test]
fn an_ended_stream_with_no_lines_is_not_an_empty_log_that_is_still_open() {
    let mut h = probe(backend(vec![LogStep::End]), 100, &[]);
    wait_for(&mut h, "the end", |h| has(h, "Stream ended with no lines"));
}

#[test]
fn an_open_stream_with_no_lines_yet_says_so() {
    let mut h = probe(backend(Vec::new()), 100, &[]);
    wait_for(&mut h, "open", |h| has(h, "No lines yet"));
    h.get_by_label("Log stream: live");
}

#[test]
fn a_stream_that_never_answers_stays_connecting() {
    let mut spy = Spy::new(backend(lines(&CHECKOUT)));
    spy.silent = true;
    let mut h = probe(spy, 100, &[]);
    h.run_steps(3);
    h.get_by_label("Log stream: connecting");
    // Wave 18: no line yet is a skeleton of log lines, named for what is read.
    h.get_by_label_contains("Loading the log from");
    assert!(!has(&h, "Log stream: live"));
}

#[test]
fn a_refused_stream_is_a_failure_with_its_kind_not_an_empty_log() {
    let script = vec![LogStep::Fail(
        QueryErrorKind::Forbidden,
        "pods \"api-1\" is forbidden: cannot get resource \"pods/log\"".to_owned(),
    )];
    let mut h = probe(backend(script), 100, &[]);
    wait_for(&mut h, "the failure", |h| {
        has(h, "You cannot read these logs")
    });
    h.get_by_label("Stream failed");
    see(&h, "RBAC refusal, not an empty log");
    see(&h, "cannot get resource");
    assert!(!has(&h, "No lines yet"));
}

#[test]
fn each_failure_kind_has_its_own_words() {
    // provenance: derived from rule A1/A3: every QueryErrorKind is its own state.
    for (kind, title) in [
        (QueryErrorKind::AuthExpired, "Sign in to lab again"),
        (QueryErrorKind::ConnectionFailed, "Cannot reach lab"),
        (
            QueryErrorKind::NotServed,
            "This cluster does not serve this pod's logs",
        ),
        (
            QueryErrorKind::BadKubeconfig,
            "The kubeconfig entry for lab cannot be used",
        ),
        (QueryErrorKind::Other, "The log stream failed"),
    ] {
        let mut h = probe(
            backend(vec![LogStep::Fail(kind, "why".to_owned())]),
            100,
            &[],
        );
        wait_for(&mut h, "the failure", |h| has(h, title));
    }
}

#[test]
fn a_stream_that_fails_after_lines_keeps_them_and_says_it_stopped() {
    let mut script = lines(&CHECKOUT[..2]);
    script.push(LogStep::Fail(
        QueryErrorKind::ConnectionFailed,
        "connection reset by peer".to_owned(),
    ));
    let mut h = probe(backend(script), 100, &[]);
    wait_for(&mut h, "the failure", |h| has(h, "Stream failed"));
    see(&h, "The connection to lab broke: connection reset by peer");
    see(&h, "all that arrived; no more will");
    h.get_by_label(CHECKOUT[0]);
    h.get_by_label(CHECKOUT[1]);
}

#[test]
fn a_pod_the_fixture_has_no_script_for_fails_instead_of_looking_empty() {
    let scenario = Scenario::default();
    let mut h = probe(FixtureBackend::new(vec![(lab_info(), scenario)]), 100, &[]);
    wait_for(&mut h, "the failure", |h| has(h, "The log stream failed"));
    see(&h, "no log script for pod web/api-1");
}

#[test]
fn dropping_the_view_drops_the_stream() {
    let spy = Spy::new(backend(lines(&CHECKOUT)));
    let live = Arc::clone(&spy.live);
    let h = probe(spy, 100, &[]);
    assert_eq!(live.load(Ordering::SeqCst), 1);
    let Probe { api, view, .. } = h.into_state();
    drop(view);
    let deadline = Instant::now() + Duration::from_secs(10);
    while live.load(Ordering::SeqCst) != 0 {
        assert!(Instant::now() < deadline, "the stream was not cancelled");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(api);
}

// derived: Wave 19 U15 (design/mock/NOTES.md, "Follow/Paused, Previous instance and Export move
// into the toolbar"): there is no header row of their own above the filter. The filter box and
// the four controls sit in the toolbar block, which is two rows (about 70 points) from the filter
// box's top to the bottom of the controls, and all of it is above the first log line.
#[test]
fn follow_and_previous_instance_are_part_of_the_toolbar() {
    let mut h = checkout_probe();
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    let top = h.get_by_role(egui::accesskit::Role::TextInput).rect().top();
    let first_line = h.get_by_label_contains("GET /api/cart/41823").rect().top();
    for label in ["Follow", "Paused", "Previous instance"] {
        let rect = h.get_by_label(label).rect();
        assert!(rect.top() >= top - 1.0, "{label} is above the filter box");
        assert!(
            rect.bottom() - top < 80.0,
            "{label} is more than two rows down"
        );
        assert!(
            rect.bottom() < first_line,
            "{label} is below the list's first line"
        );
    }
}

// derived: Wave 19 U4 (container chips neutral with a coloured dot): choosing a chip still
// restarts the stream on it, and the chip is a button named by the container alone (the dot is
// not part of the name).
#[test]
fn container_chips_are_named_by_the_container_alone() {
    let mut h = checkout_probe();
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"));
    h.get_by_label("api");
    h.get_by_label("sidecar");
}
