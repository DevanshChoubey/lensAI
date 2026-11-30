//! What the bottom hint bar shows, from the open screen and context.

use super::Running;
use crate::keymap::HintOn;
use crate::shell::{
    ContextView, Screen, ShellEvent, StatusAction, scope_label, status_right, status_word,
};

impl Running {
    /// Draws the bottom hint bar; its connection button's Reconnect becomes
    /// [`ShellEvent::Reconnect`] (UXR-F3).
    pub(super) fn hint_bar(&self, ui: &mut egui::Ui, views: &[ContextView]) -> Option<ShellEvent> {
        let theme = super::current_theme(ui);
        let context = self
            .current
            .as_ref()
            .and_then(|id| views.iter().find(|view| &view.id == id));
        let latest = self.namespaces.as_ref().and_then(super::Watch::latest);
        let word = status_word(latest.as_deref(), self.zone);
        let scope = scope_label(&self.scope).to_owned();
        let mut action = None;
        crate::keymap::view::hint_bar(ui, &theme, self.hint_context(), |ui| {
            action = status_right(ui, &theme.palette, &scope, context, Some(&word));
        });
        action.map(|action| match action {
            StatusAction::Reconnect => ShellEvent::Reconnect,
        })
    }

    /// What the bottom bar lists keys for: the pod detail, the Pods list, or any other screen.
    pub(super) fn hint_context(&self) -> HintOn {
        match (self.shell.current().screen(), self.detail.is_some()) {
            (Screen::Pods, true) if self.screens.pods_expanded() => HintOn::Detail,
            (Screen::Pods, _) => HintOn::Pods,
            (Screen::Deployments, _) => HintOn::Deployments,
            (Screen::Nodes, _) => HintOn::Nodes,
            (Screen::Kind(_) | Screen::Secrets | Screen::CustomResources | Screen::Ops(_), _) => {
                HintOn::Kinds
            }
            (
                Screen::Namespaces
                | Screen::Events
                | Screen::Problems
                | Screen::Overview
                | Screen::PortForwards
                | Screen::Terminals
                | Screen::Helm
                | Screen::Topology
                | Screen::NotBuilt,
                _,
            ) => HintOn::Home,
        }
    }
}
