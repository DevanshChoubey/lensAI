//! The pod detail's Metrics tab (Wave 16 phase 1) over `FixtureBackend`, one test per mock state
//! (`design/mock/NOTES.md`, "Pod detail > Metrics"). Rows are fictional (rule E7).
//!
//! provenance: derived. Values come from the fixture inputs written in kubecortex-api's
//! `fixture_backend/metrics_demo.rs` and worked by hand here, never read back from the engine:
//! - The test clock stands at the fixture epoch, 08:00:00 UTC (500 000 h after the Unix epoch,
//!   so a whole hour). metrics-server samples are dated 20 s earlier: 07:59:40.
//! - The gateway pod `payments-gateway-66b4d7c8f-lm5sd`: metrics-server 120 m and 240 MiB; one
//!   container `gateway`; 17 restarts, each bump at least 120 s before now, so the latest
//!   restart sample (08:00) is 17; created 52 min before now, so the first sample is at 07:08
//!   (3120 s is a whole number of 15 s steps).
//! - 1 h at a 15 s step: samples at both ends of the window, 3600 / 15 + 1 = 241 points. 6 h
//!   at 90 s (owner answer 4): 21 600 / 90 + 1 = 241 points.
//! - Gaps (`with_gaps`): samples 43 to 37 min and 16 to 14 min before 08:00 are missing, so
//!   07:17 to 07:23 and 07:44 to 07:46.
//! - Capped (`with_debug_containers` on `checkout-api-7d9f8c6b5-2xkqp`): ten containers. CPU
//!   peaks: api at least 180 m, mesh-proxy at least 22 m, debug containers 3..10 m with no
//!   wobble, so the two lowest, debug-4kq2x (3) and debug-7mtw9 (4), are not drawn (owner
//!   answer 3); memory is the same order (9..16 MiB). Names are listed sorted.

use super::tests::{GATEWAY, WIDE, open_staging_pods};
use crate::app::App;
use crate::app::Services;
use crate::app::tests::{TestClock, harness_over, harness_sized, wait_until};
use crate::shell::ClockZone;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{
    BoxFuture, ClusterBackend, FixtureBackend, LogRequest, LogSink, PromAnswer, PromScenario,
    RangeReply, SettingsStore, WatchSink, mock_kube_prom, mock_prom_candidates,
};
use kubecortex_core::{
    Action, ActionOutcome, ContextId, DeploymentRow, DryRun, EventRow, ForwardedPod, MetricQuery,
    MetricRange, MetricTarget, MetricsSource, NamespaceRow, NodeRow, ObjectRef, PodDetail, PodRow,
    PortForwardAccess, PrometheusCandidate, PrometheusEndpoint, QueryError, QueryErrorKind,
    QueryResult, ReadScope, ReplacedPod, Settings, Target,
};
use std::sync::Arc;
use std::time::Duration;

type AppHarness = Harness<'static, App>;

const CHECKOUT: &str = "checkout-api-7d9f8c6b5-2xkqp";
const CONFIRM: &str = "Found one Prometheus. Use it for staging-eu?";
const SAMPLED_1H: &str = "from Prometheus (cAdvisor), sampled 08:00 · step 15 s, 241 points";
const PROXY_SOURCE: &str =
    "Source: Prometheus monitoring/kube-prom-prometheus, via the API server proxy";

/// The app on `staging-eu` with `prom` as its Prometheus, the Metrics tab of `pod` open.
fn on_tab(prom: Option<&PromScenario>, metrics_server: bool, pod: &str) -> AppHarness {
    let backend = FixtureBackend::demo_with_prometheus(prom, metrics_server);
    let (mut h, _clock) = harness_sized(backend, WIDE);
    open_staging_pods(&mut h);
    open_pod(&mut h, pod);
    open_tab(&mut h);
    h
}

/// The same with `settings` in the store (a source the user set before).
fn on_tab_with(settings: Settings, backend: Arc<dyn ClusterBackend>, pod: &str) -> AppHarness {
    let app = App::with_services(
        backend,
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        Services {
            settings: Some(Arc::new(SettingsStore::in_memory(settings))),
            ..Services::default()
        },
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, WIDE);
    open_staging_pods(&mut h);
    open_pod(&mut h, pod);
    open_tab(&mut h);
    h
}

