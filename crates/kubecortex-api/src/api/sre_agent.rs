//! The SRE agent as the Wave 34 screens use it (design sections 4 to 6): whether it is on, paused
//! or off and which contexts it watches, the issues and what a person can do to them, and what
//! the last detection pass covered. Everything is the engine's: the screens count and word
//! nothing themselves (rule C5).
//!
//! **There is no live collector yet** (`docs/plans/wave-34.md`): nothing in the app reads the
//! watched contexts and runs the detectors. [`Api::sre_record_pass`] is the door a collector
//! calls, and until it does the status says no pass has finished, never "running" (rule A1).

use super::Api;
use crate::mcp::state::locked;
use crate::sre::detect::{Detection, Outcome};
use crate::sre::persist::{AgentState, SreStore};
use crate::sre::{BookError, Run, RunReport, Thresholds};
use kubecortex_core::sre::{
    ChannelPush, DetectorKind, Issue, IssueId, IssueState, MuteRule, MuteScope, SnoozeFor,
    TriageVerdict,
};
use kubecortex_core::{ContextId, ObjectRef};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// What the agent is doing, as the user set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SreRun {
    /// Switched off: nothing is watched and nothing is triaged.
    Off,
    /// Paused by the user at this time; what the issues show is what the agent saw then.
    Paused {
        /// When the user paused it.
        at: SystemTime,
    },
    /// Switched on.
    On,
}

/// A detector that did not run fully on a watched context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageGap {
    /// The context.
    pub context: ContextId,
    /// The detector.
    pub detector: DetectorKind,
    /// Why, in the engine's words.
    pub reason: String,
    /// `true` when the detector ran but could not check everything; `false` when it did not run.
    pub partial: bool,
}

/// What the recorded detection passes covered (rule A1: a detector that cannot run says why).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SreCoverage {
    /// How many detectors ran on every context that has a recorded pass.
    pub ran: usize,
    /// How many detectors there are.
    pub of: usize,
    /// The detectors that did not run, or ran partly, with the context and the reason.
    pub gaps: Vec<CoverageGap>,
    /// The watched contexts with no recorded pass yet.
    pub waiting: Vec<ContextId>,
}

/// The agent's state for the status line, the badge and Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SreAgentStatus {
    /// On, paused or off.
    pub run: SreRun,
    /// The contexts the user chose to watch, sorted.
    pub watched: Vec<ContextId>,
    /// "Triage automatically".
    pub triage_automatic: bool,
    /// When the latest recorded detection pass finished; `None` when none has in this run.
    pub last_pass: Option<SystemTime>,
    /// What the recorded passes covered; `None` when none is recorded.
    pub coverage: Option<SreCoverage>,
    /// Why the agent's files could not be read or written, one line each (they are left alone).
    pub store_notes: Vec<String>,
}

/// Why "Mute this kind here" cannot make a rule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SreMuteError {
    /// There is no such issue.
    #[error("there is no issue {id}")]
    NotFound {
        /// The id.
        id: String,
    },
    /// The issue holds no finding, so there is no detector to mute.
    #[error("this issue holds no findings, so there is no detector to mute")]
    NoFindings,
}

struct Pass {
    at: SystemTime,
    coverage: Vec<crate::sre::Coverage>,
}

/// The agent's own state: what the user chose, what the passes found, where it is kept. The
/// state, the store and the notes are shared with [`SreSaver`], so a triage ticket can save from
/// its background task.
#[derive(Default)]
pub(super) struct SreAgent {
    state: Arc<Mutex<AgentState>>,
    passes: Mutex<BTreeMap<ContextId, Pass>>,
    store: Arc<Mutex<Option<SreStore>>>,
    notes: Arc<Mutex<Vec<String>>>,
}

/// What saving the agent's files needs, owned, so it can move into a background task (`Api` is
/// not `Clone`): the issues, the agent's state, the store, the notes and the repaint.
pub(super) struct SreSaver {
    core: Arc<crate::mcp::state::Core>,
    state: Arc<Mutex<AgentState>>,
    store: Arc<Mutex<Option<SreStore>>>,
    notes: Arc<Mutex<Vec<String>>>,
    repaint: crate::Repaint,
}

