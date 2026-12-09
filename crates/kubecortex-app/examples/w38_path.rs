//! Renders the Wave 38 screens (the Path tab, its live checks, and the Traffic section) to PNG,
//! one file per state of the mock: `cargo run -p kubecortex-app --example w38_path`. Files go to the
//! directory in `W38_OUT` (default `target/screens/`):
//!
//! - `gpath-degraded`, `gpath-nopods`, `gpath-unsup`: the Service `payments-gateway`.
//! - `gpsrc-checkout`, `gpsrc-ingress`, `gpsrc-route`: where the path starts.
//! - `gprobe-notrun`, `gprobe-ran`, `gprobe-proxy403`: the live checks of that Service.
//! - `gvia-pc`, `gvia-proxy`: the Ingress `shop` checked from this computer, and the Service
//!   checked through the proxy.
//! - `gred-values`, `gred-partial`, `gred-nomesh`, `gred-noprom`: the Traffic section of the
//!   Deployment `checkout-api`.
//!
//! Headless over `FixtureBackend` (fictional data). Nothing is sent anywhere: the live checks are
//! scripted (a fake probe, a scripted service proxy). Rendered with `egui_kittest`'s wgpu
//! renderer; it needs a wgpu adapter. No test and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::path::fixtures::{GatewayState, script_demo};
use kubecortex_api::{
    FixtureBackend, PromScenario, ProxyAnswer, ScriptedProbe, SettingsStore, mock_kube_prom,
};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{
    Clock, ContextId, Freshness, LiveCheck, LiveOutcome, LiveRow, LiveState, MetricsSource,
    ObjectRef, QueryError, QueryErrorKind, QueryResult, ResourceKind, ResultScope, Settings,
    Snapshot, Target,
};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

type H = Harness<'static, App>;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> std::time::SystemTime {
        kubecortex_api::fixture_epoch()
    }
}

fn has(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn wait_for(h: &mut H, what: &str, ready: impl Fn(&H) -> bool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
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

fn click(h: &mut H, label: &str) -> Result<()> {
    let Some(node) = h.get_all_by_label(label).next() else {
        bail!("nothing labelled {label}");
    };
    node.click();
    h.run_steps(3);
    Ok(())
}

fn click_containing(h: &mut H, text: &str) -> Result<()> {
    let Some(node) = h.query_all_by_label_contains(text).next() else {
        bail!("nothing containing {text}");
    };
    node.click();
    h.run_steps(3);
    Ok(())
}

fn go(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(6);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::env::var_os("W38_OUT")
        .map_or_else(|| std::path::PathBuf::from("target/screens"), Into::into);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn app_over(
    backend: FixtureBackend,
    settings: Settings,
    probe: Option<ScriptedProbe>,
) -> Result<H> {
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        live_probe: probe.map(|p| Arc::new(p) as Arc<dyn kubecortex_api::LiveProbe>),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(backend),
        Arc::new(FixedClock),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("w38-path-installed");
                if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                    app.show(ui);
                } else {
                    kubecortex_app::theme::install(ui.ctx());
                    ui.ctx().data_mut(|d| d.insert_temp(id, true));
                }
            },
            app,
        );
    h.ctx.set_theme(egui::Theme::Light);
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "the namespaces answer", |h| {
        has(h, "Live, watching")
    })?;
    Ok(h)
}

fn gateway() -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Service,
        name: "payments-gateway".to_owned(),
    }
}

fn answered(status: u16, took_millis: u64) -> QueryResult<ProxyAnswer> {
    QueryResult::Value(Snapshot {
        value: ProxyAnswer {
            status,
            took_millis,
        },
        freshness: Freshness::Snapshot {
            at: kubecortex_api::fixture_epoch(),
        },
        scope: ResultScope::Complete,
    })
}

fn forbidden() -> QueryResult<ProxyAnswer> {
    QueryResult::Error(QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: ContextId("staging-eu".to_owned()),
            namespace: Some("payments".to_owned()),
            kind: "Service proxy".to_owned(),
            name: None,
        },
        message: "services \"payments-gateway:80\" is forbidden: User \"example-user\" cannot get \
                  resource \"services/proxy\" in API group \"\" in the namespace \"payments\""
            .to_owned(),
    })
}

fn scripted(state: GatewayState) -> FixtureBackend {
    let backend = FixtureBackend::demo();
    script_demo(&backend, "staging-eu", state);
    backend.script_proxy(&gateway(), "80", answered(200, 41));
    backend
}

fn open_service_path(h: &mut H, wait: &str) -> Result<()> {
    go(h, "Services");
    wait_for(h, "the service rows", |h| has(h, "payments-gateway"))?;
    click(h, "payments-gateway")?;
    wait_for(h, "the pane", |h| has(h, "Path tab"))?;
    click(h, "Path tab")?;
    wait_for(h, "the path", |h| has(h, wait))
}