/// Selects `pod` and presses Enter, as the user does.
fn open_pod(h: &mut AppHarness, pod: &str) {
    h.get_by_label(pod).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_until(h, "the detail", |h| any(h, "Collapse"));
}

fn set_source(source: MetricsSource) -> Settings {
    let mut settings = Settings::default();
    settings
        .metrics_sources
        .insert("staging-eu".to_owned(), source);
    settings
}

/// Whether any node's name or value contains `text` (a chart's lines repeat per chart).
fn any(h: &AppHarness, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn open_tab(h: &mut AppHarness) {
    h.get_by_label("Metrics tab").click();
    h.run_steps(2);
}

/// Waits for the one-found notice and presses Use it.
fn confirm(h: &mut AppHarness) {
    wait_until(h, "the found source", |h| any(h, CONFIRM));
    h.get_by_label("Use it").click();
    h.run_steps(2);
}

fn with_proxy(answer: PromAnswer, port_forward: PortForwardAccess) -> PromScenario {
    PromScenario {
        proxy: answer,
        port_forward,
        ..PromScenario::demo()
    }
}

fn no_chart(h: &AppHarness) -> bool {
    h.query_by_label("CPU, 1 h").is_none() && h.query_by_label_contains("CPU, 1 h.").is_none()
}

#[test]
fn values_after_the_one_found_source_is_confirmed() {
    let mut h = on_tab(Some(&PromScenario::demo()), true, GATEWAY);
    // Now, from metrics-server, with its own sample time.
    wait_until(&mut h, "metrics-server", |h| {
        any(h, "from metrics-server, sampled 07:59:40")
    });
    h.get_by_label("120m");
    h.get_by_label("240 MiB");
    // One candidate is offered and not used until confirmed: no chart yet.
    confirm_without_charts(&mut h);
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    h.get_by_label(PROXY_SOURCE);
    // Wave 17: every chart names its exporter; network and filesystem I/O join CPU and memory.
    // Wave 19 (U13): the four cAdvisor charts share one line, said once under History; the
    // kube-state-metrics chart is from another source and keeps its own line.
    assert_eq!(
        h.query_all_by_label(SAMPLED_1H).count(),
        0,
        "no chart repeats the shared line"
    );
    assert_eq!(
        h.query_all_by_label(&format!(
            "Every chart below: {SAMPLED_1H}. A chart from another source says so."
        ))
        .count(),
        1,
        "the shared line is said once"
    );
    h.get_by_label("from Prometheus (kube-state-metrics), sampled 08:00 · step 15 s, 241 points");
    h.get_by_label("CPU, 1 h");
    h.get_by_label("Memory, 1 h");
    h.get_by_label("Restarts, 1 h");
    // One container: the header says "latest", with the restart count at 08:00.
    h.get_by_label("latest 17");
    assert_eq!(
        h.get_all_by_label("Partial: no data before 07:08 (the pod started then).")
            .count(),
        5,
        "Wave 17: network and filesystem I/O carry the same note"
    );
}

fn confirm_without_charts(h: &mut AppHarness) {
    wait_until(h, "the found source", |h| any(h, CONFIRM));
    assert!(no_chart(h), "nothing is drawn before the user confirms");
    h.get_by_label_contains("monitoring/kube-prom-prometheus port 9090");
    h.get_by_label("Use it").click();
    h.run_steps(2);
}

#[test]
fn hovering_a_chart_reads_out_each_series() {
    let mut h = on_tab(Some(&PromScenario::demo()), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    let rect = h.get_by_label("Restarts, 1 h").rect();
    // Just inside the plot's right edge (the right inset is 12 points): the last samples, where
    // every bump has happened.
    h.hover_at(egui::pos2(rect.right() - 14.0, rect.center().y));
    h.run_steps(2);
    // The chart's name carries the read-out: the time, then each series' value.
    h.get_by_label_contains("Restarts, 1 h. ");
    assert!(
        any(&h, "gateway 17"),
        "the read-out names the series and its value"
    );
}

#[test]
fn the_range_picker_follows_the_step_ladder() {
    let mut h = on_tab(Some(&PromScenario::demo()), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    h.get_by_label("6 h").click();
    wait_until(&mut h, "6 h", |h| {
        any(
            h,
            "from Prometheus (cAdvisor), sampled 08:00 · step 90 s, 241 points",
        )
    });
    h.get_by_label("Restarts, 6 h");
}

#[test]
fn several_found_are_not_chosen_between() {
    let prom = PromScenario {
        candidates: Ok(mock_prom_candidates()),
        ..PromScenario::demo()
    };
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    wait_until(&mut h, "the candidates", |h| {
        any(h, "3 possible Prometheus sources in staging-eu")
    });
    h.get_by_label("Choose a source");
    assert!(no_chart(&h));
}

#[test]
fn gaps_are_named_and_not_joined() {
    let prom = PromScenario::demo().with_gaps("payments", GATEWAY);
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "the gaps", |h| any(h, "Gaps in the data"));
    h.get_by_label(
        "Prometheus has no samples for this pod from 07:17 to 07:23 and from 07:44 to 07:46. \
         They are drawn as breaks: not zero, not joined, not filled in.",
    );
}

#[test]
fn more_than_eight_series_draws_the_highest_peaks_and_names_the_rest() {
    let prom = PromScenario::demo().with_debug_containers("checkout", CHECKOUT);
    let mut h = on_tab(Some(&prom), true, CHECKOUT);
    confirm(&mut h);
    wait_until(&mut h, "the charts", |h| {
        any(h, "no pod total: 2 series not drawn")
    });
    // CPU and memory hide the same two; restarts (all zero) cut its own (ties by name).
    assert!(
        h.get_all_by_label(
            "Partial: 8 of 10 series drawn (at most 8, the highest peaks). Not drawn: \
             debug-4kq2x, debug-7mtw9."
        )
        .count()
            >= 2
    );
    assert_eq!(
        h.get_all_by_label("no pod total: 2 series not drawn")
            .count(),
        3
    );
}

#[test]
fn a_missing_exporter_makes_restarts_unsupported_not_zero() {
    let prom = PromScenario {
        missing: vec![MetricQuery::Restarts],
        ..PromScenario::demo()
    };
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "the unsupported chart", |h| any(h, "Unsupported"));
    h.get_by_label("This is not zero restarts. The pod's status says 17 restarts now.");
    h.get_by_label("What the source has");
    // CPU and memory are still drawn.
    h.get_by_label("CPU, 1 h");
    h.get_by_label("Memory, 1 h");
    assert!(h.query_by_label("Restarts, 1 h").is_none());
}

#[test]
fn none_found_with_metrics_server_says_there_is_no_history() {
    let prom = PromScenario {
        candidates: Ok(Vec::new()),
        ..PromScenario::demo()
    };
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    wait_until(&mut h, "none found", |h| any(h, "No history for this pod"));
    h.get_by_label("Metrics source settings");
    // Its own read, which may answer after Prometheus does.
    wait_until(&mut h, "what is used now", |h| any(h, "120m"));
    h.get_by_label("120m");
}

#[test]
fn none_found_and_no_metrics_server_says_both() {
    let prom = PromScenario {
        candidates: Ok(Vec::new()),
        ..PromScenario::demo()
    };
    let mut h = on_tab(Some(&prom), false, GATEWAY);
    wait_until(&mut h, "none found", |h| {
        any(h, "No Prometheus found in staging-eu")
    });
    // Its own read, which may answer after Prometheus does.
    wait_until(&mut h, "what is used now", |h| {
        any(h, "CPU and memory now: unknown.")
    });
    h.get_by_label_contains("CPU and memory now: unknown.");
    h.get_by_label("Set a source in settings");
}

#[test]
fn no_metrics_server_keeps_history_and_says_now_is_unknown() {
    let mut h = on_tab(Some(&PromScenario::demo()), false, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    // Its own read, which may answer after Prometheus does.
    wait_until(&mut h, "what is used now", |h| {
        any(h, "CPU and memory now: unknown.")
    });
    h.get_by_label_contains("CPU and memory now: unknown.");
    assert!(h.query_by_label("120m").is_none());
}

#[test]
fn listing_services_failed_is_not_none_found() {
    let prom = PromScenario {
        candidates: Err("services is forbidden".to_owned()),
        ..PromScenario::demo()
    };
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    wait_until(&mut h, "the failure", |h| {
        any(h, "Can't look for Prometheus in staging-eu")
    });
    h.get_by_label_contains("This is not \"none found\"");
}

#[test]
fn off_says_so_and_links_to_the_setting() {
    let backend = Arc::new(FixtureBackend::demo_with_prometheus(
        Some(&PromScenario::demo()),
        true,
    ));
    let mut h = on_tab_with(set_source(MetricsSource::Off), backend, GATEWAY);
    wait_until(&mut h, "off", |h| {
        any(h, "Metrics source is off for staging-eu")
    });
    // The link opens Settings > Context on the pod's context.
    h.get_by_label("Metrics source settings").click();
    wait_until(&mut h, "settings", |h| any(h, "Metrics source"));
    h.get_by_label_contains("Metrics source is off for staging-eu");
}

#[test]
fn proxy_forbidden_without_port_forward_offers_only_the_rule() {
    let prom = with_proxy(
        PromAnswer::Forbidden("services \"kube-prom-prometheus:9090\" is forbidden".to_owned()),
        PortForwardAccess::Denied,
    );
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "forbidden", |h| {
        any(h, "Can't read history: no permission")
    });
    h.get_by_label("See the rule in settings");
    assert!(h.query_by_label("Use port-forward instead").is_none());
}

#[test]
fn proxy_forbidden_with_port_forward_allowed_switches_on_one_click() {
    let prom = with_proxy(
        PromAnswer::Forbidden("services \"kube-prom-prometheus:9090\" is forbidden".to_owned()),
        PortForwardAccess::Allowed,
    );
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "forbidden", |h| {
        any(h, "Can't read history: no permission")
    });
    h.get_by_label("Use port-forward instead").click();
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    h.get_by_label_contains(
        "Source: Prometheus monitoring/kube-prom-prometheus, via port-forward, chosen because the \
         API server proxy is not allowed",
    );
}

