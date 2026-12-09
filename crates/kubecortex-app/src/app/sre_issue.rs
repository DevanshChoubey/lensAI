//! The issue pane's side of the running app (Wave 34, slice B): what the app reads for the open
//! issue, the issue actions, and the one triage or Explain more run it waits on, polled each frame
//! (rule D1: the run is a ticket on the background runtime).
//!
//! Send, Dismiss, Snooze and Mute call the `Api` on the UI thread: they change the in-memory book
//! and, when the agent keeps a store (`Services::sre_dir`), write its two small JSON files, as
//! slice A's Pause, Resume and mark-seen do. `Api` is not shareable across threads from here, so
//! moving those writes off the UI thread is an `Api` change, not made in this slice.

use crate::app::Running;
use crate::screens::sre::{IssueExtra, JobLook, Note};
use crate::shell::format_hms;
use kubecortex_api::sre::TriageError;
use kubecortex_api::sre::triage::service::TriageReport;
use kubecortex_api::{Ticket, TicketPoll};
use kubecortex_core::McpIndicator;
use kubecortex_core::sre::{ExplainAnswer, Issue, IssueId, SnoozeFor};
use std::time::{Duration, SystemTime};

/// The engine's threshold row that says how far What changed before looks back.
const LOOKBACK_ROW: &str = "What changed before looks back";

/// The masked brief and its withheld-line count, or why there is none.
type BriefText = Result<(String, usize), String>;

/// What the app keeps for the issue pane between frames.
#[derive(Default)]
pub(in crate::app) struct SreJobs {
    /// The run going on: one at a time, as the engine's gate runs them.
    job: Option<Job>,
    /// The last compact line, and the issue it is about.
    note: Option<(IssueId, Note)>,
    /// The brief last built, and the issue as it was then.
    brief: Option<(Issue, BriefText)>,
}

struct Job {
    issue: IssueId,
    question: Option<String>,
    command: Option<String>,
    started: SystemTime,
    ticket: JobTicket,
}

enum JobTicket {
    Triage(Ticket<Result<TriageReport, TriageError>>),
    Ask(Ticket<Result<ExplainAnswer, TriageError>>),
}

/// What a finished run left: a compact line for its section, or a toast.
enum Ended {
    Note(Note),
    Toast(String),
    Quiet,
}

impl Running {
    /// What the pane needs for `issue` beyond the issue itself.
    pub(super) fn sre_extra(&mut self, issue: &Issue) -> IssueExtra {
        let now = self.clock.now();
        let fresh = self
            .w5
            .sre
            .brief
            .as_ref()
            .is_some_and(|(seen, _)| seen == issue);
        if !fresh {
            let brief = self
                .api
                .sre_triage_brief(&issue.id)
                .map(|b| (b.text, b.withheld))
                .map_err(|e| e.to_string());
            self.w5.sre.brief = Some((issue.clone(), brief));
        }
        let brief = self
            .w5
            .sre
            .brief
            .as_ref()
            .map_or_else(|| Err(String::new()), |(_, b)| b.clone());
        let jobs = &self.w5.sre;
        IssueExtra {
            id: issue.id.clone(),
            brief,
            mute: self.api.sre_mute_rule(&issue.id).map_err(|e| e.to_string()),
            mcp_listening: matches!(self.api.mcp_indicator(), McpIndicator::Listening { .. }),
            exposed: self.api.mcp_exposed().contains(&issue.context),
            lookback: self
                .api
                .sre_thresholds()
                .into_iter()
                .find(|(what, _)| *what == LOOKBACK_ROW)
                .map(|(_, span)| span),
            job: jobs.job.as_ref().map(|j| JobLook {
                issue: j.issue.clone(),
                question: j.question.clone(),
                command: j.command.clone(),
                secs: now.duration_since(j.started).unwrap_or_default().as_secs(),
            }),
            note: jobs
                .note
                .as_ref()
                .filter(|(id, _)| id == &issue.id)
                .map(|(_, n)| n.clone()),
        }
    }

    /// Checks the run's ticket; while it runs, asks for a frame each second for its clock.
    pub(super) fn sre_poll(&mut self, ctx: &egui::Context) {
        let Some(job) = self.w5.sre.job.as_mut() else {
            return;
        };
        let ended = match &mut job.ticket {
            JobTicket::Triage(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(result) => Some(triage_ended(result, self.zone)),
                TicketPoll::Lost => Some(lost(false)),
            },
            JobTicket::Ask(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(result) => Some(ask_ended(result)),
                TicketPoll::Lost => Some(lost(true)),
            },
        };
        let Some(ended) = ended else {
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        };
        let issue = job.issue.clone();
        self.w5.sre.job = None;
        self.w5.sre.note = None;
        ctx.request_repaint();
        match ended {
            Ended::Note(note) => self.w5.sre.note = Some((issue, note)),
            Ended::Toast(text) => self.confirm.toast(text, self.clock.now()),
            Ended::Quiet => {}
        }
    }

