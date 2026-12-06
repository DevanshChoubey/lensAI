//! Renders the Wave 7 screens (the assistant panel, every Settings pane, every lock state) to PNG files:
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
use kubecortex_api::{
    AssistantParts, FixtureAuthenticator, FixtureHandle, FixtureScript, FixtureSignIn, KeyVault,
    SettingsStore,
};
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

/// Services with a memory vault: the example never touches the system keychain.
fn services(
    vault: KeyVault,
    auth: Option<Vec<FixtureSignIn>>,
    endpoint: Option<&str>,
) -> (Services, FixtureHandle) {
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let mut settings = kubecortex_core::Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    if let Some(endpoint) = endpoint {
        settings.assistant.provider = Some(kubecortex_core::ProviderKind::Compatible);
        settings.assistant.endpoint = Some(endpoint.to_owned());
        settings.assistant.model = Some("example-large".to_owned());
    }
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        authenticator: auth.map(|script| {
            Arc::new(FixtureAuthenticator::new(script)) as Arc<dyn kubecortex_api::Authenticator>
        }),
        assistant: Some(AssistantParts::from_fixture(&handle)),
        vault: Some(vault),
    };
    (services, handle)
}

fn ctrl(h: &mut H, key: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run_steps(3);
}

/// Opens the Settings pane `title` from the pane list (the top bar also has an "Assistant" icon).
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

/// The mock's provider host (`AI_HOST`), for the Settings screens.
const MOCK_HOST: &str = "https://api.example.com/v1";
/// A model on this machine, which needs no key: the Ask why flow of the fixture.
const LOCAL: &str = "http://127.0.0.1:11434/v1";

/// Every pane, each with a text only that pane draws (so a pane that was not reached fails).
const PANES: [(&str, &str, &str); 11] = [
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
    (
        "Assistant",
        "assistant",
        "Both buttons contact the provider.",
    ),
];

fn settings_states() -> Result<()> {
    // A system with a sign-in and a provider, key saved: every pane.
    let (svc, _handle) = services(
        KeyVault::memory_with_key("fictional-key"),
        Some(vec![]),
        Some(MOCK_HOST),
    );
    let (mut h, _clock) = harness(svc, false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::Comma);
    for (title, name, marker) in PANES {
        pane(&mut h, title)?;
        // The keychain answers on its own thread: wait for the key row of the pane's state.
        let ready = if name == "assistant" {
            "Remove"
        } else {
            marker
        };
        wait_for(&mut h, ready, |h| has(h, ready))?;
        h.run_steps(3);
        expect(&h, marker)?;
        let name = if name == "assistant" {
            "assistant-key-saved"
        } else {
            name
        };
        save(&mut h, &format!("wave7-settings-{name}"))?;
    }
    // Assistant with nothing set up, a keychain with no key.
    let (svc, _handle) = services(KeyVault::memory(), Some(vec![]), None);
    let (mut h, _clock) = harness(svc, false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::Comma);
    pane(&mut h, "Assistant")?;
    wait_for(&mut h, "the key field", |h| {
        has(h, "Save to the system keychain")
    })?;
    h.run_steps(3);
    save(&mut h, "wave7-settings-assistant-nokey")?;
    // The keychain is not available.
    let (svc, _handle) = services(
        KeyVault::memory_unavailable(),
        Some(vec![]),
        Some(MOCK_HOST),
    );
    let (mut h, _clock) = harness(svc, false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::Comma);
    pane(&mut h, "Assistant")?;
    wait_for(&mut h, "the keychain notice", |h| {
        has(h, "The system keychain is not available")
    })?;
    h.run_steps(3);
    save(&mut h, "wave7-settings-assistant-keychain-missing")?;
    // No system sign-in: the Security pane's disabled lock rows.
    let (svc, _handle) = services(KeyVault::memory(), None, None);
    let (mut h, _clock) = harness(svc, false);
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
    let (svc, _handle) = services(KeyVault::memory(), Some(script), None);
    let (mut h, clock) = harness(svc, false);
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

/// Services for a provider on this machine with a key saved, answering from `handle`'s script.
fn ready_services(handle: &FixtureHandle) -> Services {
    let mut settings = kubecortex_core::Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    settings.assistant.provider = Some(kubecortex_core::ProviderKind::Compatible);
    settings.assistant.endpoint = Some(LOCAL.to_owned());
    settings.assistant.model = Some("example-large".to_owned());
    Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        authenticator: None,
        assistant: Some(AssistantParts::from_fixture(handle)),
        vault: Some(KeyVault::memory_with_key("fictional-key")),
    }
}