#[test]
fn control_plane_cannot_reach_offers_port_forward_when_allowed() {
    let timeout = "error trying to reach service: dial tcp 10.42.3.17:9090: i/o timeout";
    let prom = with_proxy(
        PromAnswer::CannotReach(timeout.to_owned()),
        PortForwardAccess::Allowed,
    );
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "cannot reach", |h| {
        any(
            h,
            "Can't read history: the control plane can't reach Prometheus",
        )
    });
    h.get_by_label_contains(timeout);
    h.get_by_label("Details in settings");
    h.get_by_label("Use port-forward instead").click();
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    h.get_by_label_contains(
        "via port-forward, chosen because the API server proxy could not reach",
    );
}

#[test]
fn control_plane_cannot_reach_without_port_forward_says_why_not() {
    let prom = with_proxy(
        PromAnswer::CannotReach("dial tcp 10.42.3.17:9090: i/o timeout".to_owned()),
        PortForwardAccess::Denied,
    );
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "cannot reach", |h| {
        any(h, "your account may not use pods/portforward in monitoring")
    });
    assert!(h.query_by_label("Use port-forward instead").is_none());
}

#[test]
fn no_answer_through_the_proxy_offers_port_forward_when_allowed() {
    // Wording: the owner-approved mock case `podmet=proxytimeout` (2026-12-01).
    let prom = with_proxy(PromAnswer::NoAnswer, PortForwardAccess::Allowed);
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "no answer", |h| {
        any(
            h,
            "Can't read history: no answer through the API server proxy",
        )
    });
    h.get_by_label_contains("No answer from Prometheus through the API server proxy within 10 s.");
    h.get_by_label("Details in settings");
    h.get_by_label("Use port-forward instead").click();
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    h.get_by_label_contains(
        "via port-forward, chosen because the API server proxy gave no answer in 10 s",
    );
}

