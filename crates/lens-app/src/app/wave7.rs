//! What the Wave 7 additions need from the app: the assistant panel, the Settings screen, the
//! lock and its idle timer.
//!
//! - The assistant panel opens on `Ctrl+I`, the rail or tab-bar icon, the palette's "Ask the
//!   assistant" and the pod crash notice's Ask why. Opening it contacts no model. Only Send and
//!   Ask why call `Api::assistant_send`; Load models and Test connection call the provider on the
//!   user's click (rule D6).
//! - Settings replaces the main screen while it is open; any sidebar entry or tab closes it. The
//!   screen reports what the user changed and this module writes the store and calls the API.
//! - The lock: the idle timer reads the injected `Clock` (rule C6) and the time of the last
//!   keyboard or pointer input. Watch updates do not count as input. On lock the app drops what
//!   is on screen that must not stay (revealed values, Edit YAML buffers, the conversation) and
//!   draws only the lock screen; the API refuses every change while locked (rule A5).

use super::wave4::Read;
use super::{Running, current_theme};
use crate::lock::{self, LockEvent};
use crate::screens::assistant::{AssistantState, PanelEvent, PanelView};
use crate::screens::settings::{Action, Change, Pane, SettingsData, SettingsScreen};
use crate::shell::ContextView;
use crate::theme::Theme;
use egui::{Context, Ui};
use lens_api::{ApiKey, AssistantInput};
use lens_core::{
    AssistantError, AssistantStatus, ContextId, KeychainState, LockState, LockWhy, ModelEntry,
    ObjectRef, Settings, Theme as ThemeChoice,
};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::SystemTime;

/// The Wave 7 services an app is built with. Each is optional: what is left out is the API's
/// default (no settings file, no system sign-in, no provider).
#[derive(Default)]
pub struct Services {
    /// Where `settings.toml` is read and written.
    pub settings: Option<Arc<lens_api::SettingsStore>>,
    /// The system sign-in the lock asks for. Without one the lock is disabled.
    pub authenticator: Option<Arc<dyn lens_api::Authenticator>>,
    /// The assistant's provider and what it reads.
    pub assistant: Option<lens_api::AssistantParts>,
    /// The key vault (the system keychain unless a test gives another).
    pub vault: Option<lens_api::KeyVault>,
}

impl Services {
    pub(super) fn apply(self, mut api: lens_api::Api) -> lens_api::Api {
        if let Some(settings) = self.settings {
            api = api.with_settings(settings);
        }
        if let Some(authenticator) = self.authenticator {
            api = api.with_authenticator(authenticator);
        }
        if let Some(parts) = self.assistant {
            api = api.with_assistant(parts);
        }
        if let Some(vault) = self.vault {
            api = api.with_key_vault(vault);
        }
        api
    }
}

/// The lock as last read from the API. Unlocked until the first frame says otherwise.
pub(super) struct LockCell(pub(super) LockState);

impl Default for LockCell {
    fn default() -> Self {
        Self(LockState::Unlocked)
    }
}

/// The Wave 7 state of [`Running`].
#[derive(Default)]
pub(super) struct Wave7 {
    /// Whether the assistant panel is shown.
    pub(super) assistant_open: bool,
    /// The conversation on screen.
    pub(super) assistant: AssistantState,
    /// The open Settings screen, if any.
    pub(super) settings: Option<SettingsScreen>,
    /// The last answer of a Settings action, in words.
    note: Option<String>,
    /// The lock, as the API said this frame.
    pub(super) lock: LockCell,
    /// The sign-in the lock screen asked for.
    unlock: Read<LockState>,
    models: Read<Result<Vec<ModelEntry>, AssistantError>>,
    test: Read<Result<(), AssistantError>>,
    keychain: Read<KeychainState>,
    saved: Read<Result<KeychainState, lens_api::KeyError>>,
    keychain_asked: bool,
    /// The time of the last keyboard or pointer input, on the app clock.
    last_input: Option<SystemTime>,
    /// The theme choice last applied to egui, so a change is applied once.
    applied_theme: Option<ThemeChoice>,
}