impl SreSaver {
    /// Writes the issues and the agent's state when the agent keeps a store; a failure is one
    /// line in the notes (the files are left as they were).
    pub(super) fn save(&self) {
        let guard = locked(&self.store);
        let Some(store) = guard.as_ref() else {
            return;
        };
        let state = locked(&self.state).clone();
        let saved = {
            let book = locked(&self.core.issues);
            store
                .save_book(&book)
                .and_then(|()| store.save_agent(&state))
        };
        let mut notes = locked(&self.notes);
        notes.retain(|n| !n.starts_with("not saved: "));
        if let Err(e) = saved {
            notes.push(format!("not saved: {e}"));
        }
        drop(notes);
        drop(guard);
        (self.repaint)();
    }
}

impl Api {
    /// Keeps the SRE agent's issues and state in `dir` (`sre-issues.json`, `sre-agent.json`),
    /// reading what is there. A file that cannot be read is left alone and reported in
    /// [`SreAgentStatus::store_notes`]. Contacts no cluster (rule D6): resuming only restores what
    /// the user chose; "Triage automatically" is restored too.
    #[must_use]
    pub fn with_sre_dir(self, dir: &Path) -> Self {
        match SreStore::open(dir) {
            Ok((store, loaded)) => {
                *locked(&self.mcp.core.issues) = loaded.book;
                self.sre_triage.set_automatic(loaded.agent.triage);
                *locked(&self.sre_agent.state) = loaded.agent;
                *locked(&self.sre_agent.notes) = loaded
                    .problems
                    .into_iter()
                    .map(|(file, why)| format!("{file} {why}"))
                    .collect();
                *locked(&self.sre_agent.store) = Some(store);
            }
            Err(e) => *locked(&self.sre_agent.notes) = vec![e.to_string()],
        }
        self
    }

    /// Replaces the triage command runner (tests and headless renders pass one with a fixed
    /// `PATH`, so nothing on this machine is run or listed).
    #[must_use]
    pub fn with_sre_triage(mut self, service: std::sync::Arc<crate::sre::TriageService>) -> Self {
        self.sre_triage = service;
        self
    }

    /// What saving needs, owned (for a background task).
    pub(super) fn sre_saver(&self) -> SreSaver {
        SreSaver {
            core: Arc::clone(&self.mcp.core),
            state: Arc::clone(&self.sre_agent.state),
            store: Arc::clone(&self.sre_agent.store),
            notes: Arc::clone(&self.sre_agent.notes),
            repaint: Arc::clone(&self.repaint),
        }
    }

    fn sre_save(&self) {
        self.sre_saver().save();
    }

    fn sre_change<R>(&self, f: impl FnOnce(&mut AgentState) -> R) -> R {
        let out = f(&mut locked(&self.sre_agent.state));
        self.sre_save();
        out
    }

    /// The agent's state for the status line, the sidebar and Settings.
    pub fn sre_status(&self) -> SreAgentStatus {
        let state = locked(&self.sre_agent.state).clone();
        let run = match (state.running, state.paused_at) {
            (false, _) => SreRun::Off,
            (true, Some(at)) => SreRun::Paused { at },
            (true, None) => SreRun::On,
        };
        let mut watched = state.watched.clone();
        watched.sort();
        watched.dedup();
        let passes = locked(&self.sre_agent.passes);
        let last_pass = passes.values().map(|p| p.at).max();
        let coverage = coverage_of(&watched, &passes);
        SreAgentStatus {
            run,
            watched,
            triage_automatic: state.triage,
            last_pass,
            coverage,
            store_notes: locked(&self.sre_agent.notes).clone(),
        }
    }

    /// Switches the agent on or off. Off also clears a pause.
    pub fn sre_set_on(&self, on: bool) {
        self.sre_change(|s| {
            s.running = on;
            if !on {
                s.paused_at = None;
            }
        });
    }

    /// Pauses the agent (no effect unless it is on).
    pub fn sre_pause(&self) {
        let now = self.clock.now();
        self.sre_change(|s| {
            if s.running && s.paused_at.is_none() {
                s.paused_at = Some(now);
            }
        });
    }

    /// Resumes a paused agent.
    pub fn sre_resume(&self) {
        self.sre_change(|s| s.paused_at = None);
    }

