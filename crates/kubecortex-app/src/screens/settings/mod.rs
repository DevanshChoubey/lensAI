//! The Settings screen (the mock's `SCREENS.settings`, Wave 7): the nav and one pane at a time.
//!
//! The screen draws and reports ([`Change`], [`Action`]); the app writes the store and calls the
//! API. Nothing here derives a value (rule C5): every pressed button is the typed setting as the
//! store gave it, and every control that cannot do what its name says is drawn disabled with the
//! reason (a setting the app saves but does not apply is such a control).

pub(crate) mod ai;
mod cli_pane;
pub(crate) mod connect;
mod context_external;
mod context_pane;
mod cost_card;
mod history_row;
mod later;
mod mcp_connect;
mod mcp_pane;
mod mcp_tabs;
mod mcp_tokens;
mod panes;
mod production;
pub(crate) mod sre_pane;
mod sre_triage;
pub(crate) mod sre_words;
mod web_panes;
pub(crate) mod widgets;

pub(crate) use context_external::TestState;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_context;
#[cfg(test)]
mod tests_external;
#[cfg(test)]
mod tests_history;
#[cfg(test)]
mod tests_w19;
#[cfg(test)]
mod tests_web;

use super::notice::{NoticeTone, notice};
use crate::shell::ClockZone;
use crate::theme::{self, Theme};
pub(crate) use context_pane::ContextMetrics;
use egui::{Rect, RichText, ScrollArea, Stroke, Ui, pos2, vec2};
pub(crate) use history_row::ContextHistory;
use kubecortex_core::{
    ContextId, Density, LockAfter, LockState, MetricsSource, PrometheusCandidate, ReduceMotion,
    Settings, SettingsIssue, TextSize, Theme as ThemeChoice,
};

/// The panes, in the mock's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pane {
    Appearance,
    Clusters,
    Context,
    GitHosts,
    SreAgent,
    Mcp,
    Cli,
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
    pub(crate) const ALL: [Self; 14] = [
        Self::Appearance,
        Self::Clusters,
        Self::Context,
        Self::GitHosts,
        Self::SreAgent,
        Self::Mcp,
        Self::Cli,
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
            Self::Context => "This context",
            Self::GitHosts => "Git hosts",
            Self::SreAgent => "SRE agent",
            Self::Mcp => "MCP server",
            Self::Cli => "CLI tools",
            Self::Agent => "Agent access",
            Self::Workspaces => "Workspaces",
            Self::Collections => "Collections",
            Self::Audit => "Audit",
            Self::Backup => "Backup",
            Self::Security => "Security",
            Self::Updates => "Updates",
        }
    }

    /// The nav icon (the mock's `ic(...)` names, as Phosphor glyphs).
    fn icon(self) -> &'static str {
        use egui_phosphor::regular as ph;
        match self {
            Self::Appearance => ph::CIRCLE_HALF,
            Self::Clusters => ph::HARD_DRIVES,
            Self::Context => ph::SLIDERS_HORIZONTAL,
            Self::GitHosts => ph::GIT_PULL_REQUEST,
            Self::SreAgent => ph::PULSE,
            Self::Mcp => ph::PLUGS_CONNECTED,
            Self::Cli => ph::TERMINAL,
            Self::Agent => ph::SPARKLE,
            Self::Workspaces => ph::BRIEFCASE,
            Self::Collections => ph::FOLDERS,
            Self::Audit => ph::LIST_BULLETS,
            Self::Backup => ph::DOWNLOAD_SIMPLE,
            Self::Security => ph::SHIELD_CHECK,
            Self::Updates => ph::ARROWS_CLOCKWISE,
        }
    }

    /// Whether the pane is not built (drawn disabled, with the mock's words).
    fn is_later(self) -> bool {
        match self {
            Self::Appearance
            | Self::Clusters
            | Self::Context
            | Self::GitHosts
            | Self::SreAgent
            | Self::Mcp
            | Self::Cli
            | Self::Agent
            | Self::Security
            | Self::Updates => false,
            Self::Workspaces | Self::Collections | Self::Audit | Self::Backup => true,
        }
    }
}

/// A setting the user changed. The app writes it to the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Theme(ThemeChoice),
    TextSize(TextSize),
    Density(Density),
    /// "Compact rows (28 px)" (Wave 19, U19).
    CompactRows(bool),
    /// Reduce motion (Wave 18): Follow system, Reduce or Full motion.
    ReduceMotion(ReduceMotion),
    LockAfter(LockAfter),
    /// Mark a context protected (production). There is no change that clears it: that is
    /// [`Action::TurnOffProduction`], with the name typed (rule A11).
    Protect(String),
}

