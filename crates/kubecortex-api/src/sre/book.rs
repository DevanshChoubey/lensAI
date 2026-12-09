//! The issue store's lifecycle, pure and deterministic: time is passed in (rule C6), nothing is
//! read or written here (see `persist` for files). Transitions are in `docs/plans/wave-32.md`
//! ("Decisions that are mine") and the design, section 2.
//!
//! - A run groups the context's open findings; each group is an issue, new or updated.
//! - An issue clears when its findings have been gone for the quiet period, unless a detector it
//!   depends on could not run in that run (absence then says nothing, rule A1).
//! - Sent and picked up are marks beside the state. A sent issue still clears.

use super::group::{Group, Links, group_findings, object_text};
use super::thresholds::Thresholds;
use kubecortex_core::ContextId;
use kubecortex_core::sre::{
    ChannelPush, DetectorKind, ExplainAnswer, Finding, FindingKey, Issue, IssueId, IssueState,
    MuteRule, MuteScope, PickedUp, SentMark, SnoozeFor, Triage, TriageVerdict, WhatChanged,
};
use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

/// How many "Explain more" answers an issue keeps.
pub const MAX_EXPLAIN_ANSWERS: usize = 20;

/// Why a user action on an issue was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BookError {
    /// No issue has that id.
    #[error("there is no issue {id}")]
    NotFound {
        /// The id asked for.
        id: String,
    },
    /// The action needs an open issue.
    #[error("issue {id} is not open, so this cannot be done to it")]
    NotOpen {
        /// The id.
        id: String,
    },
    /// The issue was never sent, so nothing can pick it up.
    #[error("issue {id} was not sent to an AI tool")]
    NotSent {
        /// The id.
        id: String,
    },
}

/// One detection pass over one context.
#[derive(Debug, Clone)]
pub struct Run {
    /// The context the findings are about; other contexts' issues are left alone.
    pub context: ContextId,
    /// The injected current time.
    pub now: SystemTime,
    /// Every finding of the pass, open or waiting.
    pub findings: Vec<Finding>,
    /// How the objects relate.
    pub links: Links,
    /// The detectors that could not run this pass: their absence clears nothing.
    pub not_run: BTreeSet<DetectorKind>,
    /// What changed before, for issues first seen in this pass.
    pub changes: WhatChanged,
}

/// What a pass changed, for the status line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunReport {
    /// Issues that did not exist before.
    pub opened: Vec<IssueId>,
    /// Issues that came back after clearing.
    pub reopened: Vec<IssueId>,
    /// Issues that cleared.
    pub cleared: Vec<IssueId>,
    /// Issues whose findings are all muted by a rule.
    pub muted: Vec<IssueId>,
}

/// Every issue and mute rule. `Default` is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssueBook {
    issues: BTreeMap<IssueId, Issue>,
    mutes: Vec<MuteRule>,
}

fn title(group: &Group) -> String {
    match group.findings.as_slice() {
        [only] => format!("{} on {}", only.detector.label(), object_text(&only.object)),
        many => format!(
            "{} findings {}: {}",
            many.len(),
            group.kind.why(),
            group.subject
        ),
    }
}

fn muted_by(rule: &MuteRule, f: &Finding, links: &Links) -> bool {
    rule.context == f.context
        && rule.detector == f.detector
        && match &rule.scope {
            MuteScope::Namespace(ns) => f.namespace.as_deref() == Some(ns.as_str()),
            MuteScope::Owner(owner) => {
                links.owner_of.get(&f.object).map(object_text).as_deref() == Some(owner.as_str())
                    || object_text(&f.object) == *owner
            }
        }
}

impl IssueBook {
    /// A book holding what the store read.
    pub fn from_parts(issues: Vec<Issue>, mutes: Vec<MuteRule>) -> Self {
        Self {
            issues: issues.into_iter().map(|i| (i.id.clone(), i)).collect(),
            mutes,
        }
    }

    /// Every issue, by id.
    pub fn issues(&self) -> Vec<&Issue> {
        self.issues.values().collect()
    }

