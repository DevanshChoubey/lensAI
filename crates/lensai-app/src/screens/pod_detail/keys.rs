//! What the detail's own keys do (their rows are in the keymap table).

use super::{DetailTab, PodDetailEvent, PodDetailScreen};
use crate::keymap::Action;

impl PodDetailScreen {
    /// Carries out one key of [`crate::keymap::Scope::PodDetail`].
    pub(super) fn key(&mut self, action: Action, events: &mut Vec<PodDetailEvent>) {
        match action {
            Action::Back => events.push(PodDetailEvent::Close),
            Action::OpenLogs => self.open_logs(events),
            Action::ShowYaml => self.tab = DetailTab::Yaml,
            Action::OpenPalette
            | Action::OpenKeymap
            | Action::ToggleTheme
            | Action::SwitchContext(_)
            | Action::Go(_)
            | Action::Up
            | Action::Down
            | Action::Open
            | Action::FocusFilter
            | Action::DeleteSelected
            | Action::CloseDetail
            | Action::EditYaml
            | Action::ToggleDock
            | Action::ToggleAssistant
            | Action::Lock
            | Action::OpenSettings
            | Action::Ux(_)
            | Action::CloseEditor
            | Action::OpenShell
            | Action::DryRun
            | Action::ApplyEdit
            | Action::Close => {}
        }
    }
}

impl PodDetailScreen {
    /// The Shell action (`S`): opens a shell in the pod. The app picks the container.
    pub(super) fn shell_button(
        &self,
        ui: &mut egui::Ui,
        p: &crate::theme::Palette,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let icon = crate::theme::icons::TERMINAL_WINDOW;
        if super::action(ui, p, icon, "Shell", Some("S"), false, true)
            .on_hover_text("Open a shell in this pod")
            .clicked()
        {
            events.push(PodDetailEvent::Shell(self.target.clone()));
        }
    }
}
