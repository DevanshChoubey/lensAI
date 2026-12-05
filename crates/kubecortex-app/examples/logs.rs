//! Renders the logs view to PNG files for comparing with `SCREENS.logs` in
//! `design/mock/index.html`: `cargo run -p kubecortex-app --example logs`. Files go to
//! `target/screens/`.
//!
//! It drives the app headlessly over `FixtureBackend` (fictional data, no cluster) and renders
//! with `egui_kittest`'s wgpu renderer. It needs a wgpu adapter (a GPU or a software one such as
//! lavapipe); no test and no gate uses it. It never sends input to a real window.
//!
//! The demo's pods have a handful of log lines. Two pods get a longer script here, so the states
//! that need one (a flood that overflows the ring, a refused stream) can be drawn.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{
    BoxFuture, ClusterBackend, FixtureBackend, LogRequest, LogSink, LogStep, Scenario, WatchSink,
    fixture_epoch,
};
use kubecortex_app::app::App;
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{
    Action, ActionOutcome, Clock, ContextId, ContextInfo, DryRun, EventRow, NamespaceRow,
    ObjectRef, PodDetail, PodRow, QueryError, QueryErrorKind, QueryResult, ReadScope,
};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

const CHECKOUT: &str = "checkout-api-7d9f8c6b5-2xkqp";
const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";
const FRAUD: &str = "fraud-score-1";

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

/// The demo, except that two pods of `staging-eu` play longer log scripts.
struct Scripted {
    /// Whether the checkout pod plays the JSON script instead of the demo's lines.
    json: bool,
    demo: FixtureBackend,
    longer: FixtureBackend,
}

impl Scripted {
    fn new(json: bool) -> Self {
        let info = ContextInfo {
            id: ContextId("staging-eu".to_owned()),
            cluster: "staging-eu".to_owned(),
            server: "https://10.4.0.1:6443".to_owned(),
            user: "demo".to_owned(),
            namespace: None,
            source: "~/.kube/demo.yaml".into(),
            is_current: false,
        };
        let scenario = Scenario {
            logs: [
                (("payments".to_owned(), GATEWAY.to_owned()), flood()),
                (("checkout".to_owned(), CHECKOUT.to_owned()), json_lines()),
                (
                    ("payments".to_owned(), FRAUD.to_owned()),
                    vec![LogStep::Fail(
                        QueryErrorKind::Forbidden,
                        "pods \"fraud-score-1\" is forbidden: User \"dev@example.com\" cannot get resource \"pods/log\" in namespace \"payments\"".to_owned(),
                    )],
                ),
            ]
            .into(),
            ..Scenario::default()
        };
        Self {
            json,
            demo: FixtureBackend::demo_dropping_after(Duration::from_hours(1)),
            longer: FixtureBackend::new(vec![(info, scenario)]),
        }
    }
}

/// A few lines of structured JSON logging, as services write them: long, with no spaces to wrap
/// at inside a value, so the list has to wrap them or cut them.
fn json_lines() -> Vec<LogStep> {
    let line = |text: &str| LogStep::Line(text.to_owned());
    vec![
        line("14:05:02.101 INFO  payments-gateway 7.0.0 starting"),
        line(
            r#"{"ts":"2026-11-20T14:05:03.114Z","level":"info","msg":"request","method":"POST","path":"/v1/charges","status":201,"latency_ms":88,"trace_id":"4bf92f3577b34da6a3ce929d0e0e4736","span_id":"00f067aa0ba902b7","customer":"cus_example_0001","region":"eu-west-1","user_agent":"example-client/2.4.1"}"#,
        ),
        line("14:05:04.640 INFO  POST /v1/charges 201 91ms"),
        line(
            r#"14:05:05.002 WARN  {"event":"slow_resolve","host":"ledger-db.example.com","port":5432,"seconds":1.2,"retry":{"attempt":2,"of":5,"backoff_ms":400},"resolver":"10.4.0.10"}"#,
        ),
        line("14:05:06.118 INFO  GET /healthz 200 1ms"),
    ]
}

/// Twelve ordinary lines, a pause, then 25,000 DEBUG lines at once (more than the ring holds),
/// a pause, and five lines after. The view reads the flood in one frame, so it shows the dropped
/// marker where the ring let lines go; Debug is off by default, so the flood is counted as hidden.
fn flood() -> Vec<LogStep> {
    let line = |text: &str| LogStep::Line(text.to_owned());
    let mut script: Vec<LogStep> = [
        "14:05:02.101 INFO  payments-gateway 7.0.0 starting",
        "14:05:02.412 INFO  loading config from /etc/gateway/config.yaml",
        "14:05:02.930 INFO  listening on :8443",
        "14:05:03.114 INFO  GET /healthz 200 1ms",
        "14:05:04.077 INFO  POST /v1/charges 201 88ms",
        "14:05:04.640 INFO  POST /v1/charges 201 91ms",
        "14:05:05.002 WARN  ledger-db.example.com:5432 slow to resolve (1.2s)",
        "14:05:05.350 INFO  GET /healthz 200 1ms",
        "14:05:06.118 INFO  POST /v1/charges 201 95ms",
        "14:05:06.771 WARN  retrying ledger write (attempt 2 of 5)",
        "14:05:07.040 INFO  POST /v1/charges 201 102ms",
        "14:05:07.418 INFO  GET /healthz 200 1ms",
    ]
    .iter()
    .map(|t| line(t))
    .collect();
    script.push(LogStep::Wait(Duration::from_millis(600)));
    for n in 0..25_000_u32 {
        script.push(LogStep::Line(format!(
            "14:05:{:02}.{:03} DEBUG pool probe {n}: connection reused",
            8 + n / 5_000,
            n % 1000
        )));
    }
    script.push(LogStep::Wait(Duration::from_millis(600)));
    script.extend(
        [
            "14:05:14.002 INFO  POST /v1/charges 201 99ms",
            "14:05:14.310 ERROR ledger write failed: connection reset by peer",
            "14:05:14.311 WARN  circuit open for ledger-db for 30s",
            "14:05:14.900 INFO  GET /healthz 200 1ms",
            "14:05:15.002 FATAL dial tcp ledger-db.example.com:5432: connect: connection refused",
        ]
        .iter()
        .map(|t| line(t)),
    );
    script
}

