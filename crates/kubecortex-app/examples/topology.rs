//! Renders the Topology screen's states to PNG files for comparing with the mock's
//! `Topology: ...` states in `design/mock/index.html`:
//! `cargo run -p kubecortex-app --example topology`. Files go to `target/screens/`.
//!
//! The graph comes from `kubecortex_api::topology_fixtures`, the views written by hand from the mock's
//! node lists (the engine is a later task), drawn by the screen's own painter. The PNGs hold the
//! screen body only, at the width of the mock's content area at 1440 px (no sidebar).
//! Renders with `egui_kittest`'s wgpu renderer, so it needs a wgpu adapter (a GPU or a software
//! one such as lavapipe); no test and no gate uses it. It never sends input to a real window.

#![expect(
    clippy::print_stdout,
    reason = "a command-line tool that reports the files it wrote"
)]

use anyhow::{Context as _, Result};
use egui::{Margin, RichText};
use egui_kittest::Harness;
use kubecortex_api::topology_fixtures as fixtures;
use kubecortex_app::screens::{TopologyState, preview_topology};
use kubecortex_app::theme::{self, Theme};
use kubecortex_core::{NamespaceScope, NodeId, TopologyOutcome, TopologyView};

/// The mock's content area at 1440 px: 1440 minus the sidebar (233 px; Wave 28 removed the 72 px
/// rail, which made it 305).
const WIDTH: f32 = 1207.0;
/// Tall enough for the mock's body at 900 px.
const HEIGHT: f32 = 760.0;

struct Shot {
    outcome: TopologyOutcome,
    state: TopologyState,
    dark: bool,
}

fn view(view: TopologyView) -> TopologyOutcome {
    TopologyOutcome::View(view)
}

fn paint(ui: &mut egui::Ui, shot: &mut Shot) {
    let id = egui::Id::new("topology-example-installed");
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
    let p = theme.palette;
    ui.painter().rect_filled(ui.max_rect(), 0.0, p.sheet_2);
    egui::Frame::new()
        .inner_margin(Margin::symmetric(24, 18))
        .show(ui, |ui| {
            ui.label(RichText::new("Tools").size(12.0).color(p.ink_3));
            ui.add_space(4.0);
            ui.label(
                RichText::new("Topology")
                    .font(theme::semibold_font(20.0))
                    .color(p.ink),
            );
            ui.add_space(14.0);
            preview_topology(
                ui,
                &theme,
                "staging-eu",
                &NamespaceScope::All,
                &mut shot.state,
                &shot.outcome,
            );
        });
}

fn render(name: &str, outcome: TopologyOutcome, dark: bool) -> Result<()> {
    let mut state = TopologyState::default();
    state.select(NodeId("svc-pg".to_owned()));
    let mut harness = Harness::builder()
        .with_size(egui::vec2(WIDTH, HEIGHT))
        .wgpu()
        .build_ui_state(
            paint,
            Shot {
                outcome,
                state,
                dark,
            },
        );
    harness.ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    harness.run_steps(6);
    let image = harness.render().map_err(anyhow::Error::msg)?;
    let dir = std::path::Path::new("target/screens");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| path.display().to_string())?;
    println!("{}", path.display());
    Ok(())
}

fn main() -> Result<()> {
    render("topology-ok", view(fixtures::view_ok()), false)?;
    render("topology-ok-dark", view(fixtures::view_ok()), true)?;
    render("topology-empty", TopologyOutcome::NoWorkloads, false)?;
    render(
        "topology-noaccess",
        TopologyOutcome::NoAccess {
            kinds: fixtures::inputs_workloads_forbidden().missing,
        },
        false,
    )?;
    render("topology-partial", view(fixtures::view_partial()), false)?;
    render("topology-capped", view(fixtures::view_capped()), false)?;
    render(
        "topology-capped-many-failing",
        view(fixtures::view_capped_many_failing()),
        false,
    )?;
    render("topology-cycle", view(fixtures::view_cycle()), false)?;
    // The capped state as the engine makes it from 412 objects (not the hand-built view above).
    render(
        "topology-capped-engine",
        kubecortex_api::topology_view(&fixtures::inputs_capped(), &NamespaceScope::All),
        false,
    )?;
    render(
        "topology-resource",
        view(fixtures::view_resource_backends()),
        false,
    )?;
    render(
        "topology-connecting",
        TopologyOutcome::Connecting {
            waiting: vec!["Ingress".to_owned(), "EndpointSlice".to_owned()],
        },
        false,
    )?;
    Ok(())
}