#[test]
fn no_answer_through_the_proxy_without_port_forward_says_why_not() {
    let prom = with_proxy(PromAnswer::NoAnswer, PortForwardAccess::Denied);
    let mut h = on_tab(Some(&prom), true, GATEWAY);
    confirm(&mut h);
    wait_until(&mut h, "no answer", |h| {
        any(h, "your account may not use pods/portforward in monitoring")
    });
    assert!(h.query_by_label("Use port-forward instead").is_none());
    h.get_by_label("Details in settings");
}

#[test]
fn a_replaced_forwarded_pod_is_said_in_the_source_line() {
    let prom = PromScenario {
        forwarded: ForwardedPod {
            pod: "prometheus-kube-prom-prometheus-1".to_owned(),
            replaced: Some(ReplacedPod {
                previous: "prometheus-kube-prom-prometheus-0".to_owned(),
                at: kubecortex_api::fixture_epoch() - Duration::from_secs(50),
            }),
        },
        ..PromScenario::demo()
    };
    let backend = Arc::new(FixtureBackend::demo_with_prometheus(Some(&prom), true));
    let source = MetricsSource::choose_port_forward(&PrometheusEndpoint {
        namespace: "monitoring".to_owned(),
        service: "kube-prom-prometheus".to_owned(),
        port: 9090,
        flavour: kubecortex_core::PrometheusFlavour::Prometheus,
        transport: kubecortex_core::MetricsTransport::PortForward,
        external: None,
    });
    let mut h = on_tab_with(set_source(source), backend, GATEWAY);
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    // 50 s before 08:00:00 is 07:59:10.
    h.get_by_label_contains(
        "via port-forward to prometheus-kube-prom-prometheus-1 (reconnected on its own at \
         07:59:10: prometheus-kube-prom-prometheus-0 restarted, so KubeCortex AI moved to \
         prometheus-kube-prom-prometheus-1, a ready pod behind the same Service)",
    );
}

