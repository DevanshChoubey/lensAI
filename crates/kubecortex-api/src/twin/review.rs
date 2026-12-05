//! A twin proposal's life after the diagnosis: the checks before review, Decline, and the record
//! of what the user approved and what ran. Nothing here executes anything: the change runs only
//! through `Api::confirm` or `Api::run_helm_op`, with a `Confirmation` only a person's click makes
//! (rules A4, A10). These functions run after that, to write down what happened.

use super::data::{Registered, TwinData};
use super::memory::has_secret;
use kubecortex_core::{
    ActionOutcome, ActivityKind, ApprovalRecord, BoundTo, ContextId, Decision, HelmOutcome,
    IncidentId, IncidentState, Origin, ProposalStatus, Subject, TimelineEntry, TimelineKind,
    TwinError,
};
use std::time::{Duration, SystemTime};

/// A declined proposal is not offered again for this long (P: the plan's 24 hours).
const SUPPRESS: Duration = Duration::from_hours(24);
/// After an approved change the twin watches for a repeat for this long (P: the mock's re-check).
const WATCH: Duration = Duration::from_hours(1);

/// What the checks before review found.
pub(crate) enum Checked {
    /// The registered proposal to prepare.
    Ready(Box<Registered>),
    /// The proposal is on another context than the one open: switch first.
    WrongContext(ContextId),
    /// Not opened, with the reason.
    Refused(String),
}

fn refused(reason: &str) -> Checked {
    Checked::Refused(reason.to_owned())
}

/// The checks `review_proposal` makes (Wave 7), for a proposal the twin made: this session's
/// engine made it, it is still ready, the context is the one open and has not changed since.
pub(crate) fn check(
    data: &TwinData,
    id: IncidentId,
    current: &ContextId,
    epoch_now: impl Fn(&ContextId) -> u64,
) -> Checked {
    let Some(incident) = data.incidents.get(&id) else {
        return refused("there is no such incident");
    };
    let Some(held) = &incident.proposal else {
        return refused("this incident has no proposal");
    };
    match &held.status {
        ProposalStatus::Ready => {}
        ProposalStatus::OutOfDate { reason } => {
            return Checked::Refused(format!("the proposal is out of date: {reason}"));
        }
        ProposalStatus::Declined { .. } => return refused("the proposal was declined"),
    }
    let Some(entry) = data
        .registry
        .get(&held.proposal.id)
        .filter(|e| e.proposal == held.proposal && e.incident == id)
    else {
        return refused("this session's twin did not make that proposal");
    };
    if &held.proposal.context != current {
        return Checked::WrongContext(held.proposal.context.clone());
    }
    if epoch_now(&held.proposal.context) != entry.epoch {
        return refused(
            "the context or namespace changed after this was proposed, so it is not offered",
        );
    }
    Checked::Ready(Box::new(entry.clone()))
}

/// The object moved after the proposal: Approve is off and Investigate again is offered.
pub(crate) fn out_of_date(data: &mut TwinData, id: IncidentId, now: SystemTime, reason: &str) {
    let Some(incident) = data.incidents.get_mut(&id) else {
        return;
    };
    let Some(held) = incident.proposal.as_mut() else {
        return;
    };
    held.status = ProposalStatus::OutOfDate {
        reason: reason.to_owned(),
    };
    let context = incident.context.clone();
    data.note(now, Subject::Engine, ActivityKind::Skipped, &context, Some(id), "The proposal is out of date: the object changed after it was proposed. Nothing was prepared.");
}

/// Decline: needs a reason, suppresses the same proposal for 24 hours and keeps watching.
pub(crate) fn decline(
    data: &mut TwinData,
    id: IncidentId,
    now: SystemTime,
    reason: &str,
) -> Result<(), TwinError> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(TwinError::Refused {
            reason: "a decline needs a reason".to_owned(),
        });
    }
    if has_secret(reason) {
        return Err(TwinError::Refused {
            reason: "the reason looks like it holds a credential, so it is not stored".to_owned(),
        });
    }
    let incident = data
        .incidents
        .get_mut(&id)
        .ok_or(TwinError::UnknownIncident(id))?;
    let Some(held) = incident.proposal.as_mut() else {
        return Err(TwinError::Refused {
            reason: "this incident has no proposal".to_owned(),
        });
    };
    match held.status {
        ProposalStatus::Ready | ProposalStatus::OutOfDate { .. } => {}
        ProposalStatus::Declined { .. } => {
            return Err(TwinError::Refused {
                reason: "the proposal was already declined".to_owned(),
            });
        }
    }
    held.status = ProposalStatus::Declined {
        reason: reason.to_owned(),
        at: now,
    };
    let (proposal, context, namespace) = (
        held.proposal.id,
        incident.context.clone(),
        incident.namespace.clone(),
    );
    incident.suppressed_until = Some(now + SUPPRESS);
    incident.state = IncidentState::Monitoring {
        until: now + SUPPRESS,
    };
    incident.timeline.push(TimelineEntry {
        at: now,
        kind: TimelineKind::Declined,
        who: Subject::Local,
        text: format!("Declined by you: {reason}"),
    });
    let record = ApprovalRecord {
        id: data.next_approval,
        incident: id,
        proposal,
        origin: Origin::Twin { incident: id },
        decided_by: Subject::Local,
        decision: Decision::Declined {
            reason: reason.to_owned(),
        },
        bound: BoundTo {
            context: context.clone(),
            namespace,
            version: None,
        },
        at: now,
        result: None,
    };
    data.next_approval += 1;
    data.approvals.push(record);
    data.note(
        now,
        Subject::Local,
        ActivityKind::Did,
        &context,
        Some(id),
        format!("Declined the proposal for {id}."),
    );
    Ok(())
}

