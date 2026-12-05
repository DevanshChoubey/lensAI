//! An AI CLI tab ("Ask in your AI CLI", decision P7; mock states cli-18 to cli-21): the user's own
//! tool in a terminal tab, with KubeCortex AI's lines above it, the not-found card, Run again after it
//! exits, and the close words.
//!
//! The tab holds the engine's [`AiCliFiles`]: the scoped kubeconfig (and the tab's MCP config and
//! token) stay while the tab is open and are deleted when it closes, by dropping them.

use super::palette::TermPalette;
use super::{Dock, Tab, TabId};
use crate::shell::{ClockZone, format_hms};
use crate::theme::Palette;
use egui::{Button, Rect, RichText, Ui, UiBuilder};
use kubecortex_api::{AiCliFiles, TerminalSession};
use kubecortex_core::{TermCell, TermColor, TermState};
use std::time::SystemTime;

/// The yellow and muted colours of KubeCortex AI's own lines (`.term .y`, `.term .muted`).
const YELLOW: TermColor = TermColor::Indexed(3);
const MUTED: TermColor = TermColor::Indexed(8);

/// What an AI CLI tab adds to a terminal tab.
pub(crate) struct AiTab {
    /// The tool's name.
    pub(crate) tool: String,
    /// The command line as it ran, placeholders filled (the `$ ...` line).
    pub(crate) command: String,
    /// When it was started (again).
    pub(crate) started: SystemTime,
    /// The kubeconfig and the tab's MCP token: deleted when the tab closes. `None` when nothing
    /// was started.
    pub(crate) files: Option<AiCliFiles>,
    /// The program that was not found, and how many directories `PATH` named.
    pub(crate) missing: Option<(String, usize)>,
}

impl Dock {
    /// Keeps an AI CLI session as a new tab, selected and shown.
    pub(crate) fn add_ai(&mut self, session: TerminalSession, ai: AiTab, now: SystemTime) -> TabId {
        let id = TabId(self.next);
        self.next += 1;
        self.tabs
            .push(Tab::new(id, session, self.size, now).with_ai(ai));
        self.selected = Some(id);
        self.open = true;
        self.focus_wanted = true;
        id
    }

    /// Runs the tool of AI tab `id` again with its files: `run` asks the engine for the new
    /// session. Returns whether it ran.
    pub(crate) fn rerun_ai(
        &mut self,
        id: TabId,
        now: SystemTime,
        run: impl FnOnce(&AiCliFiles) -> Option<TerminalSession>,
    ) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        let Some(session) = tab.ai().and_then(|ai| ai.files.as_ref()).and_then(run) else {
            return false;
        };
        tab.restart(session);
        if let Some(ai) = tab.ai_mut() {
            ai.started = now;
        }
        self.selected = Some(id);
        self.focus_wanted = true;
        true
    }

    /// The AI tabs, for tests: each tab's id, title and kubeconfig file (`None` when nothing was
    /// started).
    #[cfg(all(test, unix))]
    pub(crate) fn ai_tabs(&self) -> Vec<(TabId, String, Option<std::path::PathBuf>)> {
        self.tabs
            .iter()
            .filter_map(|t| {
                let ai = t.ai()?;
                let kube = ai.files.as_ref().map(|f| f.kubeconfig().to_path_buf());
                Some((t.id, t.kind().title(), kube))
            })
            .collect()
    }
}

fn cells(text: &str, color: TermColor, cols: u16) -> Vec<Vec<TermCell>> {
    super::body::banner(text, color, cols)
}

