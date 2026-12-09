//! The SRE agent screen (Wave 34, `Screen::SreAgent`): the agent's status, the issues it found
//! grouped by the triage command's verdict, and one issue in the right pane or as the page.
//!
//! It draws across contexts, with or without one open: the agent watches the contexts the user
//! chose. Its data is a [`SreView`] the app builds from `kubecortex-api` each frame; what the user
//! asks for comes back as [`SreAction`]s, which the app carries out (rule D1: the screen calls
//! nothing). Every figure is the engine's or a count of the rows drawn (rule C5).
//!
//! provenance: derived: `design/mock/index.html` lines 2527-2765 (`sreStatusLine`,
//! `sreTriageLine`, `sreHeader`, `sreRow`, `SCREENS.sre`), `design/mock/NOTES.md` "SRE agent
//! (2026-12-09)" and `docs/plans/wave-34.md`.

mod dialogs;
mod draw;
#[cfg(test)]
pub(crate) mod fixture;
mod issue;
mod issue_actions;
mod issue_sections;
pub(crate) mod issue_words;
mod list;
pub(crate) mod model;
pub(crate) mod words;

use super::Screens;
use super::side_pane::Pane;
use crate::keymap::Action as Key;
use kubecortex_api::SreAgentStatus;
use kubecortex_api::sre::triage::service::StatusReport;
use kubecortex_core::sre::{Issue, IssueId, MuteRule, SnoozeFor};

/// What the SRE agent screen shows this frame, read from `kubecortex-api` by the app.
#[derive(Debug, Clone)]
pub(crate) struct SreView {
    /// On, paused or off; watched contexts; last pass and coverage; store notes.
    pub(crate) status: SreAgentStatus,
    /// Whether triage can run, and the last triage.
    pub(crate) triage: StatusReport,
    /// Every issue, open or not (`Api::sre_issues`).
    pub(crate) issues: Vec<Issue>,
    /// What the open issue's pane needs beyond the issue, when one is open.
    pub(crate) open: Option<IssueExtra>,
}

/// What the app reads for the open issue (slice B): the brief, the mute rule, the MCP server's
/// state, the lookback figure, the triage run and the last compact note.
#[derive(Debug, Clone)]
pub(crate) struct IssueExtra {
    /// The issue these belong to.
    pub(crate) id: IssueId,
    /// The masked brief and how many lines were withheld (`Api::sre_triage_brief`), or why not.
    pub(crate) brief: Result<(String, usize), String>,
    /// The rule Mute this kind here would add (`Api::sre_mute_rule`), or why there is none.
    pub(crate) mute: Result<MuteRule, String>,
    /// Whether the MCP server is listening (`Api::mcp_indicator`).
    pub(crate) mcp_listening: bool,
    /// Whether the issue's context is exposed over MCP (`Api::mcp_exposed`).
    pub(crate) exposed: bool,
    /// The engine's "What changed before looks back" figure (`Api::sre_thresholds`).
    pub(crate) lookback: Option<String>,
    /// The triage or Explain more run going on now, on any issue.
    pub(crate) job: Option<JobLook>,
    /// The last compact line for this issue: a typed error or a queued triage.
    pub(crate) note: Option<Note>,
}

/// A triage command run the app is waiting on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JobLook {
    /// The issue it runs on.
    pub(crate) issue: IssueId,
    /// The question, for Explain more; `None` for Triage now.
    pub(crate) question: Option<String>,
    /// The command's name when it started.
    pub(crate) command: Option<String>,
    /// Seconds since it started, by the injected clock.
    pub(crate) secs: u64,
}

/// One compact line under a section (never a banner).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Note {
    /// Under Explain more (true) or Why it matters (false).
    pub(crate) ask: bool,
    /// The words.
    pub(crate) text: String,
}

/// What the screen asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SreAction {
    /// Pause the agent (`Api::sre_pause`).
    Pause,
    /// Resume it (`Api::sre_resume`).
    Resume,
    /// The user opened this issue, which was new: "new" goes away (`Api::sre_mark_seen`).
    Seen(IssueId),
    /// Send to AI, or Send again (`Api::sre_send`; the MCP server starts first when it is off).
    Send(IssueId),
    /// Dismiss, with the reason typed (`Api::sre_dismiss`).
    Dismiss(IssueId, Option<String>),
    /// Snooze (`Api::sre_snooze`).
    Snooze(IssueId, SnoozeFor),
    /// Mute this kind here (`Api::sre_mute_rule`, then `Api::sre_mute`).
    Mute(IssueId),
    /// Triage now (`Api::sre_triage_now`).
    TriageNow(IssueId),
    /// Explain more: ask the triage command (`Api::sre_explain`).
    Ask(IssueId, String),
    /// Stop the run on the issue (`Api::sre_cancel_triage`).
    Stop(IssueId),
    /// Open Settings > SRE agent.
    OpenSettings,
}

