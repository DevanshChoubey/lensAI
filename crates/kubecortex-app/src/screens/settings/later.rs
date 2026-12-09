//! The panes that are not built yet (the mock's Workspaces, Collections, Audit and Backup).
//! They say so in the mock's own words and draw no control (rule F7: a control the app cannot
//! perform is not shown, greyed or not) and none of the mock's fictional rows (workspaces, audit
//! entries) as if they were the user's data.

use super::Pane;
use super::widgets::muted;
use crate::screens::notice::{NoticeTone, notice};
use crate::theme::Theme;
use egui::Ui;

/// What the notice says under "Not built yet".
const BUILT_LATER: &str = "It is built in a later wave.";

pub(super) fn show(pane: Pane, ui: &mut Ui, theme: &Theme) {
    ui.add_space(8.0);
    notice(
        ui,
        theme,
        NoticeTone::Info,
        "Not built yet",
        BUILT_LATER,
        |_| {},
    );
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
        Pane::Backup => muted(
            ui,
            theme,
            "Back up settings: contexts' names and colours, workspaces, collections and preferences. Never kubeconfig credentials.",
        ),
        Pane::Appearance
        | Pane::Clusters
        | Pane::Context
        | Pane::SreAgent
        | Pane::Mcp
        | Pane::Cli
        | Pane::Agent
        | Pane::Security
        | Pane::Updates
        | Pane::GitHosts => {}
    }
}
