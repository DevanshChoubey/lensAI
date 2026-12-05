//! A terminal tab's right-click menu (UXR-K1, the mock's `dockmenu`) and the actions under an
//! ended session (UXR-K4): Close, Close others, Close all, Reconnect, Copy all text.

use super::{Dock, DockEvent, Tab, TabId};
use egui::{Button, Ui, Vec2};
use egui_phosphor::regular::{ARROW_CLOCKWISE, COPY, STACK, X, X_SQUARE};
use kubecortex_core::TermState;

/// What a choice in the menu or under the banner does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    /// Close this tab (asks first when it must).
    Close(TabId),
    /// Close every other tab.
    CloseOthers(TabId),
    /// Close every tab.
    CloseAll,
    /// Open the same session again; the ended tab closes.
    Reconnect(TabId),
    /// Copy the tab's text.
    Copy(TabId),
    /// Run an AI CLI tab's tool again, with the same files, in the same tab.
    RunAgain(TabId),
}

fn item(ui: &mut Ui, icon: &str, words: &str, keys: &str, enabled: bool) -> bool {
    let mut button = Button::new(format!("{icon}  {words}")).min_size(Vec2::new(200.0, 0.0));
    if !keys.is_empty() {
        button = button.shortcut_text(keys);
    }
    ui.add_enabled(enabled, button).clicked()
}

/// Whether the tab's session has ended, so Reconnect means something.
pub(super) fn ended(dock: &Dock, id: TabId) -> bool {
    dock.tabs.iter().find(|t| t.id == id).is_some_and(ended_now)
}

/// Whether `tab`'s session ended or failed to start.
pub(super) fn ended_now(tab: &Tab) -> bool {
    match tab.state() {
        TermState::Ended { .. } | TermState::Failed(_) => true,
        TermState::Connecting | TermState::Open | TermState::NoShell(_) => false,
    }
}

/// The menu of tab `id`.
pub(super) fn tab_menu(ui: &mut Ui, dock: &Dock, id: TabId) -> Option<Choice> {
    let mut chosen = None;
    if item(ui, X, "Close", "Ctrl Shift W", true) {
        chosen = Some(Choice::Close(id));
    }
    if item(ui, X_SQUARE, "Close others", "", dock.tabs.len() > 1) {
        chosen = Some(Choice::CloseOthers(id));
    }
    if item(ui, STACK, "Close all", "", true) {
        chosen = Some(Choice::CloseAll);
    }
    ui.separator();
    let ai = dock.tabs.iter().any(|t| t.id == id && t.ai().is_some());
    if ai {
        let can = ended(dock, id)
            && dock
                .tabs
                .iter()
                .any(|t| t.id == id && t.ai().is_some_and(|a| a.files.is_some()));
        if item(ui, ARROW_CLOCKWISE, "Run again", "", can) {
            chosen = Some(Choice::RunAgain(id));
        }
    } else if item(ui, ARROW_CLOCKWISE, "Reconnect", "", ended(dock, id)) {
        chosen = Some(Choice::Reconnect(id));
    }
    if item(ui, COPY, "Copy all text", "", true) {
        chosen = Some(Choice::Copy(id));
    }
    chosen
}

/// A button with an icon, named by its words alone.
fn named(ui: &mut Ui, icon: &str, words: &str) -> bool {
    let response = ui.button(format!("{icon}  {words}"));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, words));
    response.clicked()
}

/// The buttons under an ended session's banner (the mock's `.endact`). An AI CLI tab offers
/// Run again in place of Reconnect (state cli-20).
pub(super) fn ended_actions(ui: &mut Ui, id: TabId, ai: bool) -> Option<Choice> {
    let mut chosen = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if ai {
            if named(ui, ARROW_CLOCKWISE, "Run again") {
                chosen = Some(Choice::RunAgain(id));
            }
        } else if named(ui, ARROW_CLOCKWISE, "Reconnect") {
            chosen = Some(Choice::Reconnect(id));
        }
        if named(ui, X, "Close tab") {
            chosen = Some(Choice::Close(id));
        }
        if named(ui, COPY, "Copy all text") {
            chosen = Some(Choice::Copy(id));
        }
    });
    chosen
}

impl Dock {
    /// Carries out a choice of the menu or the ended banner.
    pub(super) fn choose(&mut self, ui: &Ui, choice: Choice) {
        match choice {
            Choice::Close(id) => self.ask_close(&[id]),
            Choice::CloseOthers(id) => {
                let others = self.others(id);
                self.ask_close(&others);
            }
            Choice::CloseAll => {
                let all = self.all_ids();
                self.ask_close(&all);
            }
            Choice::Reconnect(id) => {
                let kind = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.kind().clone());
                if let Some(kind) = kind {
                    self.close(id);
                    self.events.push(DockEvent::Reconnect(kind));
                }
            }
            Choice::RunAgain(id) => self.events.push(DockEvent::RunAgain(id)),
            Choice::Copy(id) => {
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                    ui.ctx().copy_text(tab.all_text());
                }
            }
        }
    }
}
