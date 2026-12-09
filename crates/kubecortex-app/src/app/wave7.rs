//! What the Wave 7 additions need from the app: the assistant panel, the Settings screen, the
//! lock and its idle timer.
//!
//! - The assistant panel opens on `Ctrl+I`, the top bar's icon, the palette's "Ask the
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
use crate::confirm::NotOpened;
use crate::lock::{self, LockEvent};
use crate::screens::assistant::{self, AssistantState, PanelEvent, PanelView};
use crate::screens::settings::{
    Action, Change, ContextMetrics, Pane, SettingsData, SettingsScreen,
};
use crate::shell::NavItem;
use crate::shell::{ClockZone, ContextView};
use crate::theme::Theme;
use egui::{Context, Ui};
use kubecortex_api::{ApiKey, AssistantInput};
use kubecortex_core::{
    AssistantError, AssistantStatus, ContextId, KeychainState, LockState, LockWhy, ModelEntry,
    ObjectRef, Settings, SourceKind, SourceTarget, TextSize, Theme as ThemeChoice,
};
use std::collections::BTreeSet;
use std::time::SystemTime;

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
    pub(super) note: Option<String>,
    /// The lock, as the API said this frame.
    pub(super) lock: LockCell,
    /// The sign-in the lock screen asked for.
    unlock: Read<LockState>,
    models: Read<Result<Vec<ModelEntry>, AssistantError>>,
    test: Read<Result<(), AssistantError>>,
    keychain: Read<KeychainState>,
    saved: Read<Result<KeychainState, kubecortex_api::KeyError>>,
    keychain_asked: bool,
    /// The External URL form's open tickets (Wave 36).
    pub(super) external: super::external_url::ExternalTickets,
    /// The time of the last keyboard or pointer input, on the app clock.
    last_input: Option<SystemTime>,
    /// The theme choice last applied to egui, so a change is applied once.
    applied_theme: Option<ThemeChoice>,
    /// The text size last applied to egui, so a change is applied once and the user's Ctrl+ and
    /// Ctrl- in between are not undone each frame.
    applied_text: Option<TextSize>,
}

/// What the Wave 7 parts draw this frame, taken before the frame's borrows begin.
pub(super) struct Frame {
    theme: Theme,
    status: AssistantStatus,
    open: Option<ContextView>,
    settings: Option<SettingsData>,
    zone: ClockZone,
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
            let room = ui.available_width();
            let width = crate::screens::panel_size::width(
                ui.ctx(),
                assistant::PANEL_KEY,
                assistant::WIDTH,
                room,
            );
            let shown = egui::Panel::right("assistant-panel")
                .exact_size(width)
                .resizable(false)
                .show_separator_line(true)
                .frame(assistant::panel_frame(&theme))
                .show(ui, |ui| {
                    let view = PanelView {
                        theme: &theme,
                        status: &frame.status,
                        context: frame.open.as_ref().map(|c| assistant::OpenContext {
                            id: &c.id,
                            name: &c.name,
                        }),
                        zone: frame.zone,
                    };
                    out.panel = assistant::show(ui, state, &view);
                    assistant::apply_local(state, &mut out.panel);
                });
            crate::screens::panel_size::handle(
                ui,
                &theme,
                assistant::PANEL_KEY,
                shown.response.rect,
                room,
            );
        }
        if let (Some(settings), Some(data)) = (self.settings.as_mut(), frame.settings.as_ref()) {
            out.settings = settings.show(ui, &data.view(&frame.theme));
        } else {
            // The panel took its width from `ui`; the screen draws in what is left, in a child
            // ui: a right panel does not narrow its top-down parent.
            let area = ui.available_rect_before_wrap();
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                // Keep what the screen paints out from under the panel.
                ui.set_clip_rect(area.intersect(ui.clip_rect()));
                screen(ui);
            });
        }
    }
}