impl Scripted {
    fn plays_longer(&self, request: &LogRequest) -> bool {
        (self.json && request.pod == CHECKOUT)
            || (request.namespace == "payments" && (request.pod == GATEWAY || request.pod == FRAUD))
    }
}

impl ClusterBackend for Scripted {
    kubecortex_api::delegate_wave4_reads!(self, demo);
    kubecortex_api::delegate_reveal!(self, demo);
    kubecortex_api::delegate_wave5!(self, demo);
    kubecortex_api::delegate_wave6!(self, demo);

    fn list_contexts(&self) -> Result<Vec<ContextInfo>, kubecortex_api::BackendError> {
        self.demo.list_contexts()
    }
    fn watch_deployments(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<kubecortex_core::DeploymentRow>,
    ) -> BoxFuture {
        self.demo.watch_deployments(context, scope, sink)
    }
    fn watch_nodes(
        &self,
        context: ContextId,
        sink: WatchSink<kubecortex_core::NodeRow>,
    ) -> BoxFuture {
        self.demo.watch_nodes(context, sink)
    }
    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        self.demo.watch_namespaces(context, sink)
    }
    fn watch_pods(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture {
        self.demo.watch_pods(context, scope, sink)
    }
    fn prepare(
        &self,
        action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        self.demo.prepare(action, target)
    }
    fn execute(
        &self,
        action: &Action,
        target: &ObjectRef,
        resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        self.demo.execute(action, target, resource_version)
    }
    fn get_pod(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>> {
        self.demo.get_pod(context, namespace, name)
    }
    fn get_yaml(&self, target: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        self.demo.get_yaml(target)
    }
    fn watch_events(
        &self,
        context: ContextId,
        scope: ReadScope,
        involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        self.demo.watch_events(context, scope, involved, sink)
    }
    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        if self.plays_longer(&request) {
            self.longer.stream_logs(request, sink)
        } else {
            self.demo.stream_logs(request, sink)
        }
    }
}

fn harness(dark: bool, json: bool) -> H {
    let app = App::new(
        Arc::new(Scripted::new(json)),
        Arc::new(FixedClock),
        Arc::new(|| {}),
    )
    .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("screens-example-installed");
                if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                    app.show(ui);
                } else {
                    kubecortex_app::theme::install(ui.ctx());
                    ui.ctx().data_mut(|d| d.insert_temp(id, true));
                }
            },
            app,
        );
    h.ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    h
}

fn wait_for(h: &mut H, what: &str, ready: impl Fn(&H) -> bool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        h.step();
        if ready(h) {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("timed out waiting for {what}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn has(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(4);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

/// Opens `staging-eu`, its Pods screen, the pod's detail and the Logs tab.
fn open_logs(h: &mut H, pod: &str) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(h, "the namespaces answer", |h| has(h, "Live, watching"))?;
    if let Some(entry) = h.get_all_by_label("Pods").next() {
        entry.click();
    }
    wait_for(h, "live pods", |h| has(h, "Live, watching 8 pods"))?;
    h.get_by_label(pod).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_for(h, "the detail", |h| has(h, "Collapse"))?;
    wait_for(h, "the pod", |h| h.query_by_label("Containers").is_some())?;
    h.get_by_label("Logs tab").click();
    h.run_steps(2);
    Ok(())
}

fn type_filter(h: &mut H, text: &str) {
    h.get_by_role(egui::accesskit::Role::TextInput).focus();
    h.run_steps(1);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(text);
    h.run_steps(2);
}

fn main() -> Result<()> {
    let mut h = harness(false, false);
    open_logs(&mut h, CHECKOUT)?;
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"))?;
    save(&mut h, "logs-follow")?;
    type_filter(&mut h, "payments");
    save(&mut h, "logs-filtered")?;

    let mut h = harness(true, false);
    open_logs(&mut h, CHECKOUT)?;
    wait_for(&mut h, "the lines", |h| has(h, "queued order 7731"))?;
    save(&mut h, "logs-follow-dark")?;

    // The first twelve lines arrive; then the flood runs while no frame is drawn, so the view
    // falls behind by more than the ring holds.
    let mut h = harness(false, false);
    open_logs(&mut h, GATEWAY)?;
    wait_for(&mut h, "the first lines", |h| {
        has(h, "loading config from /etc/gateway/config.yaml")
    })?;
    std::thread::sleep(Duration::from_millis(2500));
    wait_for(&mut h, "the dropped marker", |h| {
        has(h, "lines dropped here")
    })?;
    save(&mut h, "logs-dropped")?;

    for (dark, name) in [(true, "logs-json-dark"), (false, "logs-json")] {
        let mut h = harness(dark, true);
        open_logs(&mut h, CHECKOUT)?;
        wait_for(&mut h, "the JSON line", |h| has(h, "request"))?;
        save(&mut h, name)?;
    }

    let mut h = harness(false, false);
    open_logs(&mut h, FRAUD)?;
    wait_for(&mut h, "the failure", |h| {
        has(h, "You cannot read these logs")
    })?;
    save(&mut h, "logs-failed")?;
    Ok(())
}