/// KubeCortex AI's lines above the tool's output (the mock's `aiTermBody` head): who started what with
/// whose rights, the kubeconfig, the MCP token when given, and the command line.
pub(super) fn head(tab: &Tab, zone: ClockZone, cols: u16) -> Vec<Vec<TermCell>> {
    let Some(ai) = tab.ai() else {
        return Vec::new();
    };
    let Some(files) = &ai.files else {
        return Vec::new();
    };
    let context = files.context();
    let mut lines = cells(
        &format!(
            "KubeCortex AI: started {} at {} with your own rights on {context}. KubeCortex AI does not check what it does.",
            ai.tool,
            format_hms(ai.started, zone)
        ),
        YELLOW,
        cols,
    );
    lines.extend(cells(
        &format!(
            "KUBECONFIG={} (mode 0600, context {context} only, deleted when this tab closes)",
            files.kubeconfig().display()
        ),
        MUTED,
        cols,
    ));
    if files.mcp_connected() {
        lines.extend(cells(
            "MCP: connected to the KubeCortex AI MCP server with a token for this tab; proposals come back to KubeCortex AI for confirmation",
            MUTED,
            cols,
        ));
    }
    lines.extend(cells(&format!("$ {}", ai.command), MUTED, cols));
    lines
}

/// The words under an AI tool that ended: its end, and that the kubeconfig stays for Run again.
pub(super) fn ended_words(tab: &Tab, zone: ClockZone) -> Option<String> {
    let ai = tab.ai()?;
    match tab.state() {
        TermState::Ended { at, reason } => Some(format!(
            "{} ended at {}: {reason}. The scoped kubeconfig stays until you close this tab, so Run again uses the same one.",
            ai.tool,
            format_hms(at, zone)
        )),
        TermState::Failed(error) => Some(format!("{} could not start: {}", ai.tool, error.message)),
        TermState::Connecting | TermState::Open | TermState::NoShell(_) => None,
    }
}

/// What the not-found card asked for.
pub(super) enum MissingPick {
    /// "Edit CLI tools": Settings > CLI tools.
    EditTools,
    /// "Close tab".
    Close(TabId),
}

/// The card of a tool that was not found (`.noshell`, state cli-19): nothing was started and
/// nothing written.
pub(super) fn missing_card(
    ui: &mut Ui,
    area: Rect,
    tab: &Tab,
    pal: &TermPalette,
) -> Option<MissingPick> {
    let ai = tab.ai()?;
    let (program, searched) = ai.missing.as_ref()?;
    let theme = Palette::dark();
    let mut event = None;
    let id = tab.id;
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
        ui.set_max_width(area.width().min(620.0));
        ui.label(
            RichText::new(format!("{} was not found", ai.tool))
                .strong()
                .size(14.0)
                .color(theme.warn),
        );
        let place = match searched {
            0 => "as an executable file".to_owned(),
            1 => "in the 1 directory on PATH".to_owned(),
            n => format!("in the {n} directories on PATH"),
        };
        ui.label(
            RichText::new(format!(
                "KubeCortex AI looked for {program} {place} and did not find it. Nothing was started and no kubeconfig was written. KubeCortex AI does not download or install tools."
            ))
            .color(pal.fg),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add(Button::new("Edit CLI tools")).clicked() {
                event = Some(MissingPick::EditTools);
            }
            if ui.add(Button::new("Close tab")).clicked() {
                event = Some(MissingPick::Close(id));
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "PATH comes from the environment KubeCortex AI was started with. A tool added to PATH only in a shell profile may be missing from it.",
            )
            .size(12.0)
            .color(pal.dim(pal.fg)),
        );
    });
    event
}

/// The close dialog's row for an AI tab (the mock's `aiCloseRow`).
pub(super) fn close_row(tab: &Tab) -> Option<String> {
    let ai = tab.ai()?;
    let title = tab.kind().title();
    let Some(files) = &ai.files else {
        return Some(format!(
            "{title}: nothing was started and no kubeconfig was written."
        ));
    };
    let stop = if tab.state().is_live() {
        format!("{} is stopped. ", ai.tool)
    } else {
        String::new()
    };
    let token = if files.mcp_connected() {
        " and the tab's MCP token is revoked"
    } else {
        ""
    };
    Some(format!(
        "{title}: {stop}The scoped kubeconfig {} is deleted{token}. Changes the tool already made stay.",
        files.kubeconfig().display()
    ))
}
