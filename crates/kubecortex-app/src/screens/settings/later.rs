//! The panes that are not built yet (the mock's Workspaces, Collections, Audit and Backup).
//! They say so, show the mock's own words and controls disabled with the reason, and draw none
//! of the mock's fictional rows (workspaces, audit entries) as if they were the user's data.

use super::Pane;
use super::widgets::{self, LATER, Tone, muted, row};
use crate::screens::assistant::{NoticeTone, notice};
use crate::theme::Theme;
use egui::Ui;

pub(super) fn show(pane: Pane, ui: &mut Ui, theme: &Theme) {
    ui.add_space(8.0);
    notice(ui, theme, NoticeTone::Info, "Not built yet", LATER, |_| {});
    match pane {
        Pane::Workspaces => muted(
            ui,
            theme,
            "A workspace remembers open tabs, namespace scope and terminals for a set of contexts.",
        ),
        Pane::Collections => muted(
            ui,
            theme,
            "Saved lists of objects across clusters, such as everything one team owns.",
        ),
        Pane::Audit => muted(
            ui,
            theme,
            "Every cluster-changing action, by you or an agent, with what was confirmed. Kept on this machine.",
        ),
        Pane::Backup => backup(ui, theme),
        Pane::Appearance
        | Pane::Clusters
        | Pane::Context
        | Pane::Assistant
        | Pane::Mcp
        | Pane::Cli
        | Pane::Agent
        | Pane::Security
        | Pane::Updates => {}
    }
}

fn off_button(ui: &mut Ui, theme: &Theme, label: &str, tone: Tone) {
    widgets::button(ui, theme, label, None, tone, Some(LATER));
}

fn backup(ui: &mut Ui, theme: &Theme) {
    row(
        ui,
        theme,
        "Back up settings",
        "Contexts' names and colours, workspaces, collections and preferences. Never kubeconfig credentials.",
        |ui| {
            ui.horizontal(|ui| {
                off_button(ui, theme, "Export to file", Tone::Plain);
                off_button(ui, theme, "Import from file", Tone::Plain);
            });
        },
    );
}