/// Something the user asked of the API from Settings. Each is a user action (rule D6).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Write a setting.
    Set(Change),
    /// Lock now.
    Lock,
    /// Off or Weekly, chosen in Updates (a standing choice: rule F6). Weekly asks the feed now.
    UpdateChoose(kubecortex_core::UpdateCheck),
    /// Connect on Git hosts: the token as typed.
    GitHostConnect(kubecortex_api::ExternalSecret),
    /// Remove on Git hosts.
    GitHostRemove,
    /// Turn production off for `context`, with the text the user typed as its name (rule A11).
    /// The API compares it with the name and records the change.
    TurnOffProduction {
        /// The context.
        context: String,
        /// What the user typed.
        typed: String,
    },
    /// "Check now" / "Check again" on a context's metrics source.
    MetricsCheck(ContextId),
    /// "Check" on a context's cost source (Wave 40).
    CostCheck(ContextId),
    /// The metrics source mode chosen for a context (Auto, Off, or back to Auto from a Service).
    MetricsSource(ContextId, MetricsSource),
    /// The user confirmed a found Prometheus Service for a context.
    MetricsUse(ContextId, PrometheusCandidate),
    /// "Use port-forward instead" for a context's metrics source.
    MetricsPortForward(ContextId),
    /// "Try the API server proxy again" for a context's metrics source.
    MetricsProxy(ContextId),
    /// The External URL Test button (Wave 36): `external` as typed, with the secret typed for it
    /// (the keychain's when none).
    ExternalTest {
        /// The context.
        context: ContextId,
        /// The address and sign-in as typed.
        external: kubecortex_core::ExternalPrometheus,
        /// The secret typed for this sign-in, if any.
        secret: Option<kubecortex_api::ExternalSecret>,
    },
    /// The External URL Save button: the secret first (when typed), then the setting.
    ExternalSave {
        /// The context.
        context: ContextId,
        /// The address and sign-in as typed.
        external: kubecortex_core::ExternalPrometheus,
        /// The secret typed for this sign-in, if any.
        secret: Option<kubecortex_api::ExternalSecret>,
    },
    /// Asks the keychain whether the secret of `auth` is saved for `context`.
    ExternalSecretSaved {
        /// The context.
        context: ContextId,
        /// The sign-in the secret belongs to.
        auth: kubecortex_core::ExternalAuth,
    },
    /// An action of the AI tools panes (MCP server, CLI tools).
    Ai(ai::AiAction),
    /// An action of Settings > SRE agent.
    Sre(sre_pane::SreSet),
    /// Clear history for a context, after its confirmation (Wave 40).
    ClearHistory(ContextId),
}

/// What the screen shows this frame, all from `kubecortex-api`, owned so the app can build it before
/// the frame's borrows begin.
pub(crate) struct SettingsData {
    /// The settings as the store holds them.
    pub settings: Settings,
    /// What the store could not use.
    pub issues: Vec<SettingsIssue>,
    /// The lock.
    pub lock: LockState,
    /// The names of the listed contexts.
    pub contexts: Vec<String>,
    /// The last answer of a failed save, in words.
    pub note: Option<String>,
    /// Each listed context's metrics source (Settings > Context).
    pub metrics: Vec<ContextMetrics>,
    /// Each context's cost source as last asked (Settings > Context, Wave 40).
    pub cost: Vec<(ContextId, kubecortex_api::CostSourceView)>,
    /// The zone times are shown in.
    pub zone: ClockZone,
    /// The AI tools panes' data (MCP server, CLI tools).
    pub ai: Option<ai::AiData>,
    /// Settings > SRE agent's data.
    pub sre: Option<sre_pane::SreData>,
    /// Each listed context's saved history (Settings > Context).
    pub history: Vec<ContextHistory>,
}

