//! The Settings screen (the mock's `SCREENS.settings`, Wave 7). Step 0 builds the shell and the
//! plan's panes as placeholders: the nav, each pane's rows with the values the store holds, and
//! the panes that are not built drawn disabled with the mock's words.
//!
//! The screen draws and reports ([`Change`], [`Action`]); the app writes the store and calls the
//! API. Nothing here derives a value (rule C5): every pressed button is the typed setting as the
//! store gave it, and every disabled one says why.

mod assistant_pane;

use super::assistant::{NoticeTone, notice};
use crate::theme::{self, Theme};
use egui::{Button, RichText, ScrollArea, Ui};
use lens_core::{
    AssistantStatus, Density, KeychainState, LockAfter, LockState, LogsToModel, ProviderKind,
    SettingValue, Settings, SettingsIssue, TextSize, Theme as ThemeChoice, WatchReconnect,
};

/// The panes, in the mock's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pane {
    Appearance,
    Clusters,
    Assistant,
    Mcp,
    Agent,
    Workspaces,
    Collections,
    Audit,
    Backup,
    Security,
    Updates,
}

impl Pane {
    /// Every pane, in nav order.
    pub(crate) const ALL: [Self; 11] = [
        Self::Appearance,
        Self::Clusters,
        Self::Assistant,
        Self::Mcp,
        Self::Agent,
        Self::Workspaces,
        Self::Collections,
        Self::Audit,
        Self::Backup,
        Self::Security,
        Self::Updates,
    ];

    /// The nav label and the pane's heading.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Clusters => "Clusters",
            Self::Assistant => "Assistant",
            Self::Mcp => "MCP server",
            Self::Agent => "Agent access",
            Self::Workspaces => "Workspaces",
            Self::Collections => "Collections",
            Self::Audit => "Audit",
            Self::Backup => "Backup",
            Self::Security => "Security",
            Self::Updates => "Updates",
        }
    }

    /// What a pane that is not built says (the mock's words), or `None` for a built one.
    fn later(self) -> Option<&'static str> {
        match self {
            Self::Appearance
            | Self::Clusters
            | Self::Assistant
            | Self::Agent
            | Self::Security
            | Self::Updates => None,
            Self::Mcp | Self::Workspaces | Self::Collections | Self::Audit | Self::Backup => {
                Some("It is built in a later wave.")
            }
        }
    }
}

/// A setting the user changed. The app writes it to the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Theme(ThemeChoice),
    TextSize(TextSize),
    Density(Density),
    WatchReconnect(WatchReconnect),
    LockAfter(LockAfter),
    Provider(ProviderKind),
    Logs(LogsToModel),
    LogsOnProtected(bool),
    Protected(String, bool),
}

/// Something the user asked of the API from Settings. Each is a user action (rule D6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// Write a setting.
    Set(Change),
    /// Write the endpoint text (on Enter or leaving the field).
    Endpoint(String),
    /// Write the model id.
    Model(String),
    /// Check the system keychain again.
    CheckKeychain,
    /// Save this key to the keychain. The text field is emptied at once.
    SaveKey(String),
    /// Remove the saved key.
    RemoveKey,
    /// "Load models": asks the provider for its model list.
    LoadModels,
    /// "Test connection".
    TestConnection,
    /// Lock now.
    Lock,
}

/// What the screen shows this frame, all from `lens-api`, owned so the app can build it before
/// the frame's borrows begin.
pub(crate) struct SettingsData {
    /// The settings as the store holds them.
    pub settings: Settings,
    /// What the store could not use.
    pub issues: Vec<SettingsIssue>,
    /// The assistant's setup state.
    pub status: AssistantStatus,
    /// The keychain.
    pub keychain: KeychainState,
    /// The lock.
    pub lock: LockState,
    /// The names of the listed contexts.
    pub contexts: Vec<String>,
    /// The last answer of Load models, Test connection or a failed save, in words.
    pub note: Option<String>,
}

impl SettingsData {
    /// The borrowed view of this data.
    pub(crate) fn view<'a>(&'a self, theme: &'a Theme) -> SettingsView<'a> {
        SettingsView {
            theme,
            settings: &self.settings,
            issues: &self.issues,
            status: &self.status,
            keychain: &self.keychain,
            lock: self.lock,
            contexts: &self.contexts,
            note: self.note.as_deref(),
        }
    }
}