/// What the Wave 7 parts draw this frame, taken before the frame's borrows begin.
pub(super) struct Frame {
    theme: Theme,
    status: AssistantStatus,
    open: Option<ContextView>,
    settings: Option<SettingsData>,
}

/// What the assistant panel and Settings asked for while they were drawn.
#[derive(Default)]
pub(super) struct Out {
    panel: Vec<PanelEvent>,
    settings: Vec<Action>,
}

impl Wave7 {
    /// Draws the assistant panel at the right of the main sheet, then Settings in place of the
    /// screen (`screen` is not run while Settings is open).
    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        frame: &Frame,
        out: &mut Out,
        screen: impl FnOnce(&mut Ui),
    ) {
        if self.assistant_open {
            let theme = frame.theme;
            let state = &mut self.assistant;
            egui::Panel::right("assistant-panel")
                .exact_size(crate::screens::assistant::WIDTH)
                .resizable(false)
                .show_separator_line(true)
                .frame(
                    egui::Frame::new()
                        .fill(theme.palette.sheet)
                        .inner_margin(14),
                )
                .show(ui, |ui| {
                    let view = PanelView {
                        theme: &theme,
                        status: &frame.status,
                        context: frame.open.as_ref(),
                    };
                    out.panel = crate::screens::assistant::show(ui, state, &view);
                });
        }
        if let (Some(settings), Some(data)) = (self.settings.as_mut(), frame.settings.as_ref()) {
            out.settings = settings.show(ui, &data.view(&frame.theme));
        } else {
            // The panel took its width from `ui`; the screen draws in what is left, in a child
            // ui: a right panel does not narrow its top-down parent.
            let rest = egui::UiBuilder::new().max_rect(ui.available_rect_before_wrap());
            ui.scope_builder(rest, screen);
        }
    }
}

impl Running {
    /// What the Wave 7 parts need this frame.
    pub(super) fn w7_frame(&self, ui: &Ui, views: &[ContextView]) -> Frame {
        let names = views.iter().map(|v| v.name.clone()).collect();
        Frame {
            theme: current_theme(ui),
            status: self.api.assistant_status(),
            open: views
                .iter()
                .find(|v| Some(&v.id) == self.current.as_ref())
                .cloned(),
            settings: self.settings_data(names),
        }
    }

    /// Carries out what the panel and Settings asked for.
    pub(super) fn apply_w7(&mut self, out: Out) {
        self.apply_panel(out.panel);
        self.apply_settings(out.settings);
    }

    /// The start-of-frame Wave 7 step: the lock and its idle timer, the running turn, the tickets
    /// of Settings actions and the theme setting.
    pub(super) fn w7_step(&mut self, ui: &Ui, now: SystemTime) {
        let ctx = ui.ctx();
        let input = ctx.input(|i| !i.events.is_empty() || i.pointer.is_moving());
        if input || self.w7.last_input.is_none() {
            self.w7.last_input = Some(now);
        }
        let was_locked = self.w7.lock.0.is_locked();
        self.poll_unlock();
        self.w7.lock.0 = self.api.lock_state();
        self.idle_lock(ctx, now);
        if self.w7.lock.0.is_locked() && !was_locked {
            self.on_locked(now);
        }
        if was_locked && !self.w7.lock.0.is_locked() {
            self.w7.last_input = Some(now);
        }
        if self.w7.assistant.poll() {
            ctx.request_repaint();
        }
        self.poll_settings_tickets(ctx);
        self.apply_theme_setting(ctx);
    }

    fn poll_unlock(&mut self) {
        if self.w7.unlock.poll() {
            self.w7.unlock = Read::default();
        }
        self.w7.unlock.result = None;
    }