#[test]
fn each_other_failure_has_its_own_reason() {
    let cases = [
        (
            PromAnswer::AuthRefused(401),
            "Can't read history: refused by an auth proxy",
            "Pick another port in settings",
        ),
        (
            PromAnswer::NotPrometheus("404 with an HTML page".to_owned()),
            "Can't read history: that port is not Prometheus",
            "Change Service or port",
        ),
        (
            PromAnswer::NoEndpoints("no endpoints available for service".to_owned()),
            "Can't read history: Prometheus is not running",
            "Metrics source settings",
        ),
    ];
    for (answer, title, link) in cases {
        let prom = with_proxy(answer, PortForwardAccess::Denied);
        let mut h = on_tab(Some(&prom), true, GATEWAY);
        confirm(&mut h);
        wait_until(&mut h, title, |h| any(h, title));
        h.get_by_label(link);
        assert!(no_chart(&h), "{title}: no chart");
    }
}

/// How [`Gate`] changes the fixture's Prometheus answers.
#[derive(Clone, Copy)]
enum Hold {
    /// Detection never answers.
    Discover,
    /// The check of a set Service never answers.
    Check,
    /// Range queries never answer.
    Range,
    /// The memory range query fails.
    FailMemory,
    /// The range task ends without an answer (its ticket is lost).
    LoseRange,
}

/// The fixture with one Prometheus call held or failed (the loading, detecting and error
/// states). Everything else is the fixture's.
struct Gate {
    inner: FixtureBackend,
    hold: Hold,
}