    /// Watches or stops watching `context` (default: none).
    pub fn sre_set_watched(&self, context: &ContextId, on: bool) {
        self.sre_change(|s| {
            s.watched.retain(|c| c != context);
            if on {
                s.watched.push(context.clone());
                s.watched.sort();
            }
        });
        if !on {
            locked(&self.sre_agent.passes).remove(context);
        }
    }

    /// The standing choice "Triage automatically" (rule D6), kept with the agent's state.
    pub fn sre_set_triage_auto(&self, on: bool) {
        self.sre_triage.set_automatic(on);
        self.sre_change(|s| s.triage = on);
    }

    /// What a detection pass found, from the collector: the findings go through the book's
    /// lifecycle and the pass's coverage is kept for the status line.
    pub fn sre_record_pass(&self, run: &Run, detection: &Detection) -> RunReport {
        let context = run.context.clone();
        let at = run.now;
        let report = locked(&self.mcp.core.issues).apply_run(run, &Thresholds::default());
        locked(&self.sre_agent.passes).insert(
            context,
            Pass {
                at,
                coverage: detection.coverage.clone(),
            },
        );
        self.sre_save();
        report
    }

    /// Every issue, open or not, ordered by id (rule A7). The screens group and filter them.
    pub fn sre_issues(&self) -> Vec<Issue> {
        locked(&self.mcp.core.issues)
            .issues()
            .into_iter()
            .cloned()
            .collect()
    }

    /// One issue.
    pub fn sre_issue(&self, id: &IssueId) -> Option<Issue> {
        locked(&self.mcp.core.issues).get(id).cloned()
    }

    /// The open issue that cites `object` (one of its findings is about it), for a Problems row's
    /// "Open issue". Several open issues citing it: the first by id order, so the answer does not
    /// depend on when each was raised (rule A7). `None` when no open issue cites it: a dismissed,
    /// snoozed, cleared or muted issue is not offered. `None` too while the agent is off, when its
    /// screen shows no issue (as [`Self::sre_needs_attention`] is 0), so a button never leads to
    /// a page that cannot show it (rule F7).
    pub fn sre_issue_for(&self, object: &ObjectRef) -> Option<IssueId> {
        if matches!(self.sre_status().run, SreRun::Off) {
            return None;
        }
        locked(&self.mcp.core.issues)
            .issues()
            .into_iter()
            .filter(|i| i.state == IssueState::Open)
            .find(|i| i.findings.iter().any(|f| f.object == *object))
            .map(|i| i.id.clone())
    }

    /// How many open issues the triage command judged "needs attention", while the agent is not
    /// off: the sidebar's badge, and the number of rows in the list's first group.
    pub fn sre_needs_attention(&self) -> usize {
        if matches!(self.sre_status().run, SreRun::Off) {
            return 0;
        }
        locked(&self.mcp.core.issues).needs_attention_count()
    }

    /// Puts an open issue in the MCP outbox ("Send to AI") and tries to push it into the Claude
    /// Code sessions that opted in. The outcome is what the app can say; it is never "delivered"
    /// (rule A1, `ChannelPush`).
    ///
    /// # Errors
    ///
    /// [`BookError`] when the issue is gone or not open.
    pub fn sre_send(&self, id: &IssueId) -> Result<ChannelPush, BookError> {
        let now = self.clock.now();
        locked(&self.mcp.core.issues).send(id, now)?;
        let push = self.mcp_push_issue(id);
        self.sre_save();
        Ok(push)
    }

    /// Dismisses an issue, with the user's reason when given.
    ///
    /// # Errors
    ///
    /// [`BookError`] when the issue is gone or cannot be dismissed.
    pub fn sre_dismiss(&self, id: &IssueId, reason: Option<String>) -> Result<(), BookError> {
        let now = self.clock.now();
        locked(&self.mcp.core.issues).dismiss(id, reason.filter(|r| !r.trim().is_empty()), now)?;
        self.sre_save();
        Ok(())
    }

    /// Snoozes an open issue.
    ///
    /// # Errors
    ///
    /// [`BookError`] when the issue is gone or not open.
    pub fn sre_snooze(&self, id: &IssueId, how_long: SnoozeFor) -> Result<(), BookError> {
        let now = self.clock.now();
        locked(&self.mcp.core.issues).snooze(id, how_long, now)?;
        self.sre_save();
        Ok(())
    }

