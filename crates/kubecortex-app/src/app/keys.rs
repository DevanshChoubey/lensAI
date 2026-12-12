//! The app's keys: which scopes of [`crate::keymap`] are asked for this frame, and what each
//! action does. Split out of `app.rs` (rule C4).

use super::Running;
use super::overlays::toggle_theme;
use crate::keymap::{self, Action as Key, Scope, TabPress};
use crate::shell::Screen;
use egui::Ui;

impl Running {
    /// Takes this frame's global keys and carries them out. The keys are in [`crate::keymap`];
    /// this only says what each action does. A modal (the palette, the keyboard map, the
    /// confirmation) makes the keys of the screens behind it wait.
    pub(super) fn keys(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        if self.keys_locked(ctx) {
            return;
        }
        let confirm_open = self.confirm.is_open();
        let modal = self.palette.is_open()
            || self.w7.settings.is_some()
            || self.keymap_open
            || confirm_open
            || self.w5.dock.confirm_open()
            || self.overlay_modal()
            || self.w24.modal()
            || self.screens.modal_open(self.shell.current().screen());
        keymap::set_modal(ctx, modal);
        if !modal && self.w5.dock.is_open() && crate::dock::Dock::has_keyboard(ctx) {
            self.terminal_keys(ctx);
            return;
        }
        self.tab_keys(ui);
        let mut scopes = self.go_scopes();
        let editing = self.w5.edit.is_some();
        if self.editable_list_shown() {
            scopes.push(Scope::EditYaml);
        }
        if !editing && self.shell.current().screen() == Screen::Pods {
            scopes.push(Scope::Shell);
        }
        if editing && !self.palette.is_open() && !self.keymap_open && !confirm_open {
            scopes.push(Scope::Editor);
        }
        // The lists behind the Edit YAML screen or a workload's logs wait for it; with no tab open
        // there is no list.
        if !editing && !self.w24.has_page() && self.shell.has_tab() {
            scopes.extend(self.list_scope());
        }
        if self.palette.is_open() {
            scopes.push(Scope::Palette);
        }
        if self.keymap_open {
            scopes.push(Scope::Overlay);
        }
        let mut palette_keys = Vec::new();
        for action in keymap::take(ctx, &scopes) {
            match action {
                Key::OpenPalette if !confirm_open => {
                    self.keymap_open = false;
                    self.palette.open();
                }
                Key::OpenKeymap if !confirm_open && !self.palette.is_open() => {
                    self.keymap_open = true;
                }
                Key::ToggleTheme => toggle_theme(ui),
                Key::Go(item) => self.go(item),
                Key::Up | Key::Down | Key::Open | Key::Close if self.palette.is_open() => {
                    palette_keys.push(action);
                }
                Key::FocusFilter | Key::Up | Key::Down | Key::Open | Key::CloseDetail => {
                    self.list_action(ctx, action);
                }
                Key::OpenLogs => self.open_logs_of_subject(),
                Key::DeleteSelected => self.delete_subject(),
                Key::EditYaml => self.edit_selected(),
                Key::ToggleDock => self.toggle_dock(),
                Key::Lock | Key::OpenSettings => self.w7_key(action),
                Key::CloseEditor => self.close_editor(),
                Key::Ux(action) => self.ux_key(ctx, action),
                Key::DryRun => self.editor_dry_run(),
                Key::ApplyEdit => self.editor_request_apply(),
                Key::OpenShell => {
                    if let Some(pod) = self.shell_subject() {
                        self.open_pod_shell(pod);
                    }
                }
                Key::Close => self.keymap_open = false,
                // The pod detail takes these for itself (`Scope::PodDetail`); Alt+1 to Alt+9 are
                // the shell's (`Scope::Contexts`).
                Key::OpenPalette
                | Key::OpenKeymap
                | Key::SwitchContext(_)
                | Key::ShowYaml
                | Key::Back => {}
            }
        }
        self.palette_keys = palette_keys;
    }

