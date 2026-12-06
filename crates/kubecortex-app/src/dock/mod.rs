//! The terminal dock (`.dock` in `design/mock/index.html`), toggled with `Ctrl+J`.
//!
//! - A strip of tabs is always on show, 34 points high; open, the dock is 230 points with the
//!   terminal under the strip, and its top edge drags it taller or shorter (UXR-K2). Each tab is bound to the context it was opened in and carries that
//!   context's colour. Tabs stay open while the user moves between screens and contexts.
//! - Every tab is pumped every frame, shown or not: bytes are read from the session's ring and
//!   folded into its grid, and the grid's answers are written back ([`Tab::pump`]).
//! - Output is cells, never markup (rule D5). Keyboard input is encoded to bytes in [`keys`].
//! - The words of a session's state, and of an ended session's reason, are the engine's (rule C5).

mod ai;
mod body;
mod close;
mod context;
mod keys;
mod menu;
mod no_shell;
mod paint;
mod palette;
mod picker;
mod size;
mod strip;
mod tab;

#[cfg(test)]
mod tests;

pub(crate) use ai::AiTab;
pub(crate) use picker::{Picked, Picker};
pub(crate) use tab::{Tab, TabId};

use crate::shell::{ContentCtx, SHEET_BOTTOM, SHEET_RIGHT, round_corners};
use egui::{Context, Frame, Id, Margin, Ui};
use kubecortex_api::{NodeShellCleanup, TerminalSession};
use kubecortex_core::{ContextId, TermSize, TerminalKind};
use std::time::SystemTime;

/// The dock's height open, in points (`.dock{height:230px}`).
const OPEN_HEIGHT: f32 = 230.0;
/// The dock's height with only the strip (`.dock.closed{height:34px}`).
const STRIP_HEIGHT: f32 = 34.0;
/// The size a tab has before the pane has been measured.
const FIRST_SIZE: TermSize = TermSize {
    cols: 100,
    rows: 10,
};

/// What the dock asks the app to do: it has no engine handle, no context and no confirmation
/// of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DockEvent {
    /// "New terminal", local: a terminal in the open context.
    NewLocal,
    /// "New terminal", node shell on the named node of the open context.
    NewNodeShell(String),
    /// "Open logs" on a pod whose container has no shell.
    OpenLogs {
        /// The pod's namespace.
        namespace: Option<String>,
        /// The pod.
        name: String,
    },
    /// Reconnect on an ended session (UXR-K4): open the same session again. The ended tab is
    /// already closed.
    Reconnect(TerminalKind),
    /// Run again on an AI CLI tab whose tool ended: the same tool, with the same files, in the
    /// same tab (state cli-20).
    RunAgain(TabId),
    /// "Edit CLI tools" on the card of a tool that was not found: Settings > CLI tools.
    EditCliTools,
}

/// A node shell's closed tab, kept until its debug pod's deletion has an answer.
struct Closing {
    context: ContextId,
    node: String,
    session: TerminalSession,
}

/// What became of a closed node shell's pod, in words (the engine's cleanup state, rule C5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CleanupNote {
    /// The context the shell was opened in.
    pub(crate) context: ContextId,
    /// The node.
    pub(crate) node: String,
    /// What happened, as a sentence.
    pub(crate) text: String,
    /// Whether the pod is still on the cluster.
    pub(crate) failed: bool,
}

/// One open session, for the Terminals screen: the engine's words, copied.
#[derive(Debug, Clone)]
pub(crate) struct SessionRow {
    /// Which tab.
    pub(crate) id: TabId,
    /// `kind.title()`.
    pub(crate) title: String,
    /// `kind.description()`.
    pub(crate) description: String,
    /// The context it is bound to.
    pub(crate) context: ContextId,
    /// The state, as the engine words it.
    pub(crate) state: &'static str,
    /// The tone of that state.
    pub(crate) tone: kubecortex_core::Tone,
    /// When the tab was opened, by the app's clock.
    pub(crate) opened: SystemTime,
    /// Whether closing it deletes a privileged pod.
    pub(crate) node_shell: bool,
}

/// The dock's state.
pub(crate) struct Dock {
    open: bool,
    tabs: Vec<Tab>,
    next: u64,
    selected: Option<TabId>,
    size: TermSize,
    focus_wanted: bool,
    events: Vec<DockEvent>,
    closing: Vec<Closing>,
    notes: Vec<CleanupNote>,
    node: Option<String>,
    /// The open height the user dragged to (UXR-K2).
    height: f32,
    /// Whether the dock fills the window but for the bars above.
    maximised: bool,
    /// The tabs a close is waiting to be confirmed for (UXR-K1).
    asking: Option<Vec<TabId>>,
    /// The context the screen showed in the last frame, for `Ctrl+J` and the mismatch notice.
    screen: Option<ContextId>,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            open: false,
            tabs: Vec::new(),
            next: 0,
            selected: None,
            size: FIRST_SIZE,
            focus_wanted: false,
            events: Vec::new(),
            closing: Vec::new(),
            notes: Vec::new(),
            node: None,
            height: OPEN_HEIGHT,
            maximised: false,
            asking: None,
            screen: None,
        }
    }
}

/// Where the terminal's egui focus lives.
fn grid_id() -> Id {
    Id::new("terminal-grid")
}

impl Dock {
    /// Whether the dock is shown.
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// `Ctrl+J`.
    pub(crate) fn toggle(&mut self) {
        self.open = !self.open;
        if self.open
            && let Some(id) = self.latest_on_screen()
        {
            self.selected = Some(id);
        }
        self.focus_wanted = self.open;
    }