impl Running {
    /// What the Wave 7 parts need this frame.
    pub(super) fn w7_frame(&self, ui: &Ui, views: &[ContextView]) -> Frame {
        let names = views.iter().map(|v| v.name.clone()).collect();
        let metrics = views
            .iter()
            .map(|v| ContextMetrics {
                id: v.id.clone(),
                name: v.name.clone(),
                view: self.api.metrics_source(&v.id),
            })
            .collect();
        Frame {
            theme: current_theme(ui),
            status: self.api.assistant_status(),
            open: views
                .iter()
                .find(|v| Some(&v.id) == self.current.as_ref())
                .cloned(),
            settings: self.settings_data(names, metrics),
            zone: self.zone,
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
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        self.open_reviewed();
        self.poll_settings_tickets(ctx);
        self.apply_theme_setting(ctx);
        self.apply_display_settings(ctx);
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
        // An open confirmation is cancelled, never confirmed; one already on its way stays so its
        // outcome is reported.
        if let Some(current) = self.current.clone() {
            self.confirm.switched_from(&self.api, &current);
        }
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
        let after = self.api.settings_store().settings().lock_after;
        match lock::show(ui, &theme, self.w7.lock.0, after, signing_in) {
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
        // An open right-click menu has the keys: the arrows, Enter and Esc are its own (Y6).
        let locked = self.w7.lock.0.is_locked() || crate::menu::is_open(ctx);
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
            | Key::Ux(_)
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
        let input = AssistantInput::AskWhy(target);
        let ticket = self.api.assistant_send(
            self.w7.assistant.conversation_on(&context),
            &context,
            input.clone(),
        );
        let now = self.clock.now();
        self.w7.assistant.begin(shown, input, &context, ticket, now);
    }

    fn assistant_ready(&self) -> bool {
        matches!(self.api.assistant_status(), AssistantStatus::Ready { .. })
    }

    fn send_message(&mut self, text: String) {
        if let Some(context) = self.current.clone() {
            self.send_message_on(&context, text);
        }
    }

    fn send_message_on(&mut self, context: &kubecortex_core::ContextId, text: String) {
        if self.w7.assistant.running() || !self.assistant_ready() {
            return;
        }
        let conversation = self.w7.assistant.conversation_on(context);
        let input = AssistantInput::Message(text.clone());
        let ticket = self
            .api
            .assistant_send(conversation, context, input.clone());
        let now = self.clock.now();
        self.w7.assistant.begin(text, input, context, ticket, now);
    }

    /// Sends the last question again, on the context it was asked on (the user pressed "Send
    /// again", "Ask again" or "Read again").
    fn resend(&mut self) {
        let Some(input) = self.w7.assistant.last_input() else {
            return;
        };
        match input {
            // On the conversation's own context, whichever one is on show: a question asked of one
            // cluster is never put to another.
            AssistantInput::Message(text) => {
                if let Some(context) = self.w7.assistant.selected_context().cloned() {
                    self.send_message_on(&context, text);
                }
            }
            AssistantInput::AskWhy(target) => self.ask_why(target),
        }
    }

    /// Asks the engine to prepare a proposal for the dialog. The user pressed "Review and
    /// confirm"; the engine reads the object again and runs the dry run, and nothing runs until
    /// the dialog's own confirm (rules A4, A10).
    fn review_proposal(&mut self, proposal: &kubecortex_core::Proposal) {
        let Some(current) = self.current.clone() else {
            return;
        };
        let ticket = self.api.review_proposal(proposal, &current);
        self.w7.assistant.begin_review(proposal.id, ticket);
    }

    /// Puts a reviewed proposal's plan in the confirmation dialog.
    fn open_reviewed(&mut self) {
        while let Some(opened) = self.w7.assistant.take_opened() {
            let assistant::Opened {
                proposal,
                conversation,
                review,
            } = opened;
            // The review was asked for on another context (the answer came after a switch): its
            // confirmation was cancelled with that switch and does not open over this one (A5).
            if self.w7.assistant.context_of(conversation) != self.current.as_ref() {
                self.w7.assistant.review_not_opened(
                    conversation,
                    proposal,
                    "The cluster changed before the review finished. Nothing ran; review it again \
                     on its own cluster.",
                );
                continue;
            }
            if let Err(why) = self.confirm.request_review(review) {
                let text = match why {
                    NotOpened::Busy => "Another confirmation is open. Close it and review again.",
                    NotOpened::NoPlan => "The review did not prepare a change. Nothing ran.",
                };
                self.w7
                    .assistant
                    .review_not_opened(conversation, proposal, text);
            }
        }
    }

    /// Shows a source the user clicked in the app: switches to its context, then the screen that
    /// lists it.
    fn open_source(&mut self, kind: SourceKind, target: &SourceTarget) {
        let (context, object) = match target {
            SourceTarget::Object(o) => (&o.context, Some(o)),
            SourceTarget::Release(r) => (&r.context, None),
            SourceTarget::Namespace { context, .. } | SourceTarget::Context(context) => {
                (context, None)
            }
        };
        self.open_context(context.clone());
        if let Some(o) = object
            && let Some(namespace) = &o.namespace
            && matches!(kind, SourceKind::Pods | SourceKind::Logs)
        {
            self.shell.go(NavItem::Pods);
            self.screens.select_pod(namespace, &o.name);
            self.open_pod_page(namespace, &o.name);
            return;
        }
        self.go(nav_of(kind));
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
                PanelEvent::Resend => self.resend(),
                PanelEvent::Stop => self.w7.assistant.stop(),
                PanelEvent::Review(proposal) => self.review_proposal(&proposal),
                PanelEvent::SwitchContext(id) => self.open_context(id),
                PanelEvent::OpenSource(kind, target) => self.open_source(kind, &target),
                // Taken by the panel itself (`assistant::apply_local`); nothing reaches here.
                PanelEvent::Dismiss(_) => {}
            }
        }
    }