impl SettingsData {
    /// The borrowed view of this data.
    pub(crate) fn view<'a>(&'a self, theme: &'a Theme) -> SettingsView<'a> {
        SettingsView {
            theme,
            settings: &self.settings,
            issues: &self.issues,
            lock: self.lock,
            contexts: &self.contexts,
            note: self.note.as_deref(),
            metrics: &self.metrics,
            cost: &self.cost,
            zone: self.zone,
            ai: self.ai.as_ref(),
            sre: self.sre.as_ref(),
            history: &self.history,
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
    /// The lock.
    pub lock: LockState,
    /// The names of the listed contexts.
    pub contexts: &'a [String],
    /// The last answer of a failed save, in words.
    pub note: Option<&'a str>,
    /// Each listed context's metrics source (Settings > Context).
    pub metrics: &'a [ContextMetrics],
    /// Each context's cost source as last asked (Wave 40).
    pub cost: &'a [(ContextId, kubecortex_api::CostSourceView)],
    /// The zone times are shown in.
    pub zone: ClockZone,
    /// The AI tools panes' data.
    pub ai: Option<&'a ai::AiData>,
    /// Settings > SRE agent's data.
    pub sre: Option<&'a sre_pane::SreData>,
    /// Each listed context's saved history (Settings > Context).
    pub history: &'a [ContextHistory],
}

/// The open pane and the text being typed.
#[derive(Debug)]
pub(crate) struct SettingsScreen {
    pane: Pane,
    turning_off: Option<production::TurnOff>,
    /// The context whose Clear history confirmation is open.
    clearing: Option<String>,
    /// The context Settings > Context shows (the first listed when `None`).
    context: Option<String>,
    /// The candidate ticked in the "Pick one" list, by index; none until the user picks.
    picking: Option<usize>,
    /// Whether the candidate list is open from a Choose button.
    choosing: bool,
    /// The open tab of the MCP server pane.
    mcp_tab: ai::McpTab,
    /// Whether the MCP Tools tab shows the propose tools (else the read tools).
    mcp_propose_tools: bool,
    /// The CLI tools pane's add or edit form, while open.
    cli_form: Option<cli_pane::CliForm>,
    /// The protected context the MCP Contexts tab asks about exposing, while the question is open.
    mcp_expose_ask: Option<ContextId>,
    /// The tool the CLI tools pane asks about removing, by index, while the question is open.
    cli_remove: Option<usize>,
    /// Whether Detect was pressed with no tools to look for (it then says so).
    cli_detect_asked: bool,
    /// The MCP server pane's "Add a client" form, while open: the name typed so far.
    mcp_add: Option<mcp_tokens::AddForm>,
    /// The client whose token the Revoke dialog asks about, while it is open.
    mcp_revoke: Option<kubecortex_core::McpClientId>,
    /// The External URL forms of Settings > Context, by context (Wave 36).
    external: context_external::Forms,
    /// The Updates and Git hosts forms (Wave 36).
    web: web_panes::WebForms,
    /// The tool the Connect tab shows (Wave 34).
    connect_tool: connect::ConnectTool,
    /// The SRE agent pane's text fields while edited.
    sre_form: sre_pane::SreForm,
}

impl SettingsScreen {
    /// The External URL forms: the app puts a Test answer or a keychain answer into them.
    pub(crate) fn external(&mut self) -> &mut context_external::Forms {
        &mut self.external
    }

    /// The Updates and Git hosts forms: the app puts the answers into them.
    pub(crate) fn web(&mut self) -> &mut web_panes::WebForms {
        &mut self.web
    }

    /// A screen on `pane`.
    pub(crate) fn new(pane: Pane) -> Self {
        Self {
            pane,
            turning_off: None,
            clearing: None,
            context: None,
            picking: None,
            choosing: false,
            mcp_tab: ai::McpTab::Server,
            mcp_propose_tools: false,
            cli_form: None,
            mcp_expose_ask: None,
            cli_remove: None,
            cli_detect_asked: false,
            mcp_add: None,
            mcp_revoke: None,
            external: context_external::Forms::default(),
            web: web_panes::WebForms::default(),
            connect_tool: connect::ConnectTool::default(),
            sre_form: sre_pane::SreForm::default(),
        }
    }

    /// Settings > MCP server on the Connect your AI tool tab (the SRE agent pane's link).
    pub(crate) fn open_connect(&mut self) {
        self.pane = Pane::Mcp;
        self.mcp_tab = ai::McpTab::Connect;
    }

    /// Opens the CLI tools pane with the add form open ("Add a CLI tool" from a handoff).
    pub(crate) fn add_cli_tool(&mut self) {
        self.pane = Pane::Cli;
        self.cli_form = Some(cli_pane::CliForm::new_tool());
    }

    /// The open pane.
    pub(crate) fn pane(&self) -> Pane {
        self.pane
    }

    /// Opens `pane`.
    pub(crate) fn set_pane(&mut self, pane: Pane) {
        self.pane = pane;
    }

    /// Shows `context` in Settings > Context; a pick in progress is dropped.
    pub(crate) fn select_context(&mut self, context: &str) {
        if self.context.as_deref() != Some(context) {
            self.context = Some(context.to_owned());
            self.picking = None;
            self.choosing = false;
        }
    }

    /// Draws the screen and returns what the user asked for.
    pub(crate) fn show(&mut self, ui: &mut Ui, view: &SettingsView<'_>) -> Vec<Action> {
        let mut actions = Vec::new();
        let p = &view.theme.palette;
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            ui.label(
                RichText::new("Settings")
                    .font(theme::semibold_font(20.0))
                    .color(p.ink),
            );
        });
        ui.add_space(8.0);
        let rect = ui.available_rect_before_wrap();
        let nav = Rect::from_min_size(rect.min, vec2(210.0, rect.height()));
        let body = Rect::from_min_max(pos2(nav.max.x, rect.min.y), rect.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(nav), |ui| {
            self.nav(ui, view, nav);
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ScrollArea::vertical()
                .id_salt("settings-body")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(28, 22))
                        .show(ui, |ui| {
                            ui.set_max_width(764.0);
                            ui.label(
                                RichText::new(self.pane.title())
                                    .font(theme::semibold_font(14.0))
                                    .color(p.ink),
                            );
                            ui.add_space(4.0);
                            self.body(ui, view, &mut actions);
                        });
                });
        });
        actions
    }

    /// The pane list (`.set-nav`): 210 wide, a line on its right.
    fn nav(&mut self, ui: &mut Ui, view: &SettingsView<'_>, area: Rect) {
        let p = &view.theme.palette;
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(10, 14))
            .show(ui, |ui| {
                ui.set_width(189.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                for pane in Pane::ALL {
                    // The mock's `.set-grp` headings.
                    match pane {
                        Pane::SreAgent => widgets::nav_group(ui, view.theme, "AI tools"),
                        Pane::Workspaces => widgets::nav_group(ui, view.theme, "App"),
                        Pane::Appearance
                        | Pane::Clusters
                        | Pane::Context
                        | Pane::GitHosts
                        | Pane::Mcp
                        | Pane::Cli
                        | Pane::Agent
                        | Pane::Collections
                        | Pane::Audit
                        | Pane::Backup
                        | Pane::Security
                        | Pane::Updates => {}
                    }
                    let current = pane == self.pane;
                    if widgets::nav_item(ui, view.theme, pane.icon(), pane.title(), current) {
                        self.pane = pane;
                    }
                }
            });
        ui.painter().vline(
            area.right(),
            area.top()..=area.bottom(),
            Stroke::new(1.0, p.line),
        );
    }

    fn body(&mut self, ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
        for issue in view.issues {
            issue_notice(ui, view.theme, issue);
        }
        if self.pane != Pane::Mcp {
            // Leaving the MCP server pane closes its form and its Revoke dialog.
            self.mcp_add = None;
            self.mcp_revoke = None;
        }
        if self.pane != Pane::SreAgent {
            // Leaving the SRE agent pane drops what was typed and not saved.
            self.sre_form = sre_pane::SreForm::default();
        }
        if self.pane.is_later() {
            later::show(self.pane, ui, view.theme);
            return;
        }
        match self.pane {
            Pane::Appearance => panes::appearance(ui, view, actions),
            Pane::Clusters => {
                production::show(self, ui, view, actions);
            }
            Pane::Context => context_pane::show(self, ui, view, actions),
            Pane::Agent => panes::agent(ui, view),
            Pane::Security => panes::security(ui, view, actions),
            Pane::Updates => web_panes::updates(ui, view, &self.web, actions),
            Pane::GitHosts => web_panes::git_hosts(ui, view, &mut self.web, actions),
            Pane::Mcp => {
                let mut asked = Vec::new();
                mcp_pane::show(self, ui, view, &mut asked);
                actions.extend(asked.into_iter().map(Action::Ai));
            }
            Pane::Cli => {
                let mut asked = Vec::new();
                cli_pane::show(self, ui, view, &mut asked);
                actions.extend(asked.into_iter().map(Action::Ai));
            }
            Pane::SreAgent => {
                let mut asked = Vec::new();
                sre_pane::show(self, ui, view, &mut asked);
                actions.extend(asked.into_iter().map(Action::Sre));
            }
            Pane::Workspaces | Pane::Collections | Pane::Audit | Pane::Backup => {}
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