    /// Send to AI: starts the MCP server first when it is not listening (recording that the
    /// agent started it), then puts the issue in the outbox and tries the push.
    pub(super) fn sre_send(&mut self, id: &IssueId) {
        let now = self.clock.now();
        let mut started = false;
        if !matches!(self.api.mcp_indicator(), McpIndicator::Listening { .. }) {
            match self.start_mcp_for_agent(now) {
                Ok(_) => started = true,
                Err(reason) => {
                    let text = format!("Not sent: the MCP server did not start: {reason}");
                    self.confirm.toast(text, now);
                    return;
                }
            }
        }
        let text = match self.api.sre_send(id) {
            Ok(_) if started => {
                "MCP server started. Sent: the issue is in the outbox for your AI tool".to_owned()
            }
            Ok(_) => "Sent: the issue is in the outbox for your AI tool".to_owned(),
            Err(e) => format!("Not sent: {e}"),
        };
        self.confirm.toast(text, now);
    }

    pub(super) fn sre_dismiss(&mut self, id: &IssueId, reason: Option<String>) {
        let text = match self.api.sre_dismiss(id, reason) {
            Ok(()) => "Dismissed. Find it under Dismissed".to_owned(),
            Err(e) => format!("Not dismissed: {e}"),
        };
        self.confirm.toast(text, self.clock.now());
    }

    pub(super) fn sre_snooze(&mut self, id: &IssueId, how_long: SnoozeFor) {
        let now = self.clock.now();
        let text = match self.api.sre_snooze(id, how_long) {
            Ok(()) => format!(
                "Snoozed until {}",
                format_hms(now + how_long.duration(), self.zone)
            ),
            Err(e) => format!("Not snoozed: {e}"),
        };
        self.confirm.toast(text, now);
    }

    pub(super) fn sre_mute(&mut self, id: &IssueId) {
        let text = match self.api.sre_mute_rule(id) {
            Ok(rule) => {
                self.api.sre_mute(rule);
                "Muted. Remove the rule in Settings > SRE agent > Mute rules".to_owned()
            }
            Err(e) => format!("Not muted: {e}"),
        };
        self.confirm.toast(text, self.clock.now());
    }

    /// Triage now or Ask: one run at a time; a press while one runs does nothing (the pane does
    /// not offer it then).
    pub(super) fn sre_run(&mut self, id: &IssueId, question: Option<String>) {
        if self.w5.sre.job.is_some() {
            return;
        }
        let ticket = match &question {
            None => JobTicket::Triage(self.api.sre_triage_now(id)),
            Some(q) => JobTicket::Ask(self.api.sre_explain(id, q)),
        };
        self.w5.sre.note = None;
        self.w5.sre.job = Some(Job {
            issue: id.clone(),
            question,
            command: self.api.sre_triage_status().command,
            started: self.clock.now(),
            ticket,
        });
    }
}

fn stopped() -> Ended {
    Ended::Toast("Stopped: the command was ended and nothing was kept".to_owned())
}

fn lost(ask: bool) -> Ended {
    Ended::Note(Note {
        ask,
        text: "The run was lost: the app's background work ended before it answered.".to_owned(),
    })
}

fn triage_ended(result: Result<TriageReport, TriageError>, zone: crate::shell::ClockZone) -> Ended {
    match result {
        // The verdict, or why there is none, is on the issue now.
        Ok(TriageReport::Done(_)) => Ended::Quiet,
        Ok(TriageReport::Queued { next_slot }) => Ended::Note(Note {
            ask: false,
            text: format!(
                "Hourly limit reached: it waits for the run that frees up at {}.",
                format_hms(next_slot, zone)
            ),
        }),
        Err(TriageError::Cancelled) => stopped(),
        Err(
            e @ (TriageError::Command(_)
            | TriageError::NotFound { .. }
            | TriageError::NotOpen { .. }
            | TriageError::EmptyQuestion
            | TriageError::QuestionTooLong { .. }
            | TriageError::AutomaticOff
            | TriageError::NoAnswer
            | TriageError::Run(_)),
        ) => Ended::Note(Note {
            ask: false,
            text: format!("Triage now did not run: {e}."),
        }),
    }
}

fn ask_ended(result: Result<ExplainAnswer, TriageError>) -> Ended {
    match result {
        // The answer is kept on the issue, which the pane reads.
        Ok(_) => Ended::Quiet,
        Err(TriageError::Cancelled) => stopped(),
        Err(
            e @ (TriageError::Command(_)
            | TriageError::NotFound { .. }
            | TriageError::NotOpen { .. }
            | TriageError::EmptyQuestion
            | TriageError::QuestionTooLong { .. }
            | TriageError::AutomaticOff
            | TriageError::NoAnswer
            | TriageError::Run(_)),
        ) => Ended::Note(Note {
            ask: true,
            text: format!("Ask did not run: {e}."),
        }),
    }
}
