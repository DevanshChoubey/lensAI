//! Closing terminal tabs (UXR-K1): the cross, middle click, the tab menu and `Ctrl+Shift+W` all
//! come here. A live pod shell or a node shell asks first, in the mock's words
//! (`openDockClose`); the rest close at once.

use super::{Dock, Tab, TabId};
use crate::theme::{self, Theme};
use egui::{Context, Frame, Id, Margin, Modal, RichText};
use kubecortex_core::TerminalKind;

impl Dock {
    /// Asks to close `ids`: closes them now, or opens the confirmation when one of them asks.
    pub(crate) fn ask_close(&mut self, ids: &[TabId]) {
        let ids: Vec<TabId> = ids
            .iter()
            .copied()
            .filter(|id| self.tabs.iter().any(|t| t.id == *id))
            .collect();
        let asks = self
            .tabs
            .iter()
            .any(|t| ids.contains(&t.id) && t.asks_before_closing());
        if asks {
            self.asking = Some(ids);
        } else {
            for id in ids {
                self.close(id);
            }
        }
    }

    /// `Ctrl+Shift+W`: asks to close the selected tab.
    pub(crate) fn ask_close_selected(&mut self) {
        if let Some(id) = self.selected {
            self.ask_close(&[id]);
        }
    }

    /// Whether the close confirmation is open (a modal: the keys behind it wait).
    pub(crate) fn confirm_open(&self) -> bool {
        self.asking.is_some()
    }

    /// The ids of every tab but `id`.
    pub(super) fn others(&self, id: TabId) -> Vec<TabId> {
        self.tabs
            .iter()
            .map(|t| t.id)
            .filter(|t| *t != id)
            .collect()
    }

    /// The ids of every tab.
    pub(super) fn all_ids(&self) -> Vec<TabId> {
        self.tabs.iter().map(|t| t.id).collect()
    }
}

/// What the dialog says and does for the tabs being closed.
struct Words {
    title: String,
    rows: Vec<String>,
    go: &'static str,
    danger: bool,
}

/// One row of the dialog for `tab`.
fn row(tab: &Tab) -> String {
    if let Some(row) = super::ai::close_row(tab) {
        return row;
    }
    let title = tab.kind().title();
    let context = &tab.kind().context().0;
    match tab.kind() {
        TerminalKind::NodeShell { .. } => format!(
            "{title} ({context}): its privileged debug pod is deleted. This is a change to the cluster."
        ),
        TerminalKind::PodExec { .. } if tab.state().is_live() => format!(
            "{title} ({context}): the shell ends and commands still running in it stop. The pod is not changed."
        ),
        TerminalKind::PodExec { .. } => format!("{title}: already ended; its text is discarded."),
        TerminalKind::Local { .. } => format!("{title}: the local shell ends."),
        TerminalKind::AiCli { .. } => format!("{title}: the tool ends."),
    }
}

fn words(tabs: &[&Tab]) -> Words {
    let node = tabs.iter().find_map(|t| match t.kind() {
        TerminalKind::NodeShell { node } => Some(node.name.clone()),
        TerminalKind::Local { .. } | TerminalKind::PodExec { .. } | TerminalKind::AiCli { .. } => {
            None
        }
    });
    let live_exec = tabs.iter().find_map(|t| match t.kind() {
        TerminalKind::PodExec { target, .. } if t.state().is_live() => Some(target.name.clone()),
        TerminalKind::PodExec { .. }
        | TerminalKind::Local { .. }
        | TerminalKind::NodeShell { .. }
        | TerminalKind::AiCli { .. } => None,
    });
    // An AI CLI tab, alone: the mock's `End my-ai-cli and close?` while it runs, else
    // `Close AI: my-ai-cli (staging-eu)?`.
    let ai = tabs.iter().find_map(|t| {
        t.ai()
            .map(|a| (a.tool.clone(), t.kind().title(), t.state().is_live()))
    });
    let ai_live = one_ai_live(tabs, ai.as_ref());
    let one = tabs.len() == 1;
    let title = match (one, &node, &live_exec, &ai) {
        (true, Some(name), _, _) => format!("Close the node shell on {name}?"),
        (true, None, Some(pod), _) => format!("End the shell in {pod}?"),
        (true, None, None, Some((tool, _, true))) => format!("End {tool} and close?"),
        (true, None, None, Some((_, label, false))) => format!("Close {label}?"),
        (true, None, None, None) => "Close the terminal?".to_owned(),
        (false, _, _, _) => format!("Close {} terminal sessions?", tabs.len()),
    };
    let go = match (&node, one && (live_exec.is_some() || ai_live)) {
        (Some(_), _) => "Delete the pod and close",
        (None, true) => "End and close",
        (None, false) => "Close",
    };
    Words {
        title,
        rows: tabs.iter().map(|t| row(t)).collect(),
        go,
        danger: node.is_some(),
    }
}

/// Whether the one tab being closed is an AI tab whose tool still runs.
fn one_ai_live(tabs: &[&Tab], ai: Option<&(String, String, bool)>) -> bool {
    tabs.len() == 1 && ai.is_some_and(|(_, _, live)| *live)
}

/// Draws the confirmation while one is asked for, and closes the tabs when it is accepted.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn dialog(ctx: &Context, dock: &mut Dock, theme: &Theme) {
    let Some(ids) = dock.asking.clone() else {
        return;
    };
    let tabs: Vec<&Tab> = dock.tabs.iter().filter(|t| ids.contains(&t.id)).collect();
    if tabs.is_empty() {
        dock.asking = None;
        return;
    }
    let w = words(&tabs);
    let p = theme.palette;
    let mut answer = None;
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(egui::Stroke::new(1.0, p.line))
        .corner_radius(egui::CornerRadius::same(theme.radii.xl))
        .inner_margin(Margin::same(18))
        .shadow(theme.shadows.modal);
    let id = Id::new("terminal-close-confirm");
    // Near the top, as the mock's dialogs sit (`padding-top:12vh`).
    let top = ctx.content_rect().height() * 0.12;
    let area = Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, top));
    let modal = Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(crate::keymap::view::SCRIM)
        .show(ctx, |ui| {
            ui.set_width(520.0);
            let mut heading = RichText::new(&w.title)
                .font(theme::semibold_font(15.0))
                .color(p.ink);
            if w.danger {
                heading =
                    RichText::new(format!("{}  {}", egui_phosphor::regular::WARNING, w.title))
                        .font(theme::semibold_font(15.0))
                        .color(p.ink);
            }
            ui.label(heading);
            let one = tabs.len() == 1;
            let sub = if one { "the tab is" } else { "these tabs is" };
            ui.label(
                RichText::new(format!(
                    "The text in {sub} discarded. Ended sessions close without asking."
                ))
                .size(12.0)
                .color(p.ink_3),
            );
            ui.add_space(10.0);
            for line in &w.rows {
                ui.label(
                    RichText::new(format!("•  {line}"))
                        .size(13.0)
                        .color(p.ink_2),
                );
            }
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let fill = if w.danger { p.bad } else { p.accent };
                let go =
                    egui::Button::new(RichText::new(w.go).color(egui::Color32::WHITE)).fill(fill);
                if ui.add(go).clicked() {
                    answer = Some(true);
                }
                if ui.button("Keep open").clicked() {
                    answer = Some(false);
                }
            });
        });
    if modal.should_close() && answer.is_none() {
        answer = Some(false);
    }
    match answer {
        Some(true) => {
            dock.asking = None;
            for id in ids {
                dock.close(id);
            }
        }
        Some(false) => dock.asking = None,
        None => {}
    }
}