    /// Records that the user looked at the issue ("new" goes away).
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`].
    pub fn sre_mark_seen(&self, id: &IssueId) -> Result<(), BookError> {
        let now = self.clock.now();
        locked(&self.mcp.core.issues).mark_seen(id, now)?;
        self.sre_save();
        Ok(())
    }

    /// The rule "Mute this kind here" would add for the issue: the detector of its worst
    /// finding, in the issue's owner when the findings share one, else in its namespace, else for
    /// the object itself.
    ///
    /// # Errors
    ///
    /// [`SreMuteError`].
    pub fn sre_mute_rule(&self, id: &IssueId) -> Result<MuteRule, SreMuteError> {
        let issue = self.sre_issue(id).ok_or_else(|| SreMuteError::NotFound {
            id: id.as_str().to_owned(),
        })?;
        let first = issue.findings.first().ok_or(SreMuteError::NoFindings)?;
        let scope = match (issue.kind, &first.namespace) {
            (kubecortex_core::sre::GroupKind::Owner, _) => MuteScope::Owner(issue.subject.clone()),
            (_, Some(ns)) => MuteScope::Namespace(ns.clone()),
            (_, None) => MuteScope::Owner(crate::sre::group::object_text(&first.object)),
        };
        Ok(MuteRule {
            context: issue.context.clone(),
            detector: first.detector,
            scope,
        })
    }

    /// Adds a mute rule. Findings it covers stop being shown as issues from the next pass.
    pub fn sre_mute(&self, rule: MuteRule) {
        locked(&self.mcp.core.issues).mute(rule.context, rule.detector, rule.scope);
        self.sre_save();
    }

    /// Removes a mute rule; whether it existed.
    pub fn sre_unmute(&self, rule: &MuteRule) -> bool {
        let removed = locked(&self.mcp.core.issues).unmute(rule);
        self.sre_save();
        removed
    }

    /// The mute rules.
    pub fn sre_mutes(&self) -> Vec<MuteRule> {
        locked(&self.mcp.core.issues).mutes().to_vec()
    }

    /// The thresholds this build runs with, in words.
    pub fn sre_thresholds(&self) -> Vec<(&'static str, String)> {
        Thresholds::default().rows()
    }
}

fn coverage_of(watched: &[ContextId], passes: &BTreeMap<ContextId, Pass>) -> Option<SreCoverage> {
    let seen: Vec<(&ContextId, &Pass)> =
        passes.iter().filter(|(c, _)| watched.contains(c)).collect();
    if seen.is_empty() {
        return None;
    }
    let mut gaps = Vec::new();
    let mut ran = 0;
    for detector in DetectorKind::ALL {
        let mut everywhere = true;
        for (context, pass) in &seen {
            let Some(line) = pass.coverage.iter().find(|c| c.detector == detector) else {
                everywhere = false;
                gaps.push(CoverageGap {
                    context: (*context).clone(),
                    detector,
                    reason: "this pass has no line for the detector".to_owned(),
                    partial: false,
                });
                continue;
            };
            match &line.outcome {
                Outcome::Ran { unchecked } if unchecked.is_empty() => {}
                Outcome::Ran { unchecked } => gaps.push(CoverageGap {
                    context: (*context).clone(),
                    detector,
                    reason: format!("ran, but could not check: {}", unchecked.join("; ")),
                    partial: true,
                }),
                Outcome::Unsupported { reason } => {
                    everywhere = false;
                    gaps.push(CoverageGap {
                        context: (*context).clone(),
                        detector,
                        reason: reason.clone(),
                        partial: false,
                    });
                }
            }
        }
        if everywhere {
            ran += 1;
        }
    }
    let waiting = watched
        .iter()
        .filter(|c| !passes.contains_key(*c))
        .cloned()
        .collect();
    Some(SreCoverage {
        ran,
        of: DetectorKind::ALL.len(),
        gaps,
        waiting,
    })
}

/// Whether an issue shows in the "Needs attention" group: open, and judged so.
#[must_use]
pub fn needs_attention(issue: &Issue) -> bool {
    issue.state == IssueState::Open && issue.verdict() == Some(TriageVerdict::NeedsAttention)
}
