//! Renders the Wave 7 screens (every Settings pane, every lock state) to PNG files:
//! `cargo run -p kubecortex-app --example wave7`. Files go to `target/screens/`.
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
use kubecortex_api::{FixtureAuthenticator, FixtureSignIn, SettingsStore};
use kubecortex_api::{FixtureBackend, fixture_epoch};
use kubecortex_app::app::{App, Services};
use kubecortex_app::shell::ClockZone;
use kubecortex_core::Clock;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

/// The fixture epoch plus the seconds the example advanced it by (the injected clock, rule C6).
struct AdvClock(AtomicU64);

impl Clock for AdvClock {
    fn now(&self) -> SystemTime {
        fixture_epoch() + Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

fn harness(services: Services, dark: bool) -> (H, Arc<AdvClock>) {
    let clock = Arc::new(AdvClock(AtomicU64::new(0)));
    let app = App::with_services(
        Arc::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1))),
        clock.clone(),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(SIZE.0, SIZE.1))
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
    (h, clock)
}

/// The window of every screenshot; the mock is resized to the same before it is shot.
const SIZE: (f32, f32) = (1440.0, 1400.0);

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

/// Opens the context on Alt+`key`, then `screen` from the sidebar.
fn open(h: &mut H, key: egui::Key, screen: &str) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, key);
    wait_for(h, "the namespaces answer", |h| {
        has(h, "Live, watching") || has(h, "Signed out.")
    })?;
    if let Some(entry) = h.get_all_by_label(screen).next() {
        entry.click();
    }
    h.run_steps(3);
    Ok(())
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

/// Services with the mock's protected context and, when `auth` is given, a scripted sign-in.
fn services(auth: Option<Vec<FixtureSignIn>>) -> Services {
    let mut settings = kubecortex_core::Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        authenticator: auth.map(|script| {
            Arc::new(FixtureAuthenticator::new(script)) as Arc<dyn kubecortex_api::Authenticator>
        }),
        audit: None,
        toolbox: None,
        app_log: None,
        sre_triage: None,
        sre_dir: None,
        history_dir: None,
        live_probe: None,
    }
}

fn ctrl(h: &mut H, key: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run_steps(3);
}

/// Opens the Settings pane `title` from the pane list.
fn pane(h: &mut H, title: &str) -> Result<()> {
    let entry = h
        .get_all_by_label(title)
        .find(|n| n.rect().min.x > 300.0 && n.rect().min.x < 700.0 && n.rect().min.y > 80.0);
    let Some(entry) = entry else {
        bail!("the Settings pane list has no entry {title:?}");
    };
    entry.click();
    h.run_steps(4);
    Ok(())
}

fn expect(h: &H, text: &str) -> Result<()> {
    if has(h, text) {
        Ok(())
    } else {
        bail!("the screen does not show {text:?}")
    }
}

/// Every pane, each with a text only that pane draws (so a pane that was not reached fails).
const PANES: [(&str, &str, &str); 10] = [
    (
        "Appearance",
        "appearance",
        "Follows the system until you choose.",
    ),
    (
        "Clusters",
        "clusters",
        "After this long a dropped watch turns the view stale.",
    ),
    (
        "MCP server",
        "mcp",
        "Lets an AI agent use the same capabilities",
    ),
    ("Agent access", "agent", "Why it stops"),
    (
        "Workspaces",
        "workspaces",
        "A workspace remembers open tabs",
    ),
    (
        "Collections",
        "collections",
        "Saved lists of objects across clusters",
    ),
    ("Audit", "audit", "Every cluster-changing action"),
    ("Backup", "backup", "Back up settings"),
    (
        "Security",
        "security",
        "Hides this window until you sign in",
    ),
    ("Updates", "updates", "Only when you turn this on."),
];

fn settings_states() -> Result<()> {
    // A system with a sign-in: every pane.
    let (mut h, _clock) = harness(services(Some(vec![])), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::Comma);
    for (title, name, marker) in PANES {
        pane(&mut h, title)?;
        wait_for(&mut h, marker, |h| has(h, marker))?;
        h.run_steps(3);
        expect(&h, marker)?;
        save(&mut h, &format!("wave7-settings-{name}"))?;
    }
    // No system sign-in: the Security pane's disabled lock rows.
    let (mut h, _clock) = harness(services(None), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::Comma);
    pane(&mut h, "Security")?;
    expect(&h, "No system sign-in is available")?;
    save(&mut h, "wave7-settings-security-unavailable")?;
    Ok(())
}

fn lock_states() -> Result<()> {
    let script = vec![
        FixtureSignIn::Cancel,
        FixtureSignIn::Fail,
        FixtureSignIn::Accept,
    ];
    let (mut h, clock) = harness(services(Some(script)), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    h.run_steps(2);
    clock.0.fetch_add(15 * 60, Ordering::SeqCst);
    h.run_steps(4);
    expect(
        &h,
        "Locked after 15 minutes without keyboard or pointer input.",
    )?;
    save(&mut h, "wave7-lock-idle")?;
    for (name, text) in [
        ("cancelled", "Sign-in cancelled"),
        ("failed", "The system did not accept the sign-in"),
    ] {
        let Some(button) = h.get_all_by_label("Unlock with system sign-in").next() else {
            bail!("the lock card has no sign-in button");
        };
        button.click();
        wait_for(&mut h, text, |h| has(h, text))?;
        h.run_steps(3);
        save(&mut h, &format!("wave7-lock-{name}"))?;
    }
    let Some(button) = h.get_all_by_label("Unlock with system sign-in").next() else {
        bail!("the lock card has no sign-in button");
    };
    button.click();
    wait_for(&mut h, "the unlock", |h| !has(h, "is locked"))?;
    ctrl(&mut h, egui::Key::L);
    expect(&h, "Locked with Ctrl+L.")?;
    save(&mut h, "wave7-lock-manual")?;
    Ok(())
}

fn main() -> Result<()> {
    settings_states()?;
    lock_states()?;
    Ok(())
}