    /// Locks when the idle time in Settings has passed with no input (the plan's idle timer).
    fn idle_lock(&mut self, ctx: &Context, now: SystemTime) {
        let LockState::Unlocked = self.w7.lock.0 else {
            return;
        };
        let Some(after) = self.api.settings_store().settings().lock_after.idle() else {
            return;
        };
        let since = self.w7.last_input.unwrap_or(now);
        let idle = now.duration_since(since).unwrap_or_default();
        if idle >= after {
            self.w7.lock.0 = self.api.lock(LockWhy::Idle);
        } else {
            ctx.request_repaint_after(after.saturating_sub(idle));
        }
    }

    /// Drops what must not stay on screen once the window is locked.
    fn on_locked(&mut self, now: SystemTime) {
        self.w7.assistant.clear();
        self.w5.edit = None;
        self.w6.values = super::helm_values::HelmValues::default();
        self.confirm.observe_reveals(None, false, now);
        self.keymap_open = false;
    }

    /// Locks now (`Ctrl+L`, the palette, Settings). Does nothing where the system offers no
    /// sign-in.
    pub(super) fn lock_now(&mut self) {
        let was_locked = self.w7.lock.0.is_locked();
        self.w7.lock.0 = self.api.lock(LockWhy::Manual);
        if self.w7.lock.0.is_locked() && !was_locked {
            self.on_locked(self.clock.now());
        }
    }

