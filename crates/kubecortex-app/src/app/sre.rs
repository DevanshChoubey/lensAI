//! The SRE agent's side of the running app (Wave 34): the view the screen draws, the sidebar's
//! count and amber marker, and what the screen's buttons do. Every figure is `kubecortex-api`'s
//! (`Api::sre_*`); the `sre_*` getters are in-memory reads under a lock, so nothing here waits on
//! the network (rule D1).

use crate::app::{App, Mode, Running};
use crate::screens::sre::{SreAction, SreView, words};
use crate::shell::chrome::NavCount;
use crate::shell::{NavItem, Screen};
use kubecortex_core::QueryResult;
use kubecortex_core::sre::IssueId;
use std::collections::BTreeMap;

// The issue pane's actions and runs (slice B).
#[path = "sre_issue.rs"]
pub(super) mod issue;

// Settings > SRE agent (slice C).
#[path = "sre_settings.rs"]
pub(super) mod settings;

impl Running {
    /// Once a frame, after the keys: carries out what the screen asked for last frame, then hands
    /// it this frame's view while it is on show.
    pub(in crate::app) fn sre_step(&mut self, ctx: &egui::Context) {
        let actions = self.screens.take_sre_actions();
        if !actions.is_empty() {
            ctx.request_repaint();
        }
        for action in actions {
            self.sre_action(action);
        }
        self.sre_poll(ctx);
        self.sre_settings_poll(ctx);
        self.problem_issues(ctx);
        let view = if self.shell.current().screen() == Screen::SreAgent {
            let issues = self.api.sre_issues();
            let open = self
                .screens
                .sre_open_issue()
                .and_then(|id| issues.iter().find(|i| i.id == id).cloned())
                .map(|issue| self.sre_extra(&issue));
            Some(SreView {
                status: self.api.sre_status(),
                triage: self.api.sre_triage_status(),
                issues,
                open,
            })
        } else {
            None
        };
        self.screens.set_sre_view(view);
    }

    fn sre_action(&mut self, action: SreAction) {
        match action {
            SreAction::Pause => self.api.sre_pause(),
            SreAction::Resume => self.api.sre_resume(),
            // An issue gone since the click has nothing to mark.
            SreAction::Seen(id) => {
                let _gone = self.api.sre_mark_seen(&id);
            }
            SreAction::Send(id) => self.sre_send(&id),
            SreAction::Dismiss(id, reason) => self.sre_dismiss(&id, reason),
            SreAction::Snooze(id, how_long) => self.sre_snooze(&id, how_long),
            SreAction::Mute(id) => self.sre_mute(&id),
            SreAction::TriageNow(id) => self.sre_run(&id, None),
            SreAction::Ask(id, question) => self.sre_run(&id, Some(question)),
            SreAction::Stop(id) => self.api.sre_cancel_triage(Some(&id)),
            SreAction::OpenSettings => self.open_sre_settings(),
        }
    }

    /// Opens an issue as the SRE agent's page from anywhere in the app ("Open issue"): the screen
    /// is selected, the issue expanded, and it no longer counts as new.
    pub(in crate::app) fn open_sre_issue(&mut self, id: &IssueId) {
        self.go(NavItem::SreAgent);
        self.screens.open_sre_issue(id);
        if self.api.sre_issue(id).is_some_and(|i| i.is_new()) {
            let _gone = self.api.sre_mark_seen(id);
        }
    }

    /// Tells the Problems rows which of their objects an open SRE issue cites (the engine's
    /// `sre_issue_for`), so only those rows draw "Open issue". Nothing while Problems is not on
    /// show.
    fn problem_issues(&self, ctx: &egui::Context) {
        let mut issues = BTreeMap::new();
        if self.shell.current().screen() == Screen::Problems
            && let Some((_, Some(QueryResult::Value(snapshot)))) = &self.problem_view.view
        {
            let view = &snapshot.value;
            for object in view
                .causes
                .iter()
                .flat_map(|c| c.members.iter())
                .filter_map(|m| view.object(*m))
            {
                if !issues.contains_key(object)
                    && let Some(id) = self.api.sre_issue_for(object)
                {
                    issues.insert(object.clone(), id);
                }
            }
        }
        crate::screens::set_problem_issues(ctx, issues);
    }

    /// The sidebar entry's count: the engine's number of issues that need attention (0 while the
    /// agent is off, which draws nothing), and the amber reason when it is paused or triage cannot
    /// run (rule C5: the shell counts nothing).
    pub(in crate::app) fn sre_nav_count(&self) -> NavCount {
        let bad = self.api.sre_needs_attention();
        let status = self.api.sre_status();
        let triage = self.api.sre_triage_status();
        NavCount {
            total: None,
            bad,
            total_of: String::new(),
            bad_of: words::attention_of(bad).to_owned(),
            warn: words::warn(&status, &triage, self.zone),
        }
    }
}

impl App {
    /// "Open issue": shows the SRE agent's issue `id` as the page, wherever the app is (a Problems
    /// row's "Open issue" calls it; the Home card will, once Home exists, `docs/plans/wave-34.md`).
    /// Esc goes back to the list with the issue in the pane, then closes the pane.
    pub fn open_sre_issue(&mut self, id: &IssueId) {
        match &mut self.mode {
            Mode::Running(running) => running.open_sre_issue(id),
            Mode::Unavailable(_) => {}
        }
    }
}

/// The SRE agent's engine fed from outside, for the screenshots: a scripted pass and a scripted
/// book stand in for the collector that is not built yet (`docs/plans/wave-34.md`).
#[cfg(any(test, feature = "demo"))]
impl App {
    /// Records `detection` for `run` as the collector will (`Api::sre_record_pass`): the status
    /// line then says Running and shows that pass's coverage. The run's findings go through the
    /// book's lifecycle, so a render records its passes before [`Self::with_sre_book`]. Demo and
    /// renders only.
    #[must_use]
    pub fn with_sre_pass(
        self,
        run: &kubecortex_api::sre::Run,
        detection: &kubecortex_api::sre::Detection,
    ) -> Self {
        if let Mode::Running(running) = &self.mode {
            let _report = running.api.sre_record_pass(run, detection);
        }
        self
    }

    /// Replaces the SRE agent's issues with `book` (a scripted one, fictional data). Demo and
    /// renders only.
    #[must_use]
    pub fn with_sre_book(self, book: kubecortex_api::sre::IssueBook) -> Self {
        if let Mode::Running(running) = &self.mode {
            running.api.with_sre_issues(|b| *b = book);
        }
        self
    }
}

#[cfg(test)]
#[path = "tests_w34_sre.rs"]
mod tests;

#[cfg(test)]
#[path = "tests_w34_issue.rs"]
mod tests_issue;

#[cfg(test)]
#[path = "tests_w34_settings.rs"]
mod tests_settings;

#[cfg(test)]
#[path = "tests_w34_problems.rs"]
mod tests_problems;
