//! Investigations: **the only place the twin uses a model, reached only from
//! `Api::twin_investigate`, which the UI calls when the user presses a button (rule D6).**
//!
//! It reuses Wave 7's loop (`drive`): the same reads, masking, citations and limits, so a
//! diagnosis cites reads the engine made, with freshness (rules A1, A2). The model's proposal is
//! accepted only for an object the incident's findings name (rule A10); everything else it says
//! is diagnosis text with no button. Step 0 runs this against the fixture provider.

use super::data::{Registered, Spend, TwinData, locked};
use crate::assistant::{Done, TurnTicket};
use kubecortex_core::{
    ActivityKind, AssistantError, Diagnosis, Incident, IncidentId, IncidentProposal, IncidentState,
    Investigation, InvestigationError, InvestigationState, InvestigationUse, NoAction, ObjectRef,
    Proposal, ProposalKind, ProposalStatus, ReleaseRef, Subject, TimelineEntry, TimelineKind,
    TwinRun,
};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// What polling an investigation found.
#[derive(Debug, PartialEq, Eq)]
pub enum InvestigationPoll {
    /// Still running: the reads so far.
    Running(Investigation),
    /// Finished; the diagnosis and any proposal are on the incident (`Api::twin_incident`).
    /// Returned once.
    Done,
    /// Did not start or did not finish. Returned once. Nothing is queued or retried.
    Failed(InvestigationError),
    /// The user pressed Stop, or the twin was paused: nothing was written.
    Stopped,
    /// Already taken.
    Taken,
}

enum Source {
    Refused(Option<InvestigationError>),
    Turn {
        ticket: TurnTicket,
        timed_out: Arc<AtomicBool>,
    },
}

/// A running or refused investigation, polled each frame (rule D1). Dropping it stops it.
pub struct InvestigationTicket {
    incident: IncidentId,
    host: String,
    started: SystemTime,
    data: Arc<Mutex<TwinData>>,
    clock: Arc<dyn kubecortex_core::Clock>,
    source: Source,
}

impl std::fmt::Debug for InvestigationTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InvestigationTicket")
            .field("incident", &self.incident)
            .finish_non_exhaustive()
    }
}

impl InvestigationTicket {
    pub(crate) fn refused(
        incident: IncidentId,
        why: InvestigationError,
        data: Arc<Mutex<TwinData>>,
        clock: Arc<dyn kubecortex_core::Clock>,
    ) -> Self {
        Self {
            incident,
            host: String::new(),
            started: clock.now(),
            data,
            clock,
            source: Source::Refused(Some(why)),
        }
    }

    pub(crate) fn running(
        incident: IncidentId,
        host: String,
        data: Arc<Mutex<TwinData>>,
        clock: Arc<dyn kubecortex_core::Clock>,
        ticket: TurnTicket,
        timed_out: Arc<AtomicBool>,
    ) -> Self {
        Self {
            incident,
            host,
            started: clock.now(),
            data,
            clock,
            source: Source::Turn { ticket, timed_out },
        }
    }

    /// The incident.
    pub fn incident(&self) -> IncidentId {
        self.incident
    }

    /// Checks the investigation without waiting.
    pub fn poll(&mut self) -> InvestigationPoll {
        let (incident, started) = (self.incident, self.started);
        match &mut self.source {
            Source::Refused(slot) => slot
                .take()
                .map_or(InvestigationPoll::Taken, InvestigationPoll::Failed),
            Source::Turn { ticket, timed_out } => match ticket.poll() {
                crate::assistant::TurnPoll::Reading(steps) => {
                    InvestigationPoll::Running(Investigation {
                        incident,
                        state: InvestigationState::Running {
                            tool_calls: u32::try_from(steps.len()).unwrap_or(u32::MAX),
                            started,
                        },
                        steps,
                        host: self.host.clone(),
                    })
                }
                crate::assistant::TurnPoll::Done(..) => InvestigationPoll::Done,
                crate::assistant::TurnPoll::Failed(AssistantError::Cancelled) => {
                    if timed_out.load(Ordering::SeqCst) {
                        InvestigationPoll::Failed(InvestigationError::BudgetUsed {
                            which: kubecortex_core::BudgetWhich::Minutes,
                        })
                    } else {
                        InvestigationPoll::Stopped
                    }
                }
                crate::assistant::TurnPoll::Failed(AssistantError::Locked) => {
                    InvestigationPoll::Failed(InvestigationError::Locked)
                }
                crate::assistant::TurnPoll::Failed(error) => {
                    InvestigationPoll::Failed(InvestigationError::Assistant(error))
                }
                crate::assistant::TurnPoll::Taken => InvestigationPoll::Taken,
            },
        }
    }