/// How a confirmed change ended, as far as the record goes.
pub(crate) enum Ended {
    /// It ran.
    Done(String),
    /// Some of it ran.
    Partial(String),
    /// The object moved; nothing ran.
    Conflict(String),
    /// It failed; the reason went to the dialog, not the log.
    Failed,
    /// The gate refused before any call: no approval is recorded.
    Cancelled,
}

impl From<&ActionOutcome> for Ended {
    fn from(outcome: &ActionOutcome) -> Self {
        match outcome {
            ActionOutcome::Done { summary } => Self::Done(summary.clone()),
            ActionOutcome::Partial { done, .. } => Self::Partial(done.clone()),
            ActionOutcome::Conflict { .. } => Self::Conflict(
                "the object changed after it was shown; nothing was applied".to_owned(),
            ),
            ActionOutcome::Cancelled { .. } => Self::Cancelled,
            ActionOutcome::Failed(_) => Self::Failed,
        }
    }
}

impl From<&HelmOutcome> for Ended {
    fn from(outcome: &HelmOutcome) -> Self {
        match outcome {
            HelmOutcome::Done { summary, .. } => Self::Done(summary.clone()),
            HelmOutcome::Conflict(c) => Self::Conflict(format!(
                "the release moved from revision {} to {}; nothing was applied",
                c.bound, c.now
            )),
            HelmOutcome::Cancelled { .. } => Self::Cancelled,
            HelmOutcome::Failed { .. } => Self::Failed,
        }
    }
}

/// Writes down an approved change and how it ended. Called by `confirm` and `run_helm_op` when
/// the plan's origin is the twin; changes nothing in the cluster.
pub(crate) fn record_outcome(
    data: &mut TwinData,
    id: IncidentId,
    now: SystemTime,
    bound: BoundTo,
    ended: &Ended,
) {
    let result = match ended {
        Ended::Cancelled => return,
        Ended::Done(text) | Ended::Partial(text) | Ended::Conflict(text) => text.clone(),
        Ended::Failed => "the change failed".to_owned(),
    };
    let Some(incident) = data.incidents.get_mut(&id) else {
        return;
    };
    let proposal = incident.proposal.as_ref().map(|p| p.proposal.id);
    let context = incident.context.clone();
    incident.timeline.push(TimelineEntry {
        at: now,
        kind: TimelineKind::Approved,
        who: Subject::Local,
        text: "Approved by you.".to_owned(),
    });
    let applied = matches!(ended, Ended::Done(_) | Ended::Partial(_));
    if applied {
        incident.timeline.push(TimelineEntry {
            at: now,
            kind: TimelineKind::Applied,
            who: Subject::Engine,
            text: format!("Applied: {result}"),
        });
        incident.state = IncidentState::Monitoring { until: now + WATCH };
    } else {
        incident.timeline.push(TimelineEntry {
            at: now,
            kind: TimelineKind::Waiting,
            who: Subject::Engine,
            text: format!("Not applied: {result}."),
        });
    }
    if let Some(proposal) = proposal {
        let record = ApprovalRecord {
            id: data.next_approval,
            incident: id,
            proposal,
            origin: Origin::Twin { incident: id },
            decided_by: Subject::Local,
            decision: Decision::Approved,
            bound,
            at: now,
            result: Some(result.clone()),
        };
        data.next_approval += 1;
        data.approvals.push(record);
    }
    let text = if applied {
        format!("Applied approved change for {id}: {result}. Approved by you.")
    } else {
        format!("Approved change for {id} was not applied: {result}.")
    };
    data.note(
        now,
        Subject::Local,
        ActivityKind::Did,
        &context,
        Some(id),
        text,
    );
}