    /// One issue.
    pub fn get(&self, id: &IssueId) -> Option<&Issue> {
        self.issues.get(id)
    }

    /// The mute rules.
    pub fn mutes(&self) -> &[MuteRule] {
        &self.mutes
    }

    /// Applies one pass. See the module doc for the transitions.
    pub fn apply_run(&mut self, run: &Run, th: &Thresholds) -> RunReport {
        let mut report = RunReport::default();
        let (muted, live): (Vec<Finding>, Vec<Finding>) = run
            .findings
            .iter()
            .cloned()
            .partition(|f| self.mutes.iter().any(|m| muted_by(m, f, &run.links)));
        let groups = group_findings(&live, &run.links);
        let muted_groups = group_findings(&muted, &run.links);
        let seen: BTreeSet<IssueId> = groups.iter().map(Group::id).collect();
        for group in &groups {
            self.update(group, run, &mut report);
        }
        for group in &muted_groups {
            let id = group.id();
            if !seen.contains(&id)
                && let Some(issue) = self.issues.get_mut(&id)
            {
                issue.muted_findings = u32::try_from(group.findings.len()).unwrap_or(u32::MAX);
                if !matches!(issue.state, IssueState::Muted | IssueState::Cleared { .. }) {
                    issue.state = IssueState::Muted;
                    report.muted.push(id);
                }
            }
        }
        let muted_ids: BTreeSet<IssueId> = muted_groups.iter().map(Group::id).collect();
        for (id, issue) in &mut self.issues {
            if issue.context != run.context || seen.contains(id) || muted_ids.contains(id) {
                continue;
            }
            Self::absent(issue, run, th, &mut report);
        }
        report
    }

    fn update(&mut self, group: &Group, run: &Run, report: &mut RunReport) {
        let id = group.id();
        let muted_count = 0;
        let Some(issue) = self.issues.get_mut(&id) else {
            self.issues.insert(id.clone(), Self::fresh(group, run, &id));
            report.opened.push(id);
            return;
        };
        let was_cleared = matches!(issue.state, IssueState::Cleared { .. });
        let mut findings = group.findings.clone();
        if !was_cleared {
            // The same finding keeps the time it was first seen.
            let before: BTreeMap<&FindingKey, SystemTime> = issue
                .findings
                .iter()
                .map(|f| (&f.key, f.first_seen))
                .collect();
            for f in &mut findings {
                if let Some(first) = before.get(&f.key) {
                    f.first_seen = f.first_seen.min(*first);
                }
            }
        }
        issue.first_seen = if was_cleared {
            findings
                .iter()
                .map(|f| f.first_seen)
                .min()
                .unwrap_or(run.now)
        } else {
            issue.first_seen.min(
                findings
                    .iter()
                    .map(|f| f.first_seen)
                    .min()
                    .unwrap_or(run.now),
            )
        };
        issue.severity = findings
            .iter()
            .map(|f| f.severity)
            .max()
            .unwrap_or(issue.severity);
        issue.namespace = shared_namespace(&findings);
        issue.title = title(&Group {
            findings: findings.clone(),
            ..group.clone()
        });
        issue.last_seen = run.now;
        issue.findings = findings;
        issue.absent_since = None;
        issue.muted_findings = muted_count;
        match issue.state.clone() {
            IssueState::Open | IssueState::Dismissed { .. } => {}
            IssueState::Cleared { .. } => {
                issue.state = IssueState::Open;
                issue.reopened = issue.reopened.saturating_add(1);
                issue.changes = run.changes.clone();
                report.reopened.push(id);
            }
            IssueState::Snoozed { until } => {
                if run.now >= until {
                    issue.state = IssueState::Open;
                }
            }
            IssueState::Muted => issue.state = IssueState::Open,
        }
    }

