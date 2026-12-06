//! Renders the assistant panel in every state of the mock's Assistant selector to PNG files:
//! `cargo run -p kubecortex-app --all-features --offline --example assistant`. Files go to
//! `target/screens/assistant-<state>.png`, each the panel alone at the mock's drawer width (390 px,
//! as `.drawer`), to set beside the mock (`S.asst = "<state>"`).
//!
//! The states are hand-built in `screens::preview_assistant` with the mock's own data; nothing is
//! sent anywhere. It needs a wgpu adapter; no test and no gate uses it.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result};
use egui_kittest::Harness;
use kubecortex_app::screens::{AssistantPreviewState as State, preview_assistant};
use kubecortex_app::theme::{self, Theme};

const STATES: [(&str, State); 17] = [
    ("empty", State::Empty),
    ("setup", State::Setup),
    ("answer", State::Answer),
    ("dismissed", State::Dismissed),
    ("moved", State::Moved),
    ("other-context", State::OtherContext),
    ("node", State::Node),
    ("stopped", State::Stopped),
    ("cutoff", State::CutOff),
    ("stale", State::Stale),
    ("secret", State::Secret),
    ("unsourced", State::Unsourced),
    ("keybad", State::KeyRejected),
    ("unreachable", State::Unreachable),
    ("ratelimit", State::RateLimited),
    ("failed", State::Failed),
    ("rounds", State::Rounds),
];

struct Shot {
    state: State,
    dark: bool,
}

fn paint(ui: &mut egui::Ui, shot: &mut Shot) {
    let id = egui::Id::new("assistant-example-installed");
    if !ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        theme::install(ui.ctx());
        ui.ctx().data_mut(|d| d.insert_temp(id, true));
        return;
    }
    let theme = if shot.dark {
        Theme::dark()
    } else {
        Theme::light()
    };
    ui.painter()
        .rect_filled(ui.max_rect(), 0.0, theme.palette.sheet_2);
    preview_assistant(ui, &theme, shot.state);
}

fn render(name: &str, state: State, dark: bool) -> Result<()> {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(390.0, 1288.0))
        .wgpu()
        .build_ui_state(paint, Shot { state, dark });
    harness.ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    harness.run_steps(6);
    let image = harness.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("assistant-{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn main() -> Result<()> {
    for (name, state) in STATES {
        render(name, state, false)?;
    }
    render("answer-dark", State::Answer, true)?;
    render("wrongctx", State::WrongContext, false)?;
    Ok(())
}
