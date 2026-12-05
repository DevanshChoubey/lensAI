//! Renders every main screen over the demo backend, dark and light, at 1440x900 and at a narrow
//! width, for the Wave 7 polish pass: `cargo run -p kubecortex-app --example polish --offline [filter]`.
//! Files go to `target/polish/<WxH>-<theme>-<screen>.png`; the optional `filter` keeps only the
//! screens whose slug contains it (`w28` draws the Wave 28 states: the window pill, the switcher
//! and the macOS frame). The mock is shot at the same sizes for comparison with
//! `google-chrome --headless=new --window-size=1440,900 --screenshot=out.png
//! "file:///.../design/mock/index.html#screen=pods&theme=dark"`.
//!
//! It needs a wgpu adapter (a GPU or a software one such as lavapipe); no test and no gate uses
//! it. It never sends input to a real window.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result, bail};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{FixtureBackend, fixture_epoch};
use kubecortex_app::app::App;
use kubecortex_app::shell::{ClockZone, NAV_GROUPS};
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

const SIZES: [(f32, f32); 2] = [(1440.0, 900.0), (900.0, 700.0)];

fn harness(size: (f32, f32), dark: bool) -> H {
    let backend = FixtureBackend::demo_dropping_after(Duration::from_hours(1));
    let app = App::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    let h = Harness::builder()
        .with_size(egui::vec2(size.0, size.1))
        .wgpu()
        .build_ui_state(
            |ui, app: &mut App| {
                let id = egui::Id::new("polish-example-installed");
                if ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                    // The harness wraps the app in a panel frame with an 8 px margin; the app
                    // gets the whole window, as a real one does.
                    let window = ui.ctx().content_rect();
                    ui.scope_builder(egui::UiBuilder::new().max_rect(window), |ui| app.show(ui));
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

fn slug(title: &str) -> String {
    title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

fn save(h: &mut H, size: (f32, f32), dark: bool, name: &str) -> Result<()> {
    h.run_steps(6);
    let image = h.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/polish");
    std::fs::create_dir_all(dir)?;
    let theme = if dark { "dark" } else { "light" };
    let path = dir.join(format!("{}x{}-{theme}-{name}.png", size.0, size.1));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn ctrl(h: &mut H, key: egui::Key) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, key);
    h.run_steps(4);
}

/// Wave 28 at 1440x900, dark and light: the launch screen with no context open (the sidebar's
/// "No cluster open" card, PR 56 review), Pods with the window pill (Linux and Windows), the
/// switcher the sidebar's card opens, Settings with the sidebar kept (PR 56 review), and Pods with
/// macOS's frame (the system draws its buttons, so their strip at the top of the sidebar is empty
/// in these files). Files are `target/polish/1440x900-<theme>-w28-<state>.png`.
fn wave28() -> Result<()> {
    use kubecortex_app::shell::window_frame::{Platform, publish_platform};
    let size = SIZES[0];
    for dark in [true, false] {
        let mut h = harness(size, dark);
        publish_platform(&h.ctx, Platform::Linux);
        wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
        save(&mut h, size, dark, "w28-no-context")?;
        h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
        wait_for(&mut h, "the namespaces answer", |h| {
            has(h, "Live, watching")
        })?;
        if let Some(entry) = h.get_all_by_label("Pods").next() {
            entry.click();
        }
        h.run_steps(8);
        std::thread::sleep(Duration::from_millis(300));
        save(&mut h, size, dark, "w28-pods")?;
        h.key_press(egui::Key::C);
        h.run_steps(4);
        save(&mut h, size, dark, "w28-switcher")?;
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        publish_platform(&h.ctx, Platform::MacOs);
        save(&mut h, size, dark, "w28-macos-pods")?;
        // Last: Esc does not close Settings, so it is drawn after the Pods states.
        publish_platform(&h.ctx, Platform::Linux);
        ctrl(&mut h, egui::Key::Comma);
        save(&mut h, size, dark, "w28-settings")?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let filter = std::env::args().nth(1).unwrap_or_default();
    if filter.is_empty() || filter.starts_with("w28") {
        wave28()?;
    }
    for size in SIZES {
        for dark in [true, false] {
            let mut h = harness(size, dark);
            wait_for(&mut h, "the context list", |h| has(h, "Pick a context"))?;
            save(&mut h, size, dark, "home")?;
            // The second demo context is staging-eu, which the mock opens too.
            h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
            wait_for(&mut h, "the namespaces answer", |h| {
                has(h, "Live, watching")
            })?;
            for (_, items) in NAV_GROUPS {
                for item in *items {
                    let title = item.title();
                    if !slug(title).contains(&filter) {
                        continue;
                    }
                    if let Some(entry) = h.get_all_by_label(title).next() {
                        entry.click();
                    }
                    h.run_steps(8);
                    std::thread::sleep(Duration::from_millis(300));
                    h.run_steps(4);
                    save(&mut h, size, dark, &slug(title))?;
                }
            }
            for (name, key) in [
                ("settings", egui::Key::Comma),
                ("assistant", egui::Key::I),
                ("palette", egui::Key::K),
                ("dock", egui::Key::J),
            ] {
                if !name.contains(&filter) {
                    continue;
                }
                ctrl(&mut h, key);
                save(&mut h, size, dark, name)?;
                h.key_press(egui::Key::Escape);
                if name == "assistant" || name == "dock" {
                    ctrl(&mut h, key);
                }
                h.run_steps(4);
            }
        }
    }
    Ok(())
}