impl ClusterBackend for Gate {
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
        self.inner.watch_events(context, scope, involved, sink)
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
    fn prometheus_discover(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<PrometheusCandidate>>> {
        match self.hold {
            Hold::Discover => Box::pin(std::future::pending()),
            Hold::Check | Hold::Range | Hold::FailMemory | Hold::LoseRange => {
                self.inner.prometheus_discover(context)
            }
        }
    }
    fn prometheus_check(
        &self,
        context: &ContextId,
        endpoint: PrometheusEndpoint,
    ) -> BoxFuture<QueryResult<kubecortex_api::SourceCheck>> {
        match self.hold {
            Hold::Check => Box::pin(std::future::pending()),
            Hold::Discover | Hold::Range | Hold::FailMemory | Hold::LoseRange => {
                self.inner.prometheus_check(context, endpoint)
            }
        }
    }
    fn prometheus_probe(
        &self,
        context: &ContextId,
        endpoint: PrometheusEndpoint,
        queries: Vec<MetricQuery>,
    ) -> BoxFuture<QueryResult<kubecortex_api::ProbeVerdict>> {
        self.inner.prometheus_probe(context, endpoint, queries)
    }
    fn prometheus_query_range(
        &self,
        context: &ContextId,
        endpoint: PrometheusEndpoint,
        query: MetricQuery,
        target: MetricTarget,
        range: MetricRange,
    ) -> BoxFuture<QueryResult<RangeReply>> {
        match (self.hold, query) {
            (Hold::Range, _) => Box::pin(std::future::pending()),
            // The task dies before it answers, so the ticket's sender is dropped.
            (Hold::LoseRange, _) => Box::pin(async { panic!("fixture: the range task dies") }),
            (Hold::FailMemory, MetricQuery::MemoryWorkingSet) => {
                let error = QueryError {
                    kind: QueryErrorKind::Other,
                    target: Target {
                        context: context.clone(),
                        namespace: Some(endpoint.namespace.clone()),
                        kind: "Prometheus".to_owned(),
                        name: None,
                    },
                    message: "query timed out in expression evaluation".to_owned(),
                };
                Box::pin(std::future::ready(QueryResult::Error(error)))
            }
            (Hold::Discover | Hold::Check | Hold::FailMemory, _) => self
                .inner
                .prometheus_query_range(context, endpoint, query, target, range),
        }
    }
    fn pod_usage_now(&self, pod: &ObjectRef) -> BoxFuture<QueryResult<kubecortex_core::PodUsage>> {
        self.inner.pod_usage_now(pod)
    }
}

fn gated(hold: Hold, settings: Settings) -> AppHarness {
    let backend = Arc::new(Gate {
        inner: FixtureBackend::demo_with_prometheus(Some(&PromScenario::demo()), true),
        hold,
    });
    on_tab_with(settings, backend, GATEWAY)
}

fn kube_prom_set() -> Settings {
    set_source(MetricsSource::use_candidate(&mock_kube_prom()))
}

#[test]
fn the_first_metrics_screen_says_it_is_looking() {
    let mut h = gated(Hold::Discover, Settings::default());
    wait_until(&mut h, "detection", |h| {
        any(h, "Looking for Prometheus in staging-eu")
    });
    assert!(no_chart(&h));
}

#[test]
fn loading_draws_axes_and_no_values() {
    let mut h = gated(Hold::Range, kube_prom_set());
    // Wave 18: the region is named from the first frame; its label shows from 2 s.
    wait_until(&mut h, "loading", |h| {
        any(h, "Loading history from Prometheus")
    });
    // Wave 17: CPU, memory, restarts, network and filesystem I/O.
    assert_eq!(h.get_all_by_label("reading").count(), 5);
    h.get_by_label("CPU, 1 h, reading");
}

#[test]
fn a_chart_that_failed_says_not_read_and_the_others_are_drawn() {
    let mut h = gated(Hold::FailMemory, kube_prom_set());
    wait_until(&mut h, "the charts", |h| any(h, "Not read"));
    h.get_by_label_contains("query timed out in expression evaluation");
    h.get_by_label("CPU, 1 h");
    h.get_by_label("Restarts, 1 h");
    assert!(h.query_by_label("Memory, 1 h").is_none());
}

#[test]
fn a_lost_history_request_says_so_and_can_be_read_again() {
    let mut h = gated(Hold::LoseRange, kube_prom_set());
    wait_until(&mut h, "the lost request", |h| {
        any(h, "History was not read")
    });
    h.get_by_label("The request stopped before Prometheus answered. Nothing is drawn.");
    assert!(no_chart(&h));
    h.get_by_label("Read again").click();
    h.run_steps(2);
    wait_until(&mut h, "lost again", |h| any(h, "History was not read"));
}

#[test]
fn a_set_source_is_checked_on_the_first_metrics_screen() {
    let mut h = gated(Hold::Check, kube_prom_set());
    wait_until(&mut h, "the check", |h| {
        any(h, "Checking monitoring/kube-prom-prometheus port 9090")
    });
    assert!(no_chart(&h));
}

const EDGE: &str = "edge-proxy-6c9d8f7b4-4m2wx";

#[test]
fn at_seven_days_no_data_before_names_the_day() {
    // The edge proxy pod is 21 days old; give its series only the last 3 days, so the source has
    // nothing older. 7 d at 1 h: 7 * 24 + 1 = 169 points. 08:00 on the fixture's day is
    // 2027-01-15 08:00 UTC (500 000 h after the Unix epoch), so 3 days earlier is 12 Jan 08:00.
    let mut prom = PromScenario::demo();
    if let Some(all) = prom
        .series
        .get_mut(&("ingress".to_owned(), EDGE.to_owned()))
    {
        for series in all {
            series.since_ago = Some(3 * 24 * 3600);
        }
    }
    let mut h = on_tab(Some(&prom), true, EDGE);
    confirm(&mut h);
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    h.get_by_label("7 d").click();
    wait_until(&mut h, "7 d", |h| {
        any(
            h,
            "from Prometheus (cAdvisor), sampled 08:00 · step 1 h, 169 points",
        )
    });
    assert_eq!(
        h.get_all_by_label("Partial: no data before 12 Jan 08:00 (the source has nothing older).")
            .count(),
        3
    );
}

#[test]
fn at_six_hours_a_three_hour_old_pod_has_no_data_before_its_start() {
    // checkout-api is 3 h 12 min old: it started at 04:48, a whole number of 90 s steps after the
    // window's start (02:00). 6 h at 90 s: 21 600 / 90 + 1 = 241 points.
    let mut h = on_tab(Some(&PromScenario::demo()), true, CHECKOUT);
    confirm(&mut h);
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    h.get_by_label("6 h").click();
    wait_until(&mut h, "6 h", |h| {
        any(
            h,
            "from Prometheus (cAdvisor), sampled 08:00 · step 90 s, 241 points",
        )
    });
    assert_eq!(
        h.get_all_by_label("Partial: no data before 04:48 (the pod started then).")
            .count(),
        5,
        "Wave 17: network and filesystem I/O carry the same note"
    );
}

#[test]
fn in_the_side_pane_the_charts_stack() {
    let backend = FixtureBackend::demo_with_prometheus(Some(&PromScenario::demo()), true);
    let (mut h, _clock) = harness_sized(backend, egui::vec2(1100.0, 900.0));
    open_staging_pods(&mut h);
    // A single click opens the side pane, not the full page.
    h.get_by_label(GATEWAY).click();
    wait_until(&mut h, "the pane", |h| any(h, "Metrics tab"));
    open_tab(&mut h);
    confirm(&mut h);
    wait_until(&mut h, "the charts", |h| any(h, SAMPLED_1H));
    let cpu = h.get_by_label("CPU, 1 h").rect();
    let memory = h.get_by_label("Memory, 1 h").rect();
    assert!(
        memory.top() >= cpu.bottom(),
        "stacked, not side by side: {cpu:?} {memory:?}"
    );
}

#[test]
fn a_missing_service_and_any_other_failure_say_so() {
    let cases = [
        (
            PromAnswer::ServiceNotFound("services \"kube-prom-prometheus\" not found".to_owned()),
            "Can't read history: the Service does not exist",
            "Change Service",
        ),
        (
            PromAnswer::Other("the server was unable to return a response in time".to_owned()),
            "Can't read history",
            "Metrics source settings",
        ),
    ];
    for (answer, title, link) in cases {
        let detail = match &answer {
            PromAnswer::ServiceNotFound(d) | PromAnswer::Other(d) => d.clone(),
            PromAnswer::Reachable { .. }
            | PromAnswer::Forbidden(_)
            | PromAnswer::AuthRefused(_)
            | PromAnswer::CannotReach(_)
            | PromAnswer::NoAnswer
            | PromAnswer::NotPrometheus(_)
            | PromAnswer::NoEndpoints(_) => String::new(),
        };
        let prom = with_proxy(answer, PortForwardAccess::Denied);
        let mut h = on_tab(Some(&prom), true, GATEWAY);
        confirm(&mut h);
        wait_until(&mut h, title, |h| any(h, &detail));
        h.get_by_label(title);
        h.get_by_label(link);
        assert!(no_chart(&h), "{title}: no chart");
    }
}
