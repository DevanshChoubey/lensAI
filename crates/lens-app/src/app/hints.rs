//! What the bottom hint bar shows, from the open screen and context.

use super::Running;
use crate::keymap::HintOn;
use crate::shell::{ContextView, Screen, scope_label};

impl Running {
    /// Draws the bottom hint bar.
    pub(super) fn hint_bar(&self, ui: &mut egui::Ui, views: &[ContextView]) {
        let right = self.hint_right(views);
        crate::keymap::view::hint_bar(ui, &super::current_theme(ui), self.hint_context(), &right);
    }

    /// What the bottom bar lists keys for: the pod detail, the Pods list, or any other screen.
    pub(super) fn hint_context(&self) -> HintOn {
        match (self.shell.current().screen(), self.detail.is_some()) {
            (Screen::Pods, true) if self.screens.pods_expanded() => HintOn::Detail,
            (Screen::Pods, _) => HintOn::Pods,
            (Screen::Deployments, _) => HintOn::Deployments,
            (Screen::Nodes, _) => HintOn::Nodes,
            (Screen::Kind(_) | Screen::Secrets | Screen::CustomResources, _) => HintOn::Kinds,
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

    /// The bottom bar's right side: the namespace scope and the open context's name, as the mock.
    pub(super) fn hint_right(&self, views: &[ContextView]) -> Vec<String> {
        let Some(context) = self
            .current
            .as_ref()
            .and_then(|id| views.iter().find(|view| &view.id == id))
        else {
            return Vec::new();
        };
        vec![scope_label(&self.scope).to_owned(), context.name.clone()]
    }
}