/// What the screen shows this frame.
pub(crate) struct SettingsView<'a> {
    /// The active theme.
    pub theme: &'a Theme,
    /// The settings as the store holds them.
    pub settings: &'a Settings,
    /// What the store could not use.
    pub issues: &'a [SettingsIssue],
    /// The assistant's setup state.
    pub status: &'a AssistantStatus,
    /// The keychain.
    pub keychain: &'a KeychainState,
    /// The lock.
    pub lock: LockState,
    /// The names of the listed contexts.
    pub contexts: &'a [String],
    /// The last answer of Load models, Test connection or a failed save, in words.
    pub note: Option<&'a str>,
}

/// The open pane and the text being typed.
#[derive(Debug)]
pub(crate) struct SettingsScreen {
    pane: Pane,
    endpoint: Option<String>,
    key: String,
    model: Option<String>,
}

impl SettingsScreen {
    /// A screen on `pane`.
    pub(crate) fn new(pane: Pane) -> Self {
        Self {
            pane,
            endpoint: None,
            key: String::new(),
            model: None,
        }
    }

    /// The open pane.
    pub(crate) fn pane(&self) -> Pane {
        self.pane
    }

    /// Opens `pane`.
    pub(crate) fn set_pane(&mut self, pane: Pane) {
        self.pane = pane;
    }

    /// Draws the screen and returns what the user asked for.
    pub(crate) fn show(&mut self, ui: &mut Ui, view: &SettingsView<'_>) -> Vec<Action> {
        let mut actions = Vec::new();
        let p = &view.theme.palette;
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(24, 0))
            .show(ui, |ui| {
                ui.add_space(18.0);
                ui.label(
                    RichText::new("Settings")
                        .font(theme::semibold_font(20.0))
                        .color(p.ink),
                );
                ui.add_space(8.0);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(180.0);
                        for pane in Pane::ALL {
                            let selected = pane == self.pane;
                            if ui.selectable_label(selected, pane.title()).clicked() {
                                self.pane = pane;
                            }
                        }
                    });
                    ui.separator();
                    ScrollArea::vertical()
                        .id_salt("settings-body")
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(self.pane.title())
                                        .font(theme::semibold_font(16.0))
                                        .color(p.ink),
                                );
                                ui.add_space(6.0);
                                self.body(ui, view, &mut actions);
                            });
                        });
                });
            });
        actions
    }

    fn body(&mut self, ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
        for issue in view.issues {
            issue_notice(ui, view.theme, issue);
        }
        if let Some(why) = self.pane.later() {
            notice(
                ui,
                view.theme,
                NoticeTone::Info,
                "Not built yet",
                why,
                |_| {},
            );
            return;
        }
        match self.pane {
            Pane::Appearance => appearance(ui, view, actions),
            Pane::Clusters => clusters(ui, view, actions),
            Pane::Assistant => assistant_pane::show(self, ui, view, actions),
            Pane::Agent => agent(ui, view),
            Pane::Security => security(ui, view, actions),
            Pane::Updates => updates(ui, view),
            Pane::Mcp | Pane::Workspaces | Pane::Collections | Pane::Audit | Pane::Backup => {}
        }
    }
}

fn issue_notice(ui: &mut Ui, theme: &Theme, issue: &SettingsIssue) {
    let (title, body) = match issue {
        SettingsIssue::UnknownValue { key, value } => (
            format!("{key} is set to \"{value}\", which this build does not know"),
            "The default is used, and the file is left as it is.".to_owned(),
        ),
        SettingsIssue::Unreadable { reason } => (
            "settings.toml could not be read".to_owned(),
            format!("{reason} Defaults are used and the file is left alone."),
        ),
    };
    notice(ui, theme, NoticeTone::Warn, &title, &body, |_| {});
}

/// A row: the name and its hint on the left, the control on the right.
pub(super) fn row(
    ui: &mut Ui,
    theme: &Theme,
    name: &str,
    hint: &str,
    control: impl FnOnce(&mut Ui),
) {
    let p = &theme.palette;
    ui.add_space(6.0);
    ui.label(
        RichText::new(name)
            .font(theme::semibold_font(13.0))
            .color(p.ink),
    );
    if !hint.is_empty() {
        ui.label(RichText::new(hint).color(p.ink_3));
    }
    control(ui);
    ui.add_space(6.0);
    ui.separator();
}