    /// Why Lock cannot run now, for the palette.
    pub(super) fn lock_blocked(&self) -> Option<&'static str> {
        matches!(self.w7.lock.0, LockState::Unavailable)
            .then_some("This system offers no sign-in the app can ask for")
    }

    /// Draws the lock screen when locked. `true` when it did, and nothing else is drawn.
    pub(super) fn lock_screen(&mut self, ui: &mut Ui) -> bool {
        if !self.w7.lock.0.is_locked() {
            return false;
        }
        let theme = current_theme(ui);
        let signing_in = self.w7.unlock.ticket.is_some();
        match lock::show(ui, &theme, self.w7.lock.0, signing_in) {
            Some(LockEvent::SignIn) => self.w7.unlock.ticket = Some(self.api.request_unlock()),
            Some(LockEvent::Quit) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            None => {}
        }
        if signing_in {
            ui.ctx().request_repaint();
        }
        true
    }

    /// Whether the lock holds the keyboard. Locked: no key reaches the app, not even Ctrl+L.
    pub(super) fn keys_locked(&self, ctx: &egui::Context) -> bool {
        let locked = self.w7.lock.0.is_locked();
        if locked {
            crate::keymap::set_modal(ctx, true);
        }
        locked
    }

    /// Carries out a Wave 7 key.
    pub(super) fn w7_key(&mut self, key: crate::keymap::Action) {
        use crate::keymap::Action as Key;
        match key {
            Key::ToggleAssistant => self.toggle_assistant(),
            Key::Lock => self.lock_now(),
            Key::OpenSettings => self.open_settings(),
            Key::OpenPalette
            | Key::OpenKeymap
            | Key::ToggleTheme
            | Key::Go(_)
            | Key::SwitchContext(_)
            | Key::Up
            | Key::Down
            | Key::Open
            | Key::FocusFilter
            | Key::CloseDetail
            | Key::Close
            | Key::OpenLogs
            | Key::DeleteSelected
            | Key::EditYaml
            | Key::ToggleDock
            | Key::CloseEditor
            | Key::DryRun
            | Key::ApplyEdit
            | Key::OpenShell
            | Key::ShowYaml
            | Key::Back => {}
        }
    }

    /// The start of the Wave 7 part of a frame: asks the keychain once on the Assistant pane, then
    /// draws the lock screen when locked. Returns true when the frame ends here.
    pub(super) fn w7_gate(&mut self, ui: &mut Ui) -> bool {
        self.ask_keychain_once();
        if self.lock_screen(ui) {
            return true;
        }
        self.shell.set_assistant_open(self.w7.assistant_open);
        false
    }

    /// Shows or hides the assistant panel.
    pub(super) fn toggle_assistant(&mut self) {
        self.w7.assistant_open = !self.w7.assistant_open;
    }

    /// Shows the assistant panel. Contacts nothing.
    pub(super) fn open_assistant(&mut self) {
        self.w7.assistant_open = true;
    }

    /// Opens Settings on its first pane, or the one it was on.
    pub(super) fn open_settings(&mut self) {
        if self.w7.settings.is_none() {
            self.w7.settings = Some(SettingsScreen::new(Pane::Appearance));
        }
    }

    /// Closes Settings (a sidebar entry or a tab was chosen).
    pub(super) fn close_settings(&mut self) {
        self.w7.settings = None;
    }

    /// The pod crash notice's Ask why: the engine writes the question and sends it, now. The
    /// panel opens first; with no model set up it shows the setup notice and nothing is sent.
    pub(super) fn ask_why(&mut self, target: ObjectRef) {
        self.w7.assistant_open = true;
        if self.w7.assistant.running() || !self.assistant_ready() {
            return;
        }
        let context = target.context.clone();
        let shown = format!("Ask why: {} {}", target.kind, target.name);
        let ticket = self.api.assistant_send(
            self.w7.assistant.conversation_on(&context),
            &context,
            AssistantInput::AskWhy(target),
        );
        self.w7.assistant.begin(shown, &context, ticket);
    }

    fn assistant_ready(&self) -> bool {
        matches!(self.api.assistant_status(), AssistantStatus::Ready { .. })
    }

    fn send_message(&mut self, text: String) {
        let Some(context) = self.current.clone() else {
            return;
        };
        if self.w7.assistant.running() || !self.assistant_ready() {
            return;
        }
        let conversation = self.w7.assistant.conversation_on(&context);
        let ticket = self.api.assistant_send(
            conversation,
            &context,
            AssistantInput::Message(text.clone()),
        );
        self.w7.assistant.begin(text, &context, ticket);
    }

    /// Carries out what the panel asked for.
    pub(super) fn apply_panel(&mut self, events: Vec<PanelEvent>) {
        for event in events {
            match event {
                PanelEvent::Close => self.w7.assistant_open = false,
                PanelEvent::OpenSettings => {
                    self.open_settings();
                    if let Some(screen) = self.w7.settings.as_mut() {
                        screen.set_pane(Pane::Assistant);
                    }
                }
                PanelEvent::Send(text) => self.send_message(text),
                PanelEvent::Stop => self.w7.assistant.stop(),
            }
        }
    }

    /// What the Settings screen shows this frame, or `None` when it is closed.
    pub(super) fn settings_data(&self, contexts: Vec<String>) -> Option<SettingsData> {
        self.w7.settings.as_ref()?;
        let store = self.api.settings_store();
        Some(SettingsData {
            settings: store.settings(),
            issues: store.issues(),
            status: self.api.assistant_status(),
            keychain: self.api.keychain_state(),
            lock: self.w7.lock.0,
            contexts,
            note: self.w7.note.clone(),
        })
    }

    /// The first time the Assistant pane is shown, asks the system keychain whether it is there:
    /// the user opened the pane, which is the user action that allows it (rule D6).
    pub(super) fn ask_keychain_once(&mut self) {
        let on_pane = self
            .w7
            .settings
            .as_ref()
            .is_some_and(|s| s.pane() == Pane::Assistant);
        if on_pane && !self.w7.keychain_asked {
            self.w7.keychain_asked = true;
            self.w7.keychain.ticket = Some(self.api.check_keychain());
        }
    }

    /// Carries out what Settings asked for.
    pub(super) fn apply_settings(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Set(change) => self.apply_change(&change),
                Action::Endpoint(text) => {
                    self.write(|s| s.assistant.endpoint = non_empty(&text));
                }
                Action::Model(text) => {
                    self.write(|s| s.assistant.model = non_empty(&text));
                }
                Action::CheckKeychain => self.w7.keychain.ticket = Some(self.api.check_keychain()),
                Action::SaveKey(text) => {
                    if let Some(key) = ApiKey::new(text) {
                        self.w7.saved.ticket = Some(self.api.save_key(key));
                    }
                }
                Action::RemoveKey => self.w7.saved.ticket = Some(self.api.remove_key()),
                Action::LoadModels => self.w7.models.ticket = Some(self.api.assistant_models()),
                Action::TestConnection => self.w7.test.ticket = Some(self.api.assistant_test()),
                Action::Lock => self.lock_now(),
            }
        }
    }

    fn write(&mut self, change: impl FnOnce(&mut Settings)) {
        if let Err(error) = self.api.settings_store().update(change) {
            self.w7.note = Some(format!("The setting was not saved: {error}"));
        }
    }

    fn apply_change(&mut self, change: &Change) {
        match change {
            Change::Theme(v) => self.write(|s| s.theme = *v),
            Change::TextSize(v) => self.write(|s| s.text_size = *v),
            Change::Density(v) => self.write(|s| s.density = *v),
            Change::WatchReconnect(v) => self.write(|s| s.watch_reconnect = *v),
            Change::LockAfter(v) => self.write(|s| s.lock_after = *v),
            Change::Provider(v) => self.write(|s| s.assistant.provider = Some(*v)),
            Change::Logs(v) => self.write(|s| s.assistant.logs = *v),
            Change::LogsOnProtected(v) => self.write(|s| s.assistant.logs_on_protected = *v),
            Change::Protected(name, on) => {
                let id = ContextId(name.clone());
                self.write(|s| {
                    if *on {
                        s.protected.insert(name.clone());
                    } else {
                        s.protected.remove(name);
                    }
                });
                self.api.set_protected(&id, *on);
                if *on {
                    self.protected.insert(id);
                } else {
                    self.protected.remove(&id);
                }
            }
        }
    }

    fn poll_settings_tickets(&mut self, ctx: &Context) {
        let lost = [
            self.w7.keychain.poll(),
            self.w7.models.poll(),
            self.w7.test.poll(),
            self.w7.saved.poll(),
        ];
        if lost.contains(&true) {
            self.w7.note = Some("The request stopped before it answered.".to_owned());
        }
        if self.w7.keychain.ticket.is_some()
            || self.w7.models.ticket.is_some()
            || self.w7.test.ticket.is_some()
            || self.w7.saved.ticket.is_some()
        {
            ctx.request_repaint();
        }
        if let Some(result) = self.w7.models.result.take() {
            self.w7.note = Some(match result {
                Ok(models) => format!(
                    "{} models: {}",
                    models.len(),
                    models
                        .iter()
                        .map(|m| m.label.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Err(error) => error.to_string(),
            });
        }
        if let Some(result) = self.w7.test.result.take() {
            self.w7.note = Some(match result {
                Ok(()) => "Connected.".to_owned(),
                Err(error) => error.to_string(),
            });
        }
        if let Some(Err(error)) = self.w7.saved.result.take() {
            self.w7.note = Some(error.to_string());
        }
        self.w7.keychain.result = None;
    }

    /// Applies the theme setting to egui when it changes. The first frame only records it, so a
    /// default "System" does not override a theme the host chose.
    fn apply_theme_setting(&mut self, ctx: &Context) {
        let choice = self.api.settings_store().settings().theme;
        if self.w7.applied_theme == Some(choice)
            || (self.w7.applied_theme.is_none() && choice == ThemeChoice::System)
        {
            self.w7.applied_theme = Some(choice);
            return;
        }
        self.w7.applied_theme = Some(choice);
        match choice {
            ThemeChoice::System => ctx.set_theme(egui::ThemePreference::System),
            ThemeChoice::Light => ctx.set_theme(egui::Theme::Light),
            ThemeChoice::Dark => ctx.set_theme(egui::Theme::Dark),
            // Not built: the button is disabled, and a file that holds it changes nothing.
            ThemeChoice::HighContrast => {}
        }
    }

    /// The protected contexts the settings name, applied to the gate at start.
    pub(super) fn protect_from_settings(&mut self) {
        let names: BTreeSet<String> = self.api.settings_store().settings().protected;
        for name in names {
            let id = ContextId(name);
            self.api.set_protected(&id, true);
            self.protected.insert(id);
        }
    }
}

fn non_empty(text: &str) -> Option<String> {
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_owned())
}
