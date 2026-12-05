//! Renders the confirmation dialog to PNG files for comparing with `design/mock/index.html`:
//! `cargo run -p kubecortex-app --example confirm`. Files go to `target/screens/confirm-<state>.png`.
//!
//! Like the `screens` example it drives the app headlessly over `FixtureBackend` (fictional data,
//! no cluster) and renders with `egui_kittest`'s wgpu renderer, so it needs a wgpu adapter (a GPU
//! or a software one such as lavapipe). No test and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{ActionBehavior, FixtureBackend, Scenario, Step, fixture_epoch};
use kubecortex_app::app::App;
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{
    Clock, ContextId, ContextInfo, NamespacePhase, NamespaceRow, PodPhase, PodRow, QueryErrorKind,
    ReadyCount, ResultScope,
};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

/// The pod the mock opens its dialog on (`payments-gateway-66b4d7c8f-lm5sd` in `payments`).
const POD: &str = "payments-gateway-66b4d7c8f-lm5sd";

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

fn harness(backend: FixtureBackend, dark: bool, protected: &[&str]) -> H {
    let protected = protected.iter().map(|name| ContextId((*name).to_owned()));
    let app = App::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {}))
        .with_zone(ClockZone::Utc)
        .with_protected(protected);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("confirm-example-installed");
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

fn has(h: &H, text: &str) -> bool {
    h.query_by_label_contains(text).is_some()
}

/// Opens the context on Alt+`key`, the Pods screen, selects `POD` and presses Delete.
fn open_dialog(h: &mut H, key: egui::Key, pod: &str) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_for(h, "the namespaces answer", |h| has(h, "Live, watching"))?;
    if let Some(entry) = h.get_all_by_label("Pods").next() {
        entry.click();
    }
    wait_for(h, "the pods", |h| has(h, pod))?;
    h.get_by_label(pod).click();
    h.run_steps(2);
    h.key_press(egui::Key::Delete);
    wait_for(h, "the dialog", |h| has(h, "?"))?;
    wait_for(h, "the plan", |h| !has(h, "Preparing..."))?;
    Ok(())
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(4);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("confirm-{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn pod(name: &str) -> PodRow {
    PodRow {
        namespace: "payments".to_owned(),
        name: name.to_owned(),
        phase: PodPhase::Running,
        status: "Running".to_owned(),
        ready: ReadyCount { ready: 1, total: 1 },
        restarts: 0,
        node: Some("ip-10-4-1-21.example.internal".to_owned()),
        created: fixture_epoch().checked_sub(Duration::from_hours(3)),
    }
}

/// One context `staging-eu` with the mock's pod, whose actions end as `actions` says.
fn staging(actions: ActionBehavior) -> FixtureBackend {
    let info = ContextInfo {
        id: ContextId("staging-eu".to_owned()),
        cluster: "staging-eu".to_owned(),
        server: "https://staging-eu.example.com:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/staging.yaml".into(),
        is_current: true,
    };
    let namespace = NamespaceRow {
        name: "payments".to_owned(),
        phase: NamespacePhase::Active,
        created: fixture_epoch().checked_sub(Duration::from_hours(48)),
    };
    let scenario = Scenario {
        namespaces: vec![
            Step::Rows(vec![namespace], ResultScope::Complete),
            Step::Hang,
        ],
        pods: vec![
            Step::Rows(vec![pod(POD)], ResultScope::Complete),
            Step::Hang,
        ],
        actions,
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info, scenario)])
}

fn demo() -> FixtureBackend {
    FixtureBackend::demo_dropping_after(Duration::from_hours(1))
}

fn main() -> Result<()> {
    let mut h = harness(demo(), false, &["prod-payments"]);
    open_dialog(&mut h, egui::Key::Num2, POD)?;
    save(&mut h, "ready")?;
    h.get_by_label("Delete pod").click();
    wait_for(&mut h, "the toast", |h| has(h, "was deleted"))?;
    save(&mut h, "toast")?;

    let mut h = harness(demo(), true, &["prod-payments"]);
    open_dialog(&mut h, egui::Key::Num2, POD)?;
    save(&mut h, "ready-dark")?;

    let protected_pod = "payments-gateway-5f7c9b8d6-q8r1t";
    let mut h = harness(demo(), false, &["prod-payments"]);
    open_dialog(&mut h, egui::Key::Num3, protected_pod)?;
    save(&mut h, "protected")?;
    if let Some(field) = h.get_all_by_role(Role::TextInput).last() {
        field.type_text(protected_pod);
    }
    h.run_steps(2);
    save(&mut h, "protected-typed")?;

    let reject = ActionBehavior::Reject(
        QueryErrorKind::Forbidden,
        "pods \"payments-gateway-66b4d7c8f-lm5sd\" is forbidden: the user cannot delete pods in \
         namespace payments"
            .to_owned(),
    );
    let mut h = harness(staging(reject), false, &[]);
    open_dialog(&mut h, egui::Key::Num1, POD)?;
    save(&mut h, "rejected")?;

    let mut h = harness(staging(ActionBehavior::Conflict), false, &[]);
    open_dialog(&mut h, egui::Key::Num1, POD)?;
    h.get_by_label("Delete pod").click();
    wait_for(&mut h, "the conflict", |h| {
        has(h, "changed since you confirmed")
    })?;
    save(&mut h, "conflict")?;
    Ok(())
}
