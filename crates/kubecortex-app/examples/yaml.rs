//! Renders the Edit YAML screen to PNG files for comparing with `design/mock/index.html`
//! (`#screen=yaml&yaml=ok|invalid|rejected|conflict`): `cargo run -p kubecortex-app --example yaml
//! --features demo`. Files go to `target/screens/yaml-<state>.png`, plus `yaml-apply.png` for the
//! apply confirmation.
//!
//! Like the other examples it drives the app headlessly over `FixtureBackend` (fictional data, no
//! cluster) and renders with `egui_kittest`'s wgpu renderer, so it needs a wgpu adapter. No test
//! and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{ApplyBehavior, FixtureBackend, fixture_epoch};
use kubecortex_app::app::App;
use kubecortex_app::shell::ClockZone;
use kubecortex_core::Clock;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type H = Harness<'static, App>;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

fn harness(backend: FixtureBackend, dark: bool) -> H {
    let app = App::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("yaml-example-installed");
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
    let deadline = Instant::now() + Duration::from_secs(15);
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

/// Opens Edit YAML for the mock's deployment `payments-gateway` and waits for its text.
fn open_editor(h: &mut H) -> Result<()> {
    wait_for(h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(h, "the namespaces answer", |h| has(h, "Live, watching"))?;
    if let Some(entry) = h.get_all_by_label("Deployments").next() {
        entry.click();
    }
    wait_for(h, "the deployments", |h| has(h, "payments-gateway"))?;
    h.get_by_label("payments-gateway").click();
    h.run_steps(2);
    h.key_press(egui::Key::Y);
    wait_for(h, "the editor", |h| {
        h.query_all_by_label("Edit YAML").next().is_some() && !has(h, "Reading the object")
    })?;
    h.run_steps(3);
    Ok(())
}

/// The mock's edit: the image goes from 7.0.0 back to 6.4.2.
fn edit_image(h: &mut H) {
    h.state_mut()
        .edit_text_with(|text| text.replacen(":7.0.0", ":6.4.2", 1));
    h.run_steps(2);
}

fn dry_run(h: &mut H, answer: &str) -> Result<()> {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Enter);
    wait_for(h, "the dry run", |h| has(h, answer))
}

fn save(h: &mut H, name: &str) -> Result<()> {
    h.run_steps(4);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("yaml-{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn main() -> Result<()> {
    for (dark, suffix) in [(false, ""), (true, "-dark")] {
        // ok: the dry run passes, Diff is shown.
        let mut h = harness(
            FixtureBackend::demo_with_apply(&ApplyBehavior::Accept),
            dark,
        );
        open_editor(&mut h)?;
        save(&mut h, &format!("edit{suffix}"))?;
        edit_image(&mut h);
        dry_run(&mut h, "Server dry run passed")?;
        save(&mut h, &format!("ok{suffix}"))?;
        if suffix.is_empty() {
            h.key_press_modifiers(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Enter,
            );
            wait_for(&mut h, "the apply dialog", |h| has(h, "Apply changes?"))?;
            save(&mut h, "apply")?;
        }
    }

    // invalid: the mock's `replicas: [3` on line 9.
    let mut h = harness(
        FixtureBackend::demo_with_apply(&ApplyBehavior::Accept),
        false,
    );
    open_editor(&mut h)?;
    h.state_mut()
        .edit_text_with(|text| text.replacen("replicas: 3", "replicas: [3", 1));
    h.run_steps(2);
    dry_run(&mut h, "Not valid YAML")?;
    save(&mut h, "invalid")?;

    let rejected = ApplyBehavior::Reject(FixtureBackend::MOCK_WEBHOOK_REJECTION.to_owned());
    let mut h = harness(FixtureBackend::demo_with_apply(&rejected), false);
    open_editor(&mut h)?;
    edit_image(&mut h);
    dry_run(&mut h, "Server dry run rejected")?;
    save(&mut h, "rejected")?;

    let mut h = harness(
        FixtureBackend::demo_with_apply(&ApplyBehavior::MovedBeforePrepare),
        false,
    );
    open_editor(&mut h)?;
    edit_image(&mut h);
    dry_run(&mut h, "Conflict:")?;
    save(&mut h, "conflict")?;

    wave5_states()?;
    Ok(())
}

/// The states added in the Wave 5 close-out: a conflict at confirm and a Secret.
fn wave5_states() -> Result<()> {
    // The object moved after the dry run: the confirmation reports the conflict and keeps the
    // checks that ran (Wave 5 close-out).
    let mut h = harness(
        FixtureBackend::demo_with_apply(&ApplyBehavior::MovedAfterPrepare),
        false,
    );
    open_editor(&mut h)?;
    edit_image(&mut h);
    dry_run(&mut h, "Server dry run passed")?;
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::Enter,
    );
    wait_for(&mut h, "the apply dialog", |h| has(h, "Apply changes?"))?;
    h.run_steps(5);
    h.get_by_label("Apply changes").click();
    wait_for(&mut h, "the conflict", |h| has(h, "Conflict"))?;
    save(&mut h, "conflict-confirm")?;

    // A Secret is never read by the editor: the screen says it is not supported.
    let mut h = harness(
        FixtureBackend::demo_with_apply(&ApplyBehavior::Accept),
        false,
    );
    wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_for(&mut h, "the namespaces answer", |h| {
        has(h, "Live, watching")
    })?;
    if let Some(entry) = h.get_all_by_label("Secrets").next() {
        entry.click();
    }
    wait_for(&mut h, "the context to be live", |h| {
        has(h, "Live, watching")
    })?;
    let secret = kubecortex_core::ObjectRef {
        context: kubecortex_core::ContextId("staging-eu".to_owned()),
        namespace: Some("payments".to_owned()),
        kind: kubecortex_core::ResourceKind::Secret,
        name: "payments-gateway-db".to_owned(),
    };
    if !h.state_mut().open_editor_for(secret) {
        bail!("the editor did not open");
    }
    wait_for(&mut h, "the not-supported notice", |h| {
        has(h, "Not supported")
    })?;
    save(&mut h, "secret")?;
    Ok(())
}