/// A segmented choice (the mock's `.seg`). Returns the choice clicked. A choice in `off` is drawn
/// disabled with its reason.
pub(super) fn seg<T: SettingValue + PartialEq>(
    ui: &mut Ui,
    current: T,
    off: &[(T, &'static str)],
    enabled: bool,
) -> Option<T> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        for choice in T::ALL {
            let reason = off.iter().find(|(c, _)| c == choice).map(|(_, why)| *why);
            let on = *choice == current;
            let button = Button::new(choice.label()).selected(on);
            let response = ui.add_enabled(enabled && reason.is_none(), button);
            let response = match reason {
                Some(why) => response.on_disabled_hover_text(why),
                None => response,
            };
            if response.clicked() && !on {
                picked = Some(*choice);
            }
        }
    });
    picked
}

fn appearance(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let s = view.settings;
    row(
        ui,
        view.theme,
        "Theme",
        "Follows the system until you choose.",
        |ui| {
            let off = [(ThemeChoice::HighContrast, "It is built in a later wave.")];
            if let Some(v) = seg(ui, s.theme, &off, true) {
                actions.push(Action::Set(Change::Theme(v)));
            }
        },
    );
    row(
        ui,
        view.theme,
        "Text size",
        "Ctrl + and Ctrl - change it anywhere.",
        |ui| {
            if let Some(v) = seg(ui, s.text_size, &[], true) {
                actions.push(Action::Set(Change::TextSize(v)));
            }
        },
    );
    row(ui, view.theme, "Row density", "", |ui| {
        if let Some(v) = seg(ui, s.density, &[], true) {
            actions.push(Action::Set(Change::Density(v)));
        }
    });
}

fn clusters(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let s = view.settings;
    row(
        ui,
        view.theme,
        "Protected contexts",
        "Destructive actions there need the object's name typed to confirm.",
        |ui| {
            for name in view.contexts {
                let mut on = s.is_protected(name);
                if ui.checkbox(&mut on, name).changed() {
                    actions.push(Action::Set(Change::Protected(name.clone(), on)));
                }
            }
        },
    );
    row(
        ui,
        view.theme,
        "Watch reconnect",
        "After this long a dropped watch turns the view stale.",
        |ui| {
            if let Some(v) = seg(ui, s.watch_reconnect, &[], true) {
                actions.push(Action::Set(Change::WatchReconnect(v)));
            }
        },
    );
}

fn agent(ui: &mut Ui, view: &SettingsView<'_>) {
    let p = &view.theme.palette;
    ui.label(
        RichText::new(
            "These capabilities stop for your confirmation whenever an agent calls them. The list \
             comes from the backend's catalog.",
        )
        .color(p.ink_2),
    );
    let all = lens_api::capabilities();
    let stopping = all.iter().filter(|c| c.needs_confirmation()).count();
    ui.label(
        RichText::new(format!(
            "{stopping} of {} capabilities need confirmation.",
            all.len()
        ))
        .color(p.ink_3),
    );
}

fn security(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let s = view.settings;
    let unavailable = matches!(view.lock, LockState::Unavailable);
    row(
        ui,
        view.theme,
        "Secret values",
        "Hidden until revealed; never sent to the assistant.",
        |ui| {
            ui.add_enabled(
                false,
                Button::new("Reveal one key at a time").selected(true),
            );
            ui.add_enabled(false, Button::new("Reveal all keys"))
                .on_disabled_hover_text("It is built in a later wave.");
        },
    );
    row(
        ui,
        view.theme,
        "Lock now",
        "Hides this window until you sign in to your system again. Watches, forwards and terminals keep running, and your kubeconfig files are not protected.",
        |ui| {
            if ui
                .add_enabled(!unavailable, Button::new("Lock (Ctrl+L)"))
                .clicked()
            {
                actions.push(Action::Lock);
            }
            if unavailable {
                notice(
                    ui,
                    view.theme,
                    NoticeTone::Warn,
                    "No system sign-in is available",
                    "This system offers no sign-in the app can ask for, so the lock cannot be used. Lock now and the idle setting are disabled.",
                    |_| {},
                );
            }
        },
    );
    row(
        ui,
        view.theme,
        "Lock after idle",
        "No keyboard or pointer input in the window.",
        |ui| {
            if let Some(v) = seg(ui, s.lock_after, &[], !unavailable) {
                actions.push(Action::Set(Change::LockAfter(v)));
            }
        },
    );
}

fn updates(ui: &mut Ui, view: &SettingsView<'_>) {
    row(
        ui,
        view.theme,
        "Check for updates",
        "Only when you turn this on. Nothing else leaves your machine.",
        |ui| {
            ui.horizontal(|ui| {
                ui.add_enabled(false, Button::new("Off").selected(true));
                ui.add_enabled(false, Button::new("Weekly"))
                    .on_disabled_hover_text("Nothing is checked over the network by default.");
            });
        },
    );
}