    /// A list key for the screen on show. Using a preview tab's list keeps the tab (UXR-T5). `/`
    /// goes to the list filter in the header, on the screens that have one; the screens with a
    /// search box of their own (Events, Secrets, ...) get it too.
    fn list_action(&mut self, ctx: &egui::Context, action: Key) {
        if matches!(action, Key::FocusFilter) {
            crate::shell::request_filter_focus(ctx);
        }
        self.shell.keep_current();
        self.screens.list_key(self.shell.current().screen(), action);
    }

    /// The keymap scope of the screen on show, when it has keys of its own.
    pub(super) fn list_scope(&self) -> Option<Scope> {
        match self.shell.current().screen() {
            // The pod pane beside the list leaves the list its keys; an expanded one is a page.
            Screen::Pods if self.detail.is_none() || !self.screens.pods_expanded() => {
                Some(Scope::Pods)
            }
            Screen::Deployments => Some(Scope::Deployments),
            Screen::Nodes => Some(Scope::Nodes),
            // Namespaces takes the generic lists' keys: rows, Enter (scope to it) and `/`. With no
            // context open the tab shows only the context picker: no list to take them.
            Screen::Namespaces if self.current.is_some() => Some(Scope::Kinds),
            Screen::Kind(_)
            | Screen::Secrets
            | Screen::CustomResources
            | Screen::Helm
            | Screen::Ops(_) => Some(Scope::Kinds),
            Screen::SreAgent => Some(Scope::Sre),
            Screen::Pods
            | Screen::Namespaces
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::Topology
            | Screen::Timeline
            | Screen::Compare
            | Screen::Toolbox
            | Screen::AppLog
            | Screen::UpgradeCheck
            | Screen::BestPractice
            | Screen::Vulnerabilities
            | Screen::Cost
            | Screen::Permissions => None,
        }
    }

    /// The scopes every frame takes: anywhere, the Go keys, and `W` for the SRE agent.
    fn go_scopes(&self) -> Vec<Scope> {
        let mut scopes = vec![Scope::Anywhere, Scope::Go];
        // `W` wraps the lines wherever logs are on screen (the logs take it themselves).
        if !self.logs_on_screen() {
            scopes.push(Scope::SreGo);
        }
        scopes
    }

    /// Whether logs are on screen: a workload's logs page, or a pod detail on its Logs tab. `W`
    /// wraps their lines there, so it does not open the SRE agent.
    fn logs_on_screen(&self) -> bool {
        self.w24.has_page()
            || (self.shell.current().screen() == Screen::Pods
                && self
                    .detail
                    .as_ref()
                    .is_some_and(|d| d.tab() == crate::screens::DetailTab::Logs))
    }

    /// The keys while the terminal has the keyboard: every key is the program's but the one that
    /// hides the dock and `Ctrl+Shift+W`, which closes the terminal tab (UXR-K1).
    fn terminal_keys(&mut self, ctx: &egui::Context) {
        let hide = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::J);
        if ctx.input_mut(|input| input.consume_shortcut(&hide)) {
            self.toggle_dock();
        }
        for press in keymap::take_tab_keys(ctx, true) {
            match press {
                TabPress::CloseDockTab => self.w5.dock.ask_close_selected(),
                // Not taken while the terminal has the keyboard (`take_tab_keys`).
                TabPress::Tab(_) => {}
            }
        }
    }

    /// The tab keys (UXR-T3), outside the terminal: the shell applies them and the app follows
    /// what changed.
    fn tab_keys(&mut self, ui: &Ui) {
        let now = ui.input(|input| input.time);
        for press in keymap::take_tab_keys(ui.ctx(), false) {
            match press {
                TabPress::Tab(key) => {
                    for event in self.shell.tab_key(key, now) {
                        self.apply(ui, event);
                    }
                    ui.ctx().request_repaint();
                }
                // Taken only while the terminal has the keyboard (`terminal_keys`).
                TabPress::CloseDockTab => {}
            }
        }
    }
}