    fn fresh(group: &Group, run: &Run, id: &IssueId) -> Issue {
        let first = group
            .findings
            .iter()
            .map(|f| f.first_seen)
            .min()
            .unwrap_or(run.now);
        Issue {
            id: id.clone(),
            context: group.context.clone(),
            kind: group.kind,
            subject: group.subject.clone(),
            title: title(group),
            severity: group
                .findings
                .iter()
                .map(|f| f.severity)
                .max()
                .unwrap_or(kubecortex_core::sre::Severity::Info),
            namespace: shared_namespace(&group.findings),
            findings: group.findings.clone(),
            first_seen: first,
            last_seen: run.now,
            state: IssueState::Open,
            absent_since: None,
            reopened: 0,
            seen_at: None,
            muted_findings: 0,
            sent: None,
            changes: run.changes.clone(),
            triage: None,
            explain: Vec::new(),
        }
    }

    fn absent(issue: &mut Issue, run: &Run, th: &Thresholds, report: &mut RunReport) {
        if matches!(issue.state, IssueState::Cleared { .. }) {
            return;
        }
        if issue
            .findings
            .iter()
            .any(|f| run.not_run.contains(&f.detector))
        {
            return;
        }
        let since = *issue.absent_since.get_or_insert(run.now);
        let quiet = run.now.duration_since(since).unwrap_or_default();
        if quiet >= th.quiet_period {
            issue.state = IssueState::Cleared { since: run.now };
            report.cleared.push(issue.id.clone());
        }
    }

    fn open_issue(&mut self, id: &IssueId) -> Result<&mut Issue, BookError> {
        let issue = self.issues.get_mut(id).ok_or_else(|| BookError::NotFound {
            id: id.as_str().to_owned(),
        })?;
        match issue.state {
            IssueState::Open => Ok(issue),
            IssueState::Cleared { .. }
            | IssueState::Dismissed { .. }
            | IssueState::Snoozed { .. }
            | IssueState::Muted => Err(BookError::NotOpen {
                id: id.as_str().to_owned(),
            }),
        }
    }