/// The dialogs of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    /// "Why not 24": the detectors that did not run, and where.
    Coverage,
    /// The triage line's Details.
    Triage,
    /// Dismiss the open issue, with a reason.
    Dismiss,
    /// Mute this kind here, for the open issue.
    Mute,
}

/// The list keys taken since the last frame.
#[derive(Debug, Clone, Copy, Default)]
struct Keys {
    step: i32,
    open: bool,
    close: bool,
}

/// What the screen keeps between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    view: Option<SreView>,
    pane: Pane<IssueId>,
    filters: model::Filters,
    keys: Keys,
    dialog: Option<Dialog>,
    /// The issue whose opening was last reported, so it is reported once.
    reported: Option<IssueId>,
    actions: Vec<SreAction>,
    /// The Explain more question being typed.
    question: String,
    /// The Dismiss dialog's reason being typed.
    reason: String,
}

impl State {
    fn key(&mut self, key: Key) {
        match key {
            Key::Up => self.keys.step -= 1,
            Key::Down => self.keys.step += 1,
            Key::Open => self.keys.open = true,
            Key::CloseDetail | Key::Back | Key::Close => self.keys.close = true,
            Key::OpenPalette
            | Key::OpenKeymap
            | Key::ToggleTheme
            | Key::SwitchContext(_)
            | Key::Go(_)
            | Key::FocusFilter
            | Key::OpenLogs
            | Key::ShowYaml
            | Key::DeleteSelected
            | Key::EditYaml
            | Key::ToggleDock
            | Key::CloseEditor
            | Key::OpenShell
            | Key::DryRun
            | Key::ApplyEdit
            | Key::Lock
            | Key::OpenSettings
            | Key::Ux(_) => {}
        }
    }

    /// Reports the issue the pane shows, once, when it is new (marking an issue seen writes the
    /// agent's store, so it is never asked for each frame).
    fn report_opened(&mut self) {
        let open = self.pane.key().cloned();
        if open == self.reported {
            return;
        }
        self.question.clear();
        if let Some(id) = &open {
            let new = self
                .view
                .as_ref()
                .and_then(|v| v.issues.iter().find(|i| &i.id == id))
                .is_some_and(Issue::is_new);
            if new {
                self.actions.push(SreAction::Seen(id.clone()));
            }
        }
        self.reported = open;
    }
}

impl Screens {
    /// Hands the screen this frame's view (`None` when it is not on show).
    pub(crate) fn set_sre_view(&mut self, view: Option<SreView>) {
        self.sre.view = view;
    }

    /// What the screen asked for since the last call.
    pub(crate) fn take_sre_actions(&mut self) -> Vec<SreAction> {
        std::mem::take(&mut self.sre.actions)
    }

    /// Whether an issue is the whole page (the hint bar then offers "Back to issues").
    pub(crate) fn sre_expanded(&self) -> bool {
        self.sre.pane.is_expanded()
    }

    /// The issue in the pane or on the page, if one is open.
    pub(crate) fn sre_open_issue(&self) -> Option<IssueId> {
        self.sre.pane.key().cloned()
    }

    /// Whether one of the screen's dialogs is open.
    pub(crate) fn sre_modal_open(&self) -> bool {
        self.sre.dialog.is_some()
    }

    /// Opens `id` as the page, on the Open tab with filters that show it. Esc goes back to the
    /// list with the issue in the pane, then closes the pane (the mock's Escape handler).
    pub(crate) fn open_sre_issue(&mut self, id: &IssueId) {
        self.sre.filters = model::Filters::default();
        self.sre.pane.expand(id.clone());
    }

    /// A key of [`crate::keymap::Scope::Sre`].
    pub(crate) fn sre_key(&mut self, key: Key) {
        self.sre.key(key);
    }

    /// Draws the SRE agent screen.
    pub(crate) fn show_sre(&mut self, ui: &mut egui::Ui, ctx: &mut crate::shell::ContentCtx<'_>) {
        list::show(ui, ctx, &mut self.sre);
        self.sre.report_opened();
    }
}