fn path_states() -> Result<()> {
    for (state, name, wait) in [
        (
            GatewayState::Degraded,
            "gpath-degraded",
            "Reaches ready pods",
        ),
        (GatewayState::NoPods, "gpath-nopods", "Broken at hop"),
        (GatewayState::UnreadKind, "gpath-unsup", "Not known whether"),
    ] {
        let mut h = app_over(scripted(state), Settings::default(), None)?;
        open_service_path(&mut h, wait)?;
        save(&mut h, name)?;
        if state == GatewayState::Degraded {
            save(&mut h, "gpsrc-checkout")?;
            save(&mut h, "gprobe-notrun")?;
            click(&mut h, "From Ingress shop")?;
            wait_for(&mut h, "the ingress start", |h| has(h, "Address"))?;
            save(&mut h, "gpsrc-ingress")?;
            click_containing(&mut h, "From HTTPRoute")?;
            wait_for(&mut h, "the route start", |h| has(h, "Gateway"))?;
            save(&mut h, "gpsrc-route")?;
        }
    }
    Ok(())
}

fn probe_states() -> Result<()> {
    let mut h = app_over(scripted(GatewayState::Degraded), Settings::default(), None)?;
    open_service_path(&mut h, "Reaches ready pods")?;
    click(&mut h, "Run through the API server proxy")?;
    wait_for(&mut h, "the proxy answer", |h| has(h, "answered 200"))?;
    save(&mut h, "gprobe-ran")?;
    save(&mut h, "gvia-proxy")?;
    let backend = scripted(GatewayState::Degraded);
    backend.script_proxy(&gateway(), "80", forbidden());
    let mut h = app_over(backend, Settings::default(), None)?;
    open_service_path(&mut h, "Reaches ready pods")?;
    click(&mut h, "Run through the API server proxy")?;
    wait_for(&mut h, "the refusal", |h| has(h, "no permission"))?;
    save(&mut h, "gprobe-proxy403")?;
    // The Ingress `shop`, checked from this computer by a scripted probe.
    let row = |check, state, detail: &str, took| LiveRow {
        check,
        state,
        detail: detail.to_owned(),
        took_millis: took,
    };
    let probe = ScriptedProbe::new(LiveOutcome::Ran {
        rows: vec![
            row(
                LiveCheck::Dns,
                LiveState::Passed,
                "shop.example.com resolves to 10.4.0.50",
                Some(12),
            ),
            row(
                LiveCheck::Tcp,
                LiveState::Passed,
                "connected to 10.4.0.50:443",
                Some(9),
            ),
            row(
                LiveCheck::Tls,
                LiveState::Passed,
                "handshake completed",
                Some(31),
            ),
            row(
                LiveCheck::Http,
                LiveState::Passed,
                "GET / answered 200 OK",
                Some(48),
            ),
        ],
    });
    let mut h = app_over(
        scripted(GatewayState::Degraded),
        Settings::default(),
        Some(probe),
    )?;
    go(&mut h, "Ingresses");
    wait_for(&mut h, "the ingress rows", |h| has(h, "shop"))?;
    click(&mut h, "shop")?;
    wait_for(&mut h, "the pane", |h| has(h, "Path tab"))?;
    click(&mut h, "Path tab")?;
    wait_for(&mut h, "the path", |h| has(h, "Run from this computer"))?;
    click(&mut h, "Run from this computer")?;
    wait_for(&mut h, "the rows", |h| has(h, "handshake completed"))?;
    save(&mut h, "gvia-pc")
}

fn traffic_states() -> Result<()> {
    let used = || {
        let mut s = Settings::default();
        s.metrics_sources.insert(
            "staging-eu".to_owned(),
            MetricsSource::use_candidate(&mock_kube_prom()),
        );
        s
    };
    let open = |prom: &PromScenario, settings: Settings| -> Result<H> {
        let mut h = app_over(
            FixtureBackend::demo_with_prometheus(Some(prom), true),
            settings,
            None,
        )?;
        go(&mut h, "Deployments");
        wait_for(&mut h, "the deployment rows", |h| has(h, "checkout-api"))?;
        click(&mut h, "checkout-api")?;
        wait_for(&mut h, "the pane", |h| has(h, "Metrics tab"))?;
        click(&mut h, "Metrics tab")?;
        Ok(h)
    };
    let mut h = open(&PromScenario::demo().with_traffic(), used())?;
    wait_for(&mut h, "the tiles", |h| has(h, "182/s"))?;
    save(&mut h, "gred-values")?;
    let partial = PromScenario::demo()
        .with_traffic()
        .without_pod_traffic("checkout", "checkout-api-7d9f8c6b5-k7c2n");
    let mut h = open(&partial, used())?;
    wait_for(&mut h, "the partial line", |h| has(h, "Partial:"))?;
    save(&mut h, "gred-partial")?;
    let mut h = open(&PromScenario::demo().with_traffic().without_mesh(), used())?;
    wait_for(&mut h, "the unsupported tiles", |h| {
        has(h, "Latency p50 and p95")
    })?;
    save(&mut h, "gred-nomesh")?;
    let mut settings = Settings::default();
    settings
        .metrics_sources
        .insert("staging-eu".to_owned(), MetricsSource::Off);
    let mut h = open(&PromScenario::demo(), settings)?;
    wait_for(&mut h, "the not set line", |h| {
        has(h, "Not set: no Prometheus")
    })?;
    save(&mut h, "gred-noprom")
}

fn main() -> Result<()> {
    let _ = UNIX_EPOCH;
    path_states()?;
    probe_states()?;
    traffic_states()
}