    /// Puts an open issue in the outbox.
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`] or [`BookError::NotOpen`].
    pub fn send(&mut self, id: &IssueId, now: SystemTime) -> Result<(), BookError> {
        self.open_issue(id)?.sent = Some(SentMark {
            at: now,
            picked_up: None,
            push: None,
        });
        Ok(())
    }

    fn sent_mark(&mut self, id: &IssueId) -> Result<&mut SentMark, BookError> {
        let issue = self.issues.get_mut(id).ok_or_else(|| BookError::NotFound {
            id: id.as_str().to_owned(),
        })?;
        issue.sent.as_mut().ok_or_else(|| BookError::NotSent {
            id: id.as_str().to_owned(),
        })
    }

    /// Starts a push attempt: `outcome` replaces whatever the last attempt said (Wave 35).
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`] or [`BookError::NotSent`].
    pub fn begin_push(&mut self, id: &IssueId, outcome: ChannelPush) -> Result<(), BookError> {
        self.sent_mark(id)?.push = Some(outcome);
        Ok(())
    }

    /// Records what a session saw of a push attempt. Among several sessions a written line is
    /// kept over a failure, and a failure over a queued hand-over ([`ChannelPush::rank`]).
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`] or [`BookError::NotSent`].
    pub fn record_push(&mut self, id: &IssueId, outcome: ChannelPush) -> Result<(), BookError> {
        let mark = self.sent_mark(id)?;
        let keep = mark
            .push
            .as_ref()
            .is_some_and(|now| now.rank() > outcome.rank());
        if !keep {
            mark.push = Some(outcome);
        }
        Ok(())
    }

    /// Records that `client` read a sent issue. The first pickup is kept.
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`] or [`BookError::NotSent`].
    pub fn picked_up(
        &mut self,
        id: &IssueId,
        client: &str,
        now: SystemTime,
    ) -> Result<(), BookError> {
        let issue = self.issues.get_mut(id).ok_or_else(|| BookError::NotFound {
            id: id.as_str().to_owned(),
        })?;
        let sent = issue.sent.as_mut().ok_or_else(|| BookError::NotSent {
            id: id.as_str().to_owned(),
        })?;
        if sent.picked_up.is_none() {
            sent.picked_up = Some(PickedUp {
                client: client.to_owned(),
                at: now,
            });
        }
        Ok(())
    }

    /// Dismisses an open or snoozed issue.
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`] or [`BookError::NotOpen`].
    pub fn dismiss(
        &mut self,
        id: &IssueId,
        reason: Option<String>,
        now: SystemTime,
    ) -> Result<(), BookError> {
        let issue = self.issues.get_mut(id).ok_or_else(|| BookError::NotFound {
            id: id.as_str().to_owned(),
        })?;
        match issue.state {
            IssueState::Open | IssueState::Snoozed { .. } => {
                issue.state = IssueState::Dismissed { at: now, reason };
                Ok(())
            }
            IssueState::Cleared { .. } | IssueState::Dismissed { .. } | IssueState::Muted => {
                Err(BookError::NotOpen {
                    id: id.as_str().to_owned(),
                })
            }
        }
    }

    /// Snoozes an open issue.
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`] or [`BookError::NotOpen`].
    pub fn snooze(
        &mut self,
        id: &IssueId,
        how_long: SnoozeFor,
        now: SystemTime,
    ) -> Result<(), BookError> {
        self.open_issue(id)?.state = IssueState::Snoozed {
            until: now + how_long.duration(),
        };
        Ok(())
    }

    /// Adds a mute rule ("Mute this kind here"). Applied from the next pass.
    pub fn mute(&mut self, context: ContextId, detector: DetectorKind, scope: MuteScope) {
        let rule = MuteRule {
            context,
            detector,
            scope,
        };
        if !self.mutes.contains(&rule) {
            self.mutes.push(rule);
        }
    }

    /// Removes a mute rule; whether it existed.
    pub fn unmute(&mut self, rule: &MuteRule) -> bool {
        let before = self.mutes.len();
        self.mutes.retain(|m| m != rule);
        self.mutes.len() != before
    }

    /// Test-only: dismisses without checking the state (the dismissed-and-sent case).
    #[cfg(test)]
    pub(crate) fn dismiss_for_test(&mut self, id: &IssueId, now: SystemTime) {
        if let Some(i) = self.issues.get_mut(id) {
            i.state = IssueState::Dismissed {
                at: now,
                reason: None,
            };
        }
    }

    /// Records a triage attempt on the issue, replacing the last one (Wave 33).
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`].
    pub fn set_triage(&mut self, id: &IssueId, triage: Triage) -> Result<(), BookError> {
        let issue = self.issues.get_mut(id).ok_or_else(|| BookError::NotFound {
            id: id.as_str().to_owned(),
        })?;
        issue.triage = Some(triage);
        Ok(())
    }

    /// Keeps an "Explain more" answer on the issue, oldest first; past [`MAX_EXPLAIN_ANSWERS`] the
    /// oldest goes (Wave 33).
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`].
    pub fn add_explain(&mut self, id: &IssueId, answer: ExplainAnswer) -> Result<(), BookError> {
        let issue = self.issues.get_mut(id).ok_or_else(|| BookError::NotFound {
            id: id.as_str().to_owned(),
        })?;
        issue.explain.push(answer);
        let extra = issue.explain.len().saturating_sub(MAX_EXPLAIN_ANSWERS);
        issue.explain.drain(..extra);
        Ok(())
    }

    /// How many open issues the triage command judged `NeedsAttention`: the rail badge.
    pub fn needs_attention_count(&self) -> usize {
        self.issues
            .values()
            .filter(|i| i.state == IssueState::Open)
            .filter(|i| i.verdict() == Some(TriageVerdict::NeedsAttention))
            .count()
    }

    /// Records that the user looked at the issue.
    ///
    /// # Errors
    ///
    /// [`BookError::NotFound`].
    pub fn mark_seen(&mut self, id: &IssueId, now: SystemTime) -> Result<(), BookError> {
        let issue = self.issues.get_mut(id).ok_or_else(|| BookError::NotFound {
            id: id.as_str().to_owned(),
        })?;
        issue.seen_at = Some(now);
        Ok(())
    }
}

fn shared_namespace(findings: &[Finding]) -> Option<String> {
    let first = findings.first()?.namespace.clone();
    findings
        .iter()
        .all(|f| f.namespace == first)
        .then_some(first)
        .flatten()
}
