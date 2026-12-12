//! Renders the Wave 40 Timeline and Compare screens to PNG, one file per state of the mock:
//! `cargo run -p kubecortex-app --example w40_timeline`. Files go to the directory in `W40_OUT`
//! (default `target/screens/`):
//!
//! - `timeline`, `timeline-pane`, `timeline-partial`, `timeline-empty`, `timeline-unreadable`,
//!   `timeline-schema`, `timeline-secret`, `timeline-filter`: the Timeline and its states.
//! - `settings-context`, `clear-history`: Settings > Context > Saved history and its dialog.
//! - `compare`, `compare-noise`, `compare-only`, `compare-pods`, `compare-kinds`,
//!   `compare-secret`, `compare-one`, `compare-none`, `pods-chk`: Compare and its entry points.
//!
//! Headless over `FixtureBackend` (fictional data) and a temporary data folder. Nothing is sent
//! anywhere. Rendered with `egui_kittest`'s wgpu renderer; it needs a wgpu adapter. No test and
//! no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::changes_log::{ChangeKind, DiffLine};
use kubecortex_api::history_store::{SCHEMA_VERSION, StoredChange, file_name};
use kubecortex_api::{FixtureBackend, Scenario, SettingsStore, Step, fixture_epoch};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{
    Clock, ContextId, ContextInfo, EventRow, EventType, ResourceKind, ResultScope, Settings,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

type H = Harness<'static, App>;

const MIN: Duration = Duration::from_mins(1);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> std::time::SystemTime {
        fixture_epoch()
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
    h.run_steps(4);
    Ok(())
}

fn click_contains(h: &mut H, label: &str) -> Result<()> {
    let Some(node) = h.query_all_by_label_contains(label).next() else {
        bail!("nothing labelled like {label}");
    };
    node.click();
    h.run_steps(4);
    Ok(())
}

fn pick(h: &mut H, picker: &str, option: &str) -> Result<()> {
    wait_for(h, picker, |h| has(h, picker))?;
    // The picker's button carries its label, and so may its caption: the button is the last.
    let Some(button) = h.query_all_by_label_contains(picker).last() else {
        bail!("no picker {picker}");
    };
    button.click();
    h.run_steps(4);
    wait_for(h, option, |h| h.query_all_by_label(option).next().is_some())?;
    click(h, option)
}

/// Opens a screen through Go to (Ctrl+K): the sidebar entry may sit below the window.
fn go_to(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(6);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir =
        std::env::var_os("W40_OUT").map_or_else(|| PathBuf::from("target/screens"), Into::into);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

/// The demo's second context, staging-eu.
fn app_over(backend: FixtureBackend, history: Option<&Path>) -> Result<H> {
    app_on(backend, history, egui::Key::Num2)
}

/// The app with `row` (Alt+`row`) of the context list opened.
fn app_on(backend: FixtureBackend, history: Option<&Path>, row: egui::Key) -> Result<H> {
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        history_dir: history.map(Path::to_path_buf),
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
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("w40-installed");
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
    h.key_press_modifiers(egui::Modifiers::ALT, row);
    // The sidebar is drawn once a context is open; `lab` has no namespaces to answer.
    wait_for(&mut h, "the sidebar", |h| has(h, "Timeline"))?;
    if row == egui::Key::Num2 {
        wait_for(&mut h, "the namespaces answer", |h| {
            has(h, "Live, watching")
        })?;
    }
    Ok(h)
}

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn change(
    (ns, kind, name): (&str, ResourceKind, &str),
    (ago, change, by): (Duration, ChangeKind, Option<&str>),
    what: &str,
    diff: &[(&str, Option<&str>, Option<&str>)],
) -> Result<StoredChange> {
    let at = fixture_epoch().checked_sub(ago).context("a time")?;
    Ok(StoredChange {
        at_ms: u64::try_from(at.duration_since(std::time::UNIX_EPOCH)?.as_millis())?,
        namespace: Some(ns.to_owned()),
        kind,
        name: name.to_owned(),
        change,
        what: what.to_owned(),
        diff: diff
            .iter()
            .map(|(p, b, a)| DiffLine {
                path: (*p).to_owned(),
                before: b.map(str::to_owned),
                after: a.map(str::to_owned),
            })
            .collect(),
        by: by.map(str::to_owned),
    })
}

/// The mock's changes (fictional): a status change, a spec change, a `ConfigMap` and a Secret.
fn mock_changes() -> Result<Vec<StoredChange>> {
    Ok(vec![
        change(
            ("checkout", ResourceKind::Deployment, "checkout-api"),
            (3 * MIN, ChangeKind::Status, Some("kube-controller-manager")),
            "status.observedGeneration changed",
            &[("status.observedGeneration", Some("11"), Some("12"))],
        )?,
        change(
            ("payments", ResourceKind::Deployment, "payments-gateway"),
            (12 * MIN, ChangeKind::Spec, Some("helm")),
            "spec.template.spec.containers[api].image changed",
            &[(
                "spec.template.spec.containers[api].image",
                Some("registry.example.com/payments-gateway:6.4.2"),
                Some("registry.example.com/payments-gateway:7.0.0"),
            )],
        )?,
        change(
            ("checkout", ResourceKind::ConfigMap, "checkout-flags"),
            (27 * MIN, ChangeKind::Spec, Some("kubectl-edit")),
            "data.CART_BATCH_SIZE changed",
            &[("data.CART_BATCH_SIZE", Some("25"), Some("50"))],
        )?,
        change(
            ("checkout", ResourceKind::Secret, "orders-queue"),
            (41 * MIN, ChangeKind::Spec, None),
            "key password changed size, key vhost added (values are not stored)",
            &[
                ("data[password]", Some("24 bytes"), Some("32 bytes")),
                ("data[vhost]", None, Some("8 bytes")),
            ],
        )?,
    ])
}

fn store_text(header: &str, rows: &[StoredChange]) -> Result<String> {
    let mut text = format!("{header}\n");
    for r in rows {
        text.push_str(&serde_json::to_string(r)?);
        text.push('\n');
    }
    Ok(text)
}

fn folder(name: &str) -> Result<PathBuf> {
    let base =
        std::env::var_os("W40_OUT").map_or_else(|| PathBuf::from("target/screens"), Into::into);
    let dir = base.join("data").join(name);
    let _ignored = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn timeline_states() -> Result<()> {
    let ok = format!("{{\"schema_version\":{SCHEMA_VERSION}}}");
    let dir = folder("ok")?;
    std::fs::write(
        dir.join(file_name(&staging())),
        store_text(&ok, &mock_changes()?)?,
    )?;
    let mut h = app_over(FixtureBackend::demo(), Some(&dir))?;
    click(&mut h, "Timeline")?;
    wait_for(&mut h, "the saved changes", |h| has(h, "checkout-flags"))?;
    save(&mut h, "timeline")?;
    click(&mut h, "6 hours")?;
    save(&mut h, "timeline-filter")?;
    click(&mut h, "1 hour")?;
    click(&mut h, "Diff of orders-queue")?;
    save(&mut h, "timeline-secret")?;
    click(&mut h, "payments-gateway")?;
    wait_for(&mut h, "the pane", |h| has(h, "In this timeline"))?;
    save(&mut h, "timeline-pane")?;

    let bad = folder("unreadable")?;
    std::fs::write(bad.join(file_name(&staging())), "not json at all\n")?;
    let mut h = app_over(FixtureBackend::demo(), Some(&bad))?;
    click(&mut h, "Timeline")?;
    wait_for(&mut h, "the line", |h| has(h, "could not be read"))?;
    save(&mut h, "timeline-unreadable")?;

    let old = folder("schema")?;
    std::fs::write(old.join(file_name(&staging())), "{\"schema_version\":0}\n")?;
    let mut h = app_over(FixtureBackend::demo(), Some(&old))?;
    click(&mut h, "Timeline")?;
    wait_for(&mut h, "the line", |h| has(h, "older version"))?;
    save(&mut h, "timeline-schema")?;
    Ok(())
}

fn lab_app(events: Vec<Step<EventRow>>) -> Result<H> {
    let info = ContextInfo {
        id: ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: true,
    };
    let backend = FixtureBackend::new(vec![(
        info,
        Scenario {
            events,
            ..Scenario::default()
        },
    )]);
    // `lab` is the only context: its row is the first.
    app_on(backend, None, egui::Key::Num1)
}

fn lab_states() -> Result<()> {
    let warn = EventRow {
        namespace: "checkout".to_owned(),
        involved: ("Pod".to_owned(), "orders-worker-1".to_owned()),
        event_type: EventType::Warning,
        reason: "BackOff".to_owned(),
        message: "Back-off restarting failed container".to_owned(),
        count: 4,
        first_seen: None,
        last_seen: fixture_epoch().checked_sub(8 * MIN),
    };
    let mut h = lab_app(vec![Step::Rows(
        vec![warn],
        ResultScope::Partial {
            missing: vec!["payments".to_owned(), "ledger-sync".to_owned()],
        },
    )])?;
    click(&mut h, "Timeline")?;
    wait_for(&mut h, "the partial line", |h| has(h, "no access in 2"))?;
    save(&mut h, "timeline-partial")?;
    let mut h = lab_app(vec![Step::Rows(Vec::new(), ResultScope::Complete)])?;
    click(&mut h, "Timeline")?;
    wait_for(&mut h, "the empty card", |h| has(h, "not a filter"))?;
    save(&mut h, "timeline-empty")
}

fn settings_states() -> Result<()> {
    let ok = format!("{{\"schema_version\":{SCHEMA_VERSION}}}");
    let dir = folder("settings")?;
    std::fs::write(
        dir.join(file_name(&staging())),
        store_text(&ok, &mock_changes()?)?,
    )?;
    let mut h = app_over(FixtureBackend::demo(), Some(&dir))?;
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(4);
    wait_for(&mut h, "Settings", |h| has(h, "Appearance"))?;
    click(&mut h, "This context")?;
    // The page starts on the first context listed; pick staging-eu as a user would.
    click_contains(&mut h, "Context: ")?;
    if let Some(option) = h.query_all_by_label("staging-eu").last() {
        option.click();
    }
    h.run_steps(4);
    wait_for(&mut h, "the history row", |h| has(h, "Saved history"))?;
    wait_for(&mut h, "its size", |h| has(h, "changes saved"))?;
    save(&mut h, "settings-context")?;
    h.get_all_by_label("Clear history")
        .next()
        .context("no Clear history")?
        .click();
    h.run_steps(4);
    wait_for(&mut h, "the dialog", |h| has(h, "Clear the saved history"))?;
    save(&mut h, "clear-history")
}

fn compare_states() -> Result<()> {
    let mut h = app_over(FixtureBackend::demo(), None)?;
    go_to(&mut h, "Compare");
    wait_for(&mut h, "Compare", |h| has(h, "Object A"))?;
    save(&mut h, "compare-none")?;
    pick(&mut h, "Kind of object A", "Deployment")?;
    pick(&mut h, "Name of object A", "checkout/checkout-api")?;
    save(&mut h, "compare-one")?;
    pick(&mut h, "Kind of object B", "Deployment")?;
    pick(&mut h, "Name of object B", "checkout/cart-worker")?;
    wait_for(&mut h, "the summary", |h| has(h, "lines differ between"))?;
    save(&mut h, "compare")?;
    click_contains(&mut h, "Show managed and noisy fields")?;
    save(&mut h, "compare-noise")?;
    click_contains(&mut h, "Hide managed and noisy fields")?;
    click(&mut h, "Differences only")?;
    save(&mut h, "compare-only")?;
    pick(&mut h, "Kind of object B", "Service")?;
    // The mock refuses once both sides name an object (`pa.k !== pb.k` after `pa && pb`).
    pick(&mut h, "Name of object B", "checkout/checkout-api")?;
    wait_for(&mut h, "the refusal", |h| has(h, "Different kinds"))?;
    save(&mut h, "compare-kinds")?;
    pick(&mut h, "Kind of object A", "Secret")?;
    pick(&mut h, "Kind of object B", "Secret")?;
    pick(&mut h, "Name of object A", "payments/payments-gateway-db")?;
    pick(&mut h, "Name of object B", "checkout/checkout-api-tls")?;
    wait_for(&mut h, "the key table", |h| {
        has(h, "Key names and sizes only")
    })?;
    save(&mut h, "compare-secret")?;

    let mut h = app_over(FixtureBackend::demo(), None)?;
    click(&mut h, "Pods")?;
    wait_for(&mut h, "the pods", |h| {
        has(h, "checkout-api-7d9f8c6b5-2xkqp")
    })?;
    click(&mut h, "Select checkout-api-7d9f8c6b5-2xkqp")?;
    click(&mut h, "Select checkout-api-7d9f8c6b5-9wq4m")?;
    save(&mut h, "pods-chk")?;
    click(&mut h, "Compare selected")?;
    wait_for(&mut h, "the pods compared", |h| {
        has(h, "lines differ between")
    })?;
    save(&mut h, "compare-pods")
}

fn main() -> Result<()> {
    timeline_states()?;
    lab_states()?;
    settings_states()?;
    compare_states()
}
