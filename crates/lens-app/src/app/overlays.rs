//! The overlays drawn over every screen (the palette, the keyboard map, the confirmation dialog)
//! and what the palette's choices do.

use super::{Running, current_theme, rows, toggle_theme};
use crate::confirm::ContextChip;
use crate::keymap;
use crate::palette::{Choice, Command, Source};
use crate::shell::{ContextView, NavItem};
use egui::Ui;
use lens_api::Watch;

impl Running {
    /// The palette and the keyboard map, drawn over everything else.
    pub(super) fn overlays(&mut self, ui: &Ui, views: &[ContextView]) {
        let theme = current_theme(ui);
        if self.keymap_open && keymap::view::overlay(ui.ctx(), &theme) {
            self.keymap_open = false;
        }
        let pods = self.pods.as_ref().and_then(Watch::latest);
        let deployments = self.deployments.as_ref().and_then(Watch::latest);
        let subject = self.subject();
        let source = Source {
            contexts: views,
            current: self.current.as_ref(),
            pods: rows(pods.as_deref()),
            deployments: rows(deployments.as_deref()),
            subject: subject
                .as_ref()
                .map(|(namespace, name)| (namespace.as_str(), name.as_str())),
            stamp: [
                self.pods.as_ref().map(Watch::generation),
                self.deployments.as_ref().map(Watch::generation),
            ]
            .into_iter()
            .flatten()
            .fold(u64::try_from(views.len()).unwrap_or(0), u64::saturating_add),
        };
        let keys = std::mem::take(&mut self.palette_keys);
        if let Some(choice) = self.palette.show(ui.ctx(), &theme, &source, &keys) {
            self.run(ui, choice);
            // The screen and the hint bar were drawn before the choice ran: draw them again.
            ui.ctx().request_repaint();
        }
    }

    /// Carries out what the palette picked.
    pub(super) fn run(&mut self, ui: &Ui, choice: Choice) {
        match choice {
            Choice::Screen(item) => self.go(item),
            Choice::Pod { namespace, name } => {
                self.shell.go(NavItem::Pods);
                self.screens.select_pod(&namespace, &name);
                self.open_pod(&namespace, &name);
            }
            Choice::Deployment { .. } => self.go(NavItem::Deployments),
            Choice::Context(id) => self.open_context(id),
            Choice::Command(command) => match command {
                Command::ToggleTheme => toggle_theme(ui),
                Command::ShowKeymap => self.keymap_open = true,
                Command::SwitchContext(id) => self.open_context(id),
                Command::OpenLogs => self.open_logs_of_subject(),
                Command::DeletePod => self.delete_subject(),
            },
        }
    }

    /// The confirmation dialog and its toast. The Delete key that opens it is in the keymap.
    pub(super) fn confirmations(&mut self, ui: &Ui, views: &[ContextView]) {
        self.confirm.set_contexts(views.iter().map(|view| {
            let chip = ContextChip {
                name: view.name.clone(),
                color: view.color,
            };
            (view.id.clone(), chip)
        }));
        let theme = current_theme(ui);
        self.confirm
            .show(ui.ctx(), &theme, &self.api, self.clock.now());
    }
}