/// Types `question` into the panel's composer and presses Enter.
fn ask(h: &mut H, question: &str) -> Result<()> {
    {
        let input = h
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
            .next()
            .or_else(|| h.get_all_by_role(egui::accesskit::Role::TextInput).next())
            .context("the composer")?;
        input.click();
    }
    h.run_steps(2);
    h.event(egui::Event::Text(question.to_owned()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    Ok(())
}

/// One live conversation against the fixture assistant scripted as `script`: the panel as it is
/// once `marker` is on screen, saved as `wave7-panel-<name>`.
fn live(script: FixtureScript, name: &str, marker: &str) -> Result<()> {
    let handle = FixtureHandle::new(script);
    let (mut h, _clock) = harness(ready_services(&handle), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    ask(&mut h, "Why is payments-gateway failing?")?;
    wait_for(&mut h, marker, |h| has(h, marker))?;
    save(&mut h, &format!("wave7-panel-{name}"))
}

/// "reading", then Stop, then "stopped".
fn reading_and_stopped() -> Result<()> {
    let handle = FixtureHandle::new(FixtureScript::Reading);
    let (mut h, _clock) = harness(ready_services(&handle), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    ask(&mut h, "Is anything wrong in the checkout namespace?")?;
    wait_for(&mut h, "Stop", |h| has(h, "Stops the reads"))?;
    save(&mut h, "wave7-panel-reading")?;
    if let Some(stop) = h
        .get_all_by_label_contains("Stop")
        .find(|n| n.rect().width() < 120.0)
    {
        stop.click();
    }
    wait_for(&mut h, "stopped", |h| has(h, "Ask again"))?;
    save(&mut h, "wave7-panel-stopped")
}

/// The proposal's own confirmation, opened from "Review and confirm".
fn review() -> Result<()> {
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let (mut h, _clock) = harness(ready_services(&handle), false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    ask(&mut h, "Why is payments-gateway failing?")?;
    wait_for(&mut h, "the proposal", |h| has(h, "Review and confirm"))?;
    if let Some(button) = h.get_all_by_label("Review and confirm").next() {
        button.click();
    }
    wait_for(&mut h, "the dialog", |h| {
        has(h, "Proposed by the assistant")
    })?;
    save(&mut h, "wave7-proposal-confirm")
}

/// The panel live against each fixture script, then Stop and the proposal's review.
fn panel_states() -> Result<()> {
    live(
        FixtureScript::AnswerAndProposal,
        "live-answer",
        "Review and confirm",
    )?;
    live(FixtureScript::CutOff, "live-cutoff", "Ask it to continue")?;
    live(
        FixtureScript::Stale,
        "live-stale",
        "Part of this answer is stale",
    )?;
    live(
        FixtureScript::SecretRequest,
        "live-secret",
        "Open the Secret",
    )?;
    live(
        FixtureScript::KeyRejected,
        "live-keybad",
        "The provider rejected the key",
    )?;
    live(
        FixtureScript::Unreachable,
        "live-unreachable",
        "Could not reach",
    )?;
    live(
        FixtureScript::RateLimited,
        "live-ratelimit",
        "rate limiting this key",
    )?;
    reading_and_stopped()?;
    review()?;
    Ok(())
}

fn assistant_states() -> Result<()> {
    // No provider yet: the panel says what is still needed.
    let (svc, _handle) = services(KeyVault::memory(), None, None);
    let (mut h, _clock) = harness(svc, false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    save(&mut h, "wave7-panel-setup")?;

    // Ready: Ask why on the crash notice, then the answer and its proposal.
    let (svc, _handle) = services(
        KeyVault::memory_with_key("fictional-key"),
        None,
        Some(LOCAL),
    );
    let (mut h, _clock) = harness(svc, false);
    open(&mut h, egui::Key::Num2, "Pods")?;
    ctrl(&mut h, egui::Key::I);
    save(&mut h, "wave7-panel-ready")?;
    wait_for(&mut h, "the pod row", |h| {
        has(h, "payments-gateway-66b4d7c8f-lm5sd")
    })?;
    if let Some(row) = h
        .get_all_by_label_contains("payments-gateway-66b4d7c8f-lm5sd")
        .next()
    {
        row.click();
    }
    h.key_press(egui::Key::Enter);
    wait_for(&mut h, "the crash notice", |h| {
        h.query_all_by_label("Ask why").next().is_some()
    })?;
    save(&mut h, "wave7-ask-why-button")?;
    if let Some(button) = h.get_all_by_label("Ask why").next() {
        button.click();
    }
    wait_for(&mut h, "the proposal", |h| has(h, "Review and confirm"))?;
    save(&mut h, "wave7-panel-answer")?;
    Ok(())
}

fn main() -> Result<()> {
    settings_states()?;
    lock_states()?;
    assistant_states()?;
    panel_states()?;
    Ok(())
}
