//! Renders the Delivery screens (Wave 29 and 30) to PNG files for comparing side by side with the
//! mock's states in `design/mock/index.html`: `cargo run -p kubecortex-app --example delivery`.
//! Files go to `target/screens/delivery-*.png`, at 1600x1000.
//!
//! It drives the app headlessly over `FixtureBackend` (fictional data, no cluster) and renders
//! with `egui_kittest`'s wgpu renderer. It needs a wgpu adapter (a GPU or a software one such as
//! lavapipe); no test and no gate uses it. It never sends input to a real window.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, fixture_epoch};
use kubecortex_app::app::App;
use kubecortex_app::shell::ClockZone;
use kubecortex_core::{Access, Clock, CrdSeen, OperatorFamily};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

/// The mock's renders are 1600x1000.
const SIZE: egui::Vec2 = egui::vec2(1600.0, 1000.0);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

fn harness(backend: FixtureBackend, dark: bool) -> H {
    let app = App::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    let h = Harness::builder().with_size(SIZE).wgpu().build_ui_state(
        |ui, app: &mut App| {
            let id = egui::Id::new("delivery-example-installed");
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
    h.query_all_by_label_contains(text).next().is_some()
}

/// Opens `staging-eu` (Alt+2) and then `screen` through the Go to palette.
fn open(backend: FixtureBackend, dark: bool, screen: &str) -> Result<H> {
    let mut h = harness(backend, dark);
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "the context", |h| has(h, "Live, watching"))?;
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(6);
    Ok(h)
}

/// Clicks the last widget labelled exactly `text`.
fn click(h: &mut H, text: &str) -> Result<()> {
    let Some(node) = h.query_all_by_label(text).next_back() else {
        bail!("nothing labelled {text}");
    };
    node.click();
    h.run_steps(6);
    Ok(())
}

/// Clicks the first widget whose label contains `text`.
fn click_containing(h: &mut H, text: &str) -> Result<()> {
    let Some(node) = h.query_all_by_label_contains(text).next() else {
        bail!("nothing labelled with {text}");
    };
    node.click();
    h.run_steps(6);
    Ok(())
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(6);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("delivery-{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn demo() -> FixtureBackend {
    FixtureBackend::demo_dropping_after(Duration::from_hours(1))
}

fn forbidden() -> CrdSeen {
    CrdSeen::Present {
        served: OperatorFamily::ArgoCd
            .known_versions()
            .iter()
            .map(|v| (*v).to_owned())
            .collect(),
        access: Access::Forbidden,
    }
}

fn home_shots() -> Result<()> {
    for dark in [false, true] {
        let suffix = if dark { "-dark" } else { "" };
        let mut h = open(demo(), dark, "Delivery")?;
        wait_for(&mut h, "the home", |h| has(h, "Needs attention"))?;
        save(&mut h, &format!("home{suffix}"))?;
    }
    let mut h = open(
        FixtureBackend::demo_without_flux_served(),
        false,
        "Delivery",
    )?;
    wait_for(&mut h, "the home", |h| has(h, "Needs attention"))?;
    save(&mut h, "home-flux-not-installed")?;
    let mut h = open(
        FixtureBackend::demo_without_argo(&forbidden()),
        false,
        "Delivery",
    )?;
    wait_for(&mut h, "the home", |h| has(h, "Needs attention"))?;
    save(&mut h, "home-argo-forbidden")?;
    Ok(())
}

fn list_shots() -> Result<()> {
    for dark in [false, true] {
        let suffix = if dark { "-dark" } else { "" };
        let mut h = open(demo(), dark, "GitOps applications")?;
        wait_for(&mut h, "the list", |h| has(h, "checkout"))?;
        save(&mut h, &format!("list-apps{suffix}"))?;
    }
    let mut h = open(demo(), false, "GitOps applications")?;
    wait_for(&mut h, "the list", |h| has(h, "checkout"))?;
    click(&mut h, "Sources")?;
    save(&mut h, "list-sources")?;
    click(&mut h, "Projects")?;
    save(&mut h, "list-projects")?;
    // The mode switch's own "Applications" (the Projects table has a column of that name too).
    let switch = h
        .query_all_by_label("Applications")
        .next()
        .context("the mode switch")?;
    switch.click();
    h.run_steps(6);
    click_containing(&mut h, "Cards")?;
    save(&mut h, "list-cards")?;
    let mut h = open(
        FixtureBackend::demo_without_flux_served(),
        false,
        "GitOps applications",
    )?;
    wait_for(&mut h, "the list", |h| has(h, "checkout"))?;
    save(&mut h, "list-argo-only")?;
    let mut h = open(
        FixtureBackend::demo_without_argo(&CrdSeen::Absent),
        false,
        "GitOps applications",
    )?;
    wait_for(&mut h, "the list", |h| has(h, "legacy-chart"))?;
    save(&mut h, "list-flux-only")?;
    Ok(())
}

/// The `checkout` page over the owned objects (Argo CD 3, health kept in the app tree).
fn checkout(dark: bool) -> Result<H> {
    let mut h = open(
        FixtureBackend::demo_with_owned_app_tree(),
        dark,
        "Argo CD applications",
    )?;
    wait_for(&mut h, "the list", |h| has(h, "checkout"))?;
    click(&mut h, "checkout")?;
    wait_for(&mut h, "the pane", |h| has(h, "Application in"))?;
    click(&mut h, "Expand")?;
    h.run_steps(20);
    Ok(h)
}

fn page_shots() -> Result<()> {
    for dark in [false, true] {
        let suffix = if dark { "-dark" } else { "" };
        let mut h = checkout(dark)?;
        save(&mut h, &format!("page-graph-all{suffix}"))?;
    }
    let mut h = checkout(false)?;
    click(&mut h, "Workloads")?;
    save(&mut h, "page-graph-workloads")?;
    click(&mut h, "Everything")?;
    click(&mut h, "Table")?;
    save(&mut h, "page-table")?;
    click_containing(&mut h, "Degraded (")?;
    save(&mut h, "page-table-filtered")?;
    click(&mut h, "Changes")?;
    save(&mut h, "page-changes")?;
    click(&mut h, "Activity")?;
    save(&mut h, "page-activity")?;
    let mut h = open(
        FixtureBackend::demo_checkout_degraded(),
        false,
        "Argo CD applications",
    )?;
    wait_for(&mut h, "the list", |h| has(h, "checkout"))?;
    click(&mut h, "checkout")?;
    wait_for(&mut h, "the pane", |h| has(h, "Application in"))?;
    click_containing(&mut h, "Deployment is Degraded")?;
    save(&mut h, "page-issue-pane")?;
    Ok(())
}

fn issue_shot() -> Result<()> {
    let mut h = open(
        FixtureBackend::demo_without_argo(&forbidden()),
        false,
        "GitOps applications",
    )?;
    wait_for(&mut h, "the list", |h| has(h, "legacy-chart"))?;
    click_containing(&mut h, "Argo CD cannot be listed (refused)")?;
    save(&mut h, "list-issue-pane")?;
    Ok(())
}

fn main() -> Result<()> {
    let only = std::env::args().nth(1).unwrap_or_default();
    if only.is_empty() || only == "home" {
        home_shots()?;
    }
    if only.is_empty() || only == "list" {
        list_shots()?;
        issue_shot()?;
    }
    if only.is_empty() || only == "page" {
        page_shots()?;
    }
    Ok(())
}