    /// What the Settings screen shows this frame, or `None` when it is closed.
    pub(super) fn settings_data(
        &self,
        contexts: Vec<String>,
        metrics: Vec<ContextMetrics>,
    ) -> Option<SettingsData> {
        self.w7.settings.as_ref()?;
        let store = self.api.settings_store();
        Some(SettingsData {
            settings: store.settings(),
            issues: store.issues(),
            status: self.api.assistant_status(),
            keychain: self.api.keychain_state(),
            lock: self.w7.lock.0,
            applied: self.api.applied_settings(),
            contexts,
            note: self.w7.note.clone(),
            metrics,
            zone: self.zone,
            ai: Some(self.ai_data()),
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
                    if let Some(key) = ApiKey::new(text.into_inner()) {
                        self.w7.saved.ticket = Some(self.api.save_key(key));
                    }
                }
                Action::RemoveKey => self.w7.saved.ticket = Some(self.api.remove_key()),
                Action::LoadModels => self.w7.models.ticket = Some(self.api.assistant_models()),
                Action::TestConnection => self.w7.test.ticket = Some(self.api.assistant_test()),
                Action::Lock => self.lock_now(),
                Action::TurnOffProduction { context, typed } => {
                    self.turn_off_production(&context, &typed);
                }
                Action::MetricsCheck(context) => self.api.metrics_check(&context),
                Action::MetricsSource(context, source) => {
                    let saved = self.api.set_metrics_source(&context, source);
                    self.metrics_saved(saved);
                }
                Action::MetricsUse(context, candidate) => {
                    let saved = self.api.metrics_use_candidate(&context, &candidate);
                    self.metrics_saved(saved);
                }
                Action::MetricsPortForward(context) => self.metrics_port_forward(&context),
                Action::MetricsProxy(context) => {
                    let saved = self.api.metrics_use_proxy(&context);
                    self.metrics_saved(saved);
                }
                Action::ExternalTest {
                    context,
                    external,
                    secret,
                } => self.external_test(context, external, secret),
                Action::ExternalSave {
                    context,
                    external,
                    secret,
                } => self.external_save(context, external, secret),
                Action::ExternalSecretSaved { context, auth } => {
                    self.external_secret_saved(context, &auth);
                }
                Action::Ai(action) => self.apply_ai(action),
            }
        }
    }

    /// Puts a failed metrics-source save into the note.
    pub(super) fn metrics_saved(&mut self, saved: Result<(), kubecortex_api::SettingsError>) {
        if let Err(error) = saved {
            self.w7.note = Some(format!("The metrics source was not saved: {error}"));
        }
    }

    /// "Use port-forward instead" for `context`.
    pub(super) fn metrics_port_forward(&mut self, context: &kubecortex_core::ContextId) {
        match self.api.metrics_use_port_forward(context) {
            Ok(true) => {}
            Ok(false) => {
                self.w7.note =
                    Some("Port-forward is not offered for this source any more.".to_owned());
            }
            Err(error) => {
                self.w7.note = Some(format!("The metrics source was not saved: {error}"));
            }
        }
    }

    /// Opens Settings > Context on `context` (a pod's Metrics tab asked).
    pub(super) fn open_metrics_settings(&mut self, context: &kubecortex_core::ContextId) {
        self.open_settings();
        if let Some(screen) = self.w7.settings.as_mut() {
            screen.set_pane(Pane::Context);
            screen.select_context(context.as_str());
        }
    }

    pub(super) fn write(&mut self, change: impl FnOnce(&mut Settings)) {
        if let Err(error) = self.api.settings_store().update(change) {
            self.w7.note = Some(format!("The setting was not saved: {error}"));
        }
    }

    fn apply_change(&mut self, change: &Change) {
        match change {
            Change::Theme(v) => self.write(|s| s.theme = *v),
            Change::TextSize(v) => self.write(|s| s.text_size = *v),
            Change::Density(v) => self.write(|s| s.density = *v),
            Change::CompactRows(v) => self.write(|s| s.compact_rows = *v),
            Change::ReduceMotion(v) => self.write(|s| s.reduce_motion = *v),
            Change::LockAfter(v) => self.write(|s| s.lock_after = *v),
            Change::Provider(v) => self.write(|s| s.assistant.provider = Some(*v)),
            Change::Logs(v) => self.write(|s| s.assistant.logs = *v),
            Change::LogsOnProtected(v) => self.write(|s| s.assistant.logs_on_protected = *v),
            Change::Protect(name) => {
                let id = ContextId(name.clone());
                self.write(|s| {
                    s.protected.insert(name.clone());
                });
                match self.api.set_protected(&id, true) {
                    Ok(()) => {
                        self.protected.insert(id);
                    }
                    Err(error) => self.w7.note = Some(error.to_string()),
                }
            }
        }
    }

    /// Turns production off through the API's typed-name path (rule A11): the API compares the
    /// typed text with the name, clears the flag and records it. A refusal leaves it on.
    fn turn_off_production(&mut self, context: &str, typed: &str) {
        let id = ContextId(context.to_owned());
        match self.api.turn_off_production(&id, typed) {
            Ok(()) => {
                self.protected.remove(&id);
            }
            Err(error) => self.w7.note = Some(error.to_string()),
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
        self.poll_external();
        if self.w7.external.busy() {
            ctx.request_repaint();
        }
    }

    /// Applies text size and row density as the engine reports them (rule C5). Text size is the
    /// egui zoom factor, set when the saved value changes (Small 0.92, Large 1.15, the mock's
    /// `html[data-text]` rules); density is read by every table through `table::row_height`.
    fn apply_display_settings(&mut self, ctx: &Context) {
        let applied = self.api.applied_settings();
        if self.w7.applied_text != Some(applied.text_size) {
            self.w7.applied_text = Some(applied.text_size);
            ctx.set_zoom_factor(zoom_for(applied.text_size));
        }
        crate::screens::table::set_density(ctx, applied.density);
        // Wave 19, U19: the saved "Compact rows (28 px)" choice, read from the store like the others.
        let compact = self.api.settings_store().settings().compact_rows;
        crate::screens::table::set_dense(ctx, compact);
        // Reduce motion (Wave 18): the saved choice, resolved with what the platform reports.
        let motion = self.api.settings_store().settings().reduce_motion;
        self.shell
            .set_reduce_motion(motion.is_reduced(crate::skeleton::system_reduce_motion()));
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
            if self.api.set_protected(&id, true).is_ok() {
                self.protected.insert(id);
            }
        }
    }
}

/// The screen that lists what a source kind read.
fn nav_of(kind: SourceKind) -> NavItem {
    match kind {
        SourceKind::Pods | SourceKind::Logs => NavItem::Pods,
        SourceKind::Workload => NavItem::Deployments,
        SourceKind::Node => NavItem::Nodes,
        SourceKind::Events => NavItem::Events,
        SourceKind::HelmRelease | SourceKind::HelmChanges => NavItem::HelmReleases,
        SourceKind::NetworkPolicies => NavItem::NetworkPolicies,
        SourceKind::Topology => NavItem::Topology,
        SourceKind::Problems => NavItem::Problems,
        SourceKind::SecretKeys => NavItem::Secrets,
        SourceKind::ConfigKeys => NavItem::ConfigMaps,
    }
}

fn non_empty(text: &str) -> Option<String> {
    let t = text.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// The egui zoom factor for a text size: the mock's `html[data-text="small"] body{zoom:.92}` and
/// `html[data-text="large"] body{zoom:1.15}`.
pub(super) const fn zoom_for(size: TextSize) -> f32 {
    match size {
        TextSize::Small => 0.92,
        TextSize::Default => 1.0,
        TextSize::Large => 1.15,
    }
}