    /// Stops the investigation (the Stop button): the request and the reads are cancelled and
    /// nothing is written (rule D4).
    pub fn cancel(&self) {
        if let Source::Turn { ticket, .. } = &self.source {
            ticket.cancel();
        }
        abort(
            &mut locked(&self.data),
            self.incident,
            self.clock.now(),
            &AssistantError::Cancelled,
            &self.host,
        );
    }
}

impl Drop for InvestigationTicket {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// What a started investigation needs.
pub(crate) struct Prepared {
    pub context: kubecortex_core::ContextId,
    pub prompt: String,
    pub minutes: u32,
}

/// The checks before anything is sent, in the plan's order; on success marks the incident
/// `Investigating`, counts the press against the budget and logs it. Nothing is queued.
pub(crate) fn preflight(
    data: &mut TwinData,
    id: IncidentId,
    now: SystemTime,
    model_ready: bool,
) -> Result<Prepared, InvestigationError> {
    let incident = data
        .incidents
        .get(&id)
        .ok_or(InvestigationError::UnknownIncident)?;
    let context = incident.context.clone();
    match data.run {
        TwinRun::NotStarted => return Err(InvestigationError::NotStarted),
        TwinRun::Paused => return Err(InvestigationError::Paused),
        TwinRun::Running => {}
    }
    if let Some(since) = data.stale.get(&context) {
        return Err(InvestigationError::Stale {
            context,
            since: *since,
        });
    }
    if !model_ready {
        return Err(InvestigationError::NoModel);
    }
    if let Some(which) = data.budget_used(&context, now) {
        return Err(InvestigationError::BudgetUsed { which });
    }
    if data.investigating.contains_key(&id) {
        return Err(InvestigationError::Assistant(AssistantError::Cancelled));
    }
    let budget = data.budget_of(&context);
    let prompt = prompt_for(data, incident);
    let prior = incident.state.clone();
    data.investigating.insert(id, prior);
    data.spend.push(Spend {
        context: context.clone(),
        at: now,
        tokens: None,
    });
    let text = format!(
        "Investigation started. Budget: {} tool calls, {} minutes.",
        budget.tool_calls, budget.minutes
    );
    if let Some(incident) = data.incidents.get_mut(&id) {
        incident.state = IncidentState::Investigating;
        incident.timeline.push(TimelineEntry {
            at: now,
            kind: TimelineKind::Investigated,
            who: Subject::Local,
            text,
        });
    }
    data.note(
        now,
        Subject::Local,
        ActivityKind::Did,
        &context,
        Some(id),
        format!("You pressed Investigate on {id}."),
    );
    Ok(Prepared {
        context,
        prompt,
        minutes: budget.minutes,
    })
}

/// The question the model receives, written by the engine from what the detectors found and what
/// the user keeps in Memory. Runbook text is the user's own, masked on import.
fn prompt_for(data: &TwinData, incident: &Incident) -> String {
    let mut out = format!(
        "Investigate incident {} on context {}: {}.\nThe detectors found:\n",
        incident.code, incident.context, incident.title
    );
    for finding in incident
        .findings
        .iter()
        .filter_map(|key| data.findings.get(key))
    {
        let o = &finding.object;
        let place = o
            .namespace
            .as_ref()
            .map_or_else(|| o.name.clone(), |ns| format!("{ns}/{}", o.name));
        let _ = writeln!(out, "- {}: {} {place}", finding.detector.label(), o.kind);
    }
    for fact in data
        .memory
        .facts
        .iter()
        .filter(|f| f.context == incident.context)
    {
        let _ = writeln!(
            out,
            "Remembered by the user (not verified now): {}",
            fact.text
        );
    }
    for book in data
        .memory
        .runbooks
        .iter()
        .filter(|r| r.context == incident.context)
    {
        let _ = writeln!(
            out,
            "Runbook \"{}\" (imported by the user):\n{}",
            book.title, book.text
        );
    }
    out.push_str(
        "Read what you need, cite each claim with its source id, and say what you could not \
         establish. Propose one change only if the evidence supports it; the user decides.",
    );
    out
}

/// The twin accepts a proposal only for an object a finding names (rule A10). A pod, a node or a
/// pod delete must name the object itself. A workload or a Helm release may also name the owner
/// of a named pod: its name followed by a dash, as pods are named after their workload. A pod
/// named like the workload is another pod, and a short node name is another node.
pub(super) fn names_target(data: &TwinData, incident: &Incident, kind: &ProposalKind) -> bool {
    let named: Vec<&ObjectRef> = incident
        .findings
        .iter()
        .filter_map(|k| data.findings.get(k))
        .map(|f| &f.object)
        .collect();
    // `exact`: the finding must be an object of the proposal's own kind with the same name.
    let (context, namespace, name, exact) = match kind {
        ProposalKind::DeletePod(o)
        | ProposalKind::Cordon(o)
        | ProposalKind::Uncordon(o)
        | ProposalKind::Drain(o) => (
            &o.context,
            o.namespace.as_deref(),
            o.name.as_str(),
            Some(o.kind),
        ),
        ProposalKind::Restart(o) | ProposalKind::Scale { target: o, .. } => {
            (&o.context, o.namespace.as_deref(), o.name.as_str(), None)
        }
        ProposalKind::HelmRollback {
            release:
                ReleaseRef {
                    context,
                    namespace,
                    name,
                },
            ..
        } => (context, Some(namespace.as_str()), name.as_str(), None),
    };
    let owned_prefix = format!("{name}-");
    named.iter().any(|o| {
        &o.context == context
            && o.namespace.as_deref() == namespace
            && match exact {
                Some(kind) => o.kind == kind && o.name == name,
                None => o.name == name || o.name.starts_with(&owned_prefix),
            }
    })
}

/// Sorts the model's proposals: the first valid one is registered, the rest are dropped.
/// Returns the accepted proposal and whether any was dropped.
fn triage(
    data: &mut TwinData,
    incident: &Incident,
    proposals: Vec<(Proposal, Option<i64>)>,
    epoch: u64,
    now: SystemTime,
) -> (Option<Proposal>, bool) {
    let mut accepted: Option<Proposal> = None;
    let mut dropped = false;
    let id = incident.id;
    for (proposal, seen) in proposals {
        let suppressed = incident.suppressed_until.is_some_and(|until| now < until)
            && incident
                .proposal
                .as_ref()
                .is_some_and(|p| p.proposal.kind == proposal.kind);
        if proposal.context != incident.context || !names_target(data, incident, &proposal.kind) {
            dropped = true;
            data.note(
                now,
                Subject::Engine,
                ActivityKind::Skipped,
                &incident.context,
                Some(id),
                "Dropped a proposal for an object no finding of this incident names.",
            );
        } else if suppressed {
            dropped = true;
            data.note(
                now,
                Subject::Engine,
                ActivityKind::Skipped,
                &incident.context,
                Some(id),
                "Dropped a proposal you declined less than 24 hours ago.",
            );
        } else if accepted.is_none() {
            data.registry.insert(
                proposal.id,
                Registered {
                    proposal: proposal.clone(),
                    incident: id,
                    epoch,
                    seen_revision: seen,
                },
            );
            accepted = Some(proposal);
        }
    }
    (accepted, dropped)
}

/// Records a finished investigation on the incident. A no-op when it already ended (stopped,
/// paused or locked first).
pub(crate) fn finish_ok(
    data: &mut TwinData,
    id: IncidentId,
    now: SystemTime,
    done: Done,
    epoch: u64,
    started: SystemTime,
    host: &str,
) {
    if data.investigating.remove(&id).is_none() {
        return;
    }
    data.model_unreachable = None;
    let Some(incident) = data.incidents.get(&id).cloned() else {
        return;
    };
    let seconds = u32::try_from(now.duration_since(started).unwrap_or_default().as_secs())
        .unwrap_or(u32::MAX);
    let reads = u32::try_from(done.answer.reads.len()).unwrap_or(u32::MAX);
    let diagnosis = Diagnosis {
        blocks: done.answer.blocks,
        oldest: done.answer.oldest,
        reads: done.answer.reads,
        used: InvestigationUse {
            tool_calls: reads,
            seconds,
            tokens: None,
        },
        host: host.to_owned(),
        written_at: now,
    };
    for source in &diagnosis.reads {
        data.note(
            now,
            Subject::Twin,
            ActivityKind::Read,
            &incident.context,
            Some(id),
            format!("Read: {}.", source.label),
        );
    }
    let mut updated = incident.clone();
    let (accepted, dropped) = triage(data, &incident, done.proposals, epoch, now);
    updated.timeline.push(TimelineEntry {
        at: now,
        kind: TimelineKind::Investigated,
        who: Subject::Twin,
        text: format!("Diagnosis written from {reads} readings, {reads} tool calls, {seconds} s."),
    });
    updated.diagnosis = Some(diagnosis);
    settle(data, &mut updated, accepted, dropped, now);
    data.incidents.insert(id, updated);
}

/// Where an investigation leaves the incident. `dropped`: the model proposed something the engine
/// refused to offer (an object no finding names, or a change the user declined). That is not the
/// investigation saying nothing needs doing, so it is never "no action needed": it asks the user.
fn settle(
    data: &mut TwinData,
    incident: &mut Incident,
    accepted: Option<Proposal>,
    dropped: bool,
    now: SystemTime,
) {
    let id = incident.id;
    if let Some(proposal) = accepted {
        incident.timeline.push(TimelineEntry {
            at: now,
            kind: TimelineKind::Proposed,
            who: Subject::Twin,
            text: format!("Proposed: {}.", proposal.title),
        });
        data.note(
            now,
            Subject::Twin,
            ActivityKind::Proposed,
            &incident.context,
            Some(id),
            format!("{} Waiting for approval.", proposal.title),
        );
        incident.state = IncidentState::ProposalReady;
        incident.proposal = Some(IncidentProposal {
            proposal,
            status: ProposalStatus::Ready,
        });
        return;
    }
    incident.proposal = None;
    let namespace = incident
        .namespace
        .clone()
        .unwrap_or_default()
        .to_lowercase();
    let ask = data.memory.runbooks.iter_mut().find(|r| {
        r.context == incident.context
            && r.ask_first
            && !namespace.is_empty()
            && r.title.to_lowercase().contains(&namespace)
    });
    if let Some(book) = ask {
        book.used_by.push(id);
        let question = format!(
            "The runbook \"{}\" says to ask first. Ask the owners, then press Investigate again.",
            book.title
        );
        incident.timeline.push(TimelineEntry {
            at: now,
            kind: TimelineKind::Waiting,
            who: Subject::Twin,
            text: "No proposal: a runbook for this namespace says to ask its owners first."
                .to_owned(),
        });
        incident.state = IncidentState::WaitingOnYou { question };
    } else if dropped {
        incident.timeline.push(TimelineEntry {
            at: now,
            kind: TimelineKind::Waiting,
            who: Subject::Engine,
            text: "The investigation proposed a change that was not offered (see the activity \
                   log). It did not say that nothing needs doing."
                .to_owned(),
        });
        incident.state = IncidentState::WaitingOnYou {
            question: "The investigation proposed a change the engine did not offer. Read the \
                       diagnosis and decide, or press Investigate again."
                .to_owned(),
        };
    } else {
        incident.timeline.push(TimelineEntry {
            at: now,
            kind: TimelineKind::Closed,
            who: Subject::Twin,
            text: "The investigation found nothing to change. Reason recorded in the diagnosis."
                .to_owned(),
        });
        incident.state = IncidentState::NoActionNeeded {
            reason: NoAction::Investigated,
        };
    }
}

/// Ends a running investigation that did not produce a diagnosis: restores the incident's state
/// and says why in the log. A no-op when it already ended. `ModelUnreachable` is set only here,
/// from a press that got no answer (the twin never probes the provider).
pub(crate) fn abort(
    data: &mut TwinData,
    id: IncidentId,
    now: SystemTime,
    why: &AssistantError,
    host: &str,
) {
    let Some(prior) = data.investigating.remove(&id) else {
        return;
    };
    let context = match data.incidents.get_mut(&id) {
        Some(incident) => {
            incident.state = prior;
            incident.context.clone()
        }
        None => return,
    };
    let text = match why {
        AssistantError::Cancelled => "Investigation stopped. Nothing was written.".to_owned(),
        AssistantError::Locked => {
            "Investigation cancelled: the app locked. Nothing was written.".to_owned()
        }
        AssistantError::Unreachable { .. }
        | AssistantError::ProviderFailed { .. }
        | AssistantError::RateLimited { .. }
        | AssistantError::KeyRejected { .. } => {
            data.model_unreachable = Some(now);
            format!(
                "The model request to {host} did not get an answer (you pressed Investigate). Not retried."
            )
        }
        AssistantError::NoProvider
        | AssistantError::CutOff
        | AssistantError::RoundLimit
        | AssistantError::WrongContext => {
            "The investigation ended without a diagnosis. Nothing was written.".to_owned()
        }
    };
    data.note(
        now,
        Subject::Twin,
        ActivityKind::Skipped,
        &context,
        Some(id),
        text,
    );
}