    /// The size a new session is opened with: the pane's, as last measured.
    pub(crate) fn size(&self) -> TermSize {
        self.size
    }

    /// Whether the terminal has the keyboard: the keymap then leaves every key but `Ctrl+J` to
    /// it.
    pub(crate) fn has_keyboard(ctx: &Context) -> bool {
        ctx.memory(|memory| memory.has_focus(grid_id()))
    }

    /// Tells the dock which node, if any, a "New terminal > Node shell" would open on.
    pub(crate) fn set_node(&mut self, node: Option<String>) {
        self.node = node;
    }

    /// Keeps `session` as a new tab, selects it, shows the dock and gives it the keyboard.
    pub(crate) fn add(&mut self, session: TerminalSession, now: SystemTime) -> TabId {
        let id = TabId(self.next);
        self.next += 1;
        self.tabs.push(Tab::new(id, session, self.size, now));
        self.selected = Some(id);
        self.open = true;
        self.focus_wanted = true;
        id
    }

    /// Takes what the dock asked for this frame.
    pub(crate) fn take_events(&mut self) -> Vec<DockEvent> {
        std::mem::take(&mut self.events)
    }

    /// Reads every tab, and follows the pods of node shells being closed. Call once a frame.
    pub(crate) fn pump(&mut self) {
        for tab in &mut self.tabs {
            tab.pump();
        }
        self.settle_closing();
    }

    /// Every open session, in tab order.
    pub(crate) fn rows(&self) -> Vec<SessionRow> {
        self.tabs
            .iter()
            .map(|tab| {
                let state = tab.state();
                SessionRow {
                    id: tab.id,
                    title: tab.kind().title(),
                    description: tab.kind().description(),
                    context: tab.kind().context().clone(),
                    state: state.label(),
                    tone: state.tone(),
                    opened: tab.opened(),
                    node_shell: matches!(tab.kind(), TerminalKind::NodeShell { .. }),
                }
            })
            .collect()
    }

    /// What became of the debug pods of closed node shells.
    pub(crate) fn notes(&self) -> &[CleanupNote] {
        &self.notes
    }

    /// Hides a note the user has read.
    pub(crate) fn dismiss_note(&mut self, index: usize) {
        if index < self.notes.len() {
            self.notes.remove(index);
        }
    }

    /// Whether a closed node shell's pod is still being deleted.
    pub(crate) fn is_closing(&self) -> bool {
        !self.closing.is_empty()
    }

    /// Closes a tab. A node shell's tab is closed, then its pod deleted; the answer arrives as a
    /// [`CleanupNote`].
    pub(crate) fn close(&mut self, id: TabId) {
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let mut tab = self.tabs.remove(index);
        tab.close();
        if let TerminalKind::NodeShell { node } = tab.kind().clone() {
            let context = tab.kind().context().clone();
            self.closing.push(Closing {
                context,
                node: node.name,
                session: tab.into_session(),
            });
        }
        if self.selected == Some(id) {
            let next = index.min(self.tabs.len().saturating_sub(1));
            self.selected = self.tabs.get(next).map(|tab| tab.id);
        }
    }

    /// Moves closed node shells whose pod has an answer into the notes.
    fn settle_closing(&mut self) {
        let mut index = 0;
        while let Some(closing) = self.closing.get(index) {
            let note = match closing.session.cleanup() {
                NodeShellCleanup::Pending | NodeShellCleanup::OnClose => None,
                NodeShellCleanup::NotNeeded => {
                    Some((format!("The shell on {} closed.", closing.node), false))
                }
                NodeShellCleanup::Deleted => Some((
                    format!("The privileged debug pod on {} was deleted.", closing.node),
                    false,
                )),
                NodeShellCleanup::Failed(error) => Some((
                    format!(
                        "The privileged debug pod on {} could not be deleted: {error}. It may still be running; Terminals lists it.",
                        closing.node
                    ),
                    true,
                )),
            };
            match note {
                None => index += 1,
                Some((text, failed)) => {
                    let done = self.closing.remove(index);
                    self.notes.push(CleanupNote {
                        context: done.context,
                        node: done.node,
                        text,
                        failed,
                    });
                }
            }
        }
    }

    /// Draws the dock as a rounded sheet under the content, and the close confirmation over it.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(crate) fn show(&mut self, ui: &mut Ui, ctx: &ContentCtx<'_>) {
        self.note_screen(ctx.context().map(|c| c.id.clone()));
        let window = ui.ctx().content_rect().height();
        let height = if self.open {
            self.open_height(window)
        } else {
            STRIP_HEIGHT
        };
        let panel = egui::Panel::bottom("terminal-dock")
            .exact_size(height + f32::from(SHEET_BOTTOM))
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(ctx.theme.palette.chrome)
                    .inner_margin(Margin {
                        right: SHEET_RIGHT,
                        bottom: SHEET_BOTTOM,
                        ..Margin::ZERO
                    }),
            )
            .show(ui, |ui| {
                let sheet = ui.max_rect();
                let fill = if self.open {
                    palette::TermPalette::new().bg
                } else {
                    ctx.theme.palette.sheet
                };
                ui.painter().rect_filled(sheet, ctx.theme.radii.l, fill);
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                strip::show(ui, self, ctx);
                if self.open {
                    context::body_notice_if_any(ui, self, ctx);
                    body::show(ui, self, ctx);
                }
                round_corners(ui, &ctx.theme.palette, sheet, 14);
            });
        if self.open {
            size::grip(ui, self, panel.response.rect, window);
        }
        close::dialog(ui.ctx(), self, &ctx.theme);
    }
}
