//! What Twin home and the chrome draw, worked out here and only here (rule C5): the one badge,
//! the conditions behind it, the rail count, the shift summary.

use super::data::TwinData;
use kubecortex_core::{
    AssistantStatus, BudgetScope, Decision, Finding, FindingFilter, Freshness, Incident,
    IncidentState, NotCheckedReason, OpenCount, ShiftSummary, TwinBadge, TwinCondition,
    TwinFindings, TwinRun, TwinSeverity, TwinView, WatchRow, WatchState,
};
use std::time::SystemTime;

/// The incident counts as open until it is closed or needed no action.
pub(crate) fn is_open(incident: &Incident) -> bool {
    match incident.state {
        IncidentState::New
        | IncidentState::Investigating
        | IncidentState::ProposalReady
        | IncidentState::WaitingOnYou { .. }
        | IncidentState::Monitoring { .. }
        | IncidentState::Reopened => true,
        IncidentState::NoActionNeeded { .. } | IncidentState::Closed => false,
    }
}

pub(crate) fn open_count(data: &TwinData) -> OpenCount {
    let open: Vec<&Incident> = data.incidents.values().filter(|i| is_open(i)).collect();
    OpenCount {
        total: count(open.len()),
        high: count(
            open.iter()
                .filter(|i| i.severity == TwinSeverity::High)
                .count(),
        ),
    }
}

/// Every active condition, sorted for the banner.
pub(crate) fn conditions(
    data: &TwinData,
    model_ready: bool,
    now: SystemTime,
) -> Vec<TwinCondition> {
    let mut out = Vec::new();
    for (context, since) in &data.stale {
        out.push(TwinCondition::ContextStale {
            context: context.clone(),
            since: *since,
        });
    }
    if let Some(since) = data.model_unreachable {
        out.push(TwinCondition::ModelUnreachable { since });
    }
    for policy in data.policy.contexts.iter().filter(|c| c.watched) {
        if data.budget_used(&policy.context, now).is_some() {
            out.push(TwinCondition::BudgetUsed {
                scope: BudgetScope::Context(policy.context.clone()),
            });
        }
        if let Some(why) = &policy.blocked {
            out.push(TwinCondition::ContextNotWatchable {
                context: policy.context.clone(),
                why: why.clone(),
            });
        }
    }
    if !model_ready {
        out.push(TwinCondition::NoModel);
    }
    out
}

/// The one badge: Paused, `NotStarted`, `ContextStale`, `ModelUnreachable`, `BudgetUsed`, `NoModel`,
/// Running (the plan's precedence).
pub(crate) fn badge(run: TwinRun, conditions: &[TwinCondition]) -> TwinBadge {
    let has = |f: fn(&TwinCondition) -> bool| conditions.iter().any(f);
    match run {
        TwinRun::Paused => return TwinBadge::Paused,
        TwinRun::NotStarted => return TwinBadge::NotStarted,
        TwinRun::Running => {}
    }
    if has(|c| matches!(c, TwinCondition::ContextStale { .. })) {
        TwinBadge::ContextStale
    } else if has(|c| matches!(c, TwinCondition::ModelUnreachable { .. })) {
        TwinBadge::ModelUnreachable
    } else if has(|c| matches!(c, TwinCondition::BudgetUsed { .. })) {
        TwinBadge::BudgetUsed
    } else if has(|c| matches!(c, TwinCondition::NoModel)) {
        TwinBadge::NoModel
    } else {
        TwinBadge::Running
    }
}

fn shift(data: &TwinData) -> ShiftSummary {
    let since = data.session_start;
    let after = |at: SystemTime| since.is_none_or(|s| at >= s);
    let opened = count(data.incidents.values().filter(|i| after(i.opened)).count());
    let closed_no_action = count(
        data.incidents
            .values()
            .filter(|i| after(i.opened))
            .filter(|i| matches!(i.state, IncidentState::NoActionNeeded { .. }))
            .count(),
    );
    let approved = data
        .approvals
        .iter()
        .filter(|a| matches!(a.decision, Decision::Approved))
        .map(|a| match &a.result {
            Some(result) => format!("{}: {result}", a.incident),
            None => format!("{}: approved", a.incident),
        })
        .collect();
    let needs_you = data
        .incidents
        .values()
        .filter(|i| {
            matches!(
                i.state,
                IncidentState::ProposalReady | IncidentState::WaitingOnYou { .. }
            )
        })
        .map(|i| i.id)
        .collect();
    ShiftSummary {
        since,
        gaps: data.gaps.clone(),
        opened,
        closed_no_action,
        approved,
        needs_you,
    }
}

fn watching(data: &TwinData, now: SystemTime) -> Vec<WatchRow> {
    let _ = now;
    data.policy
        .contexts
        .iter()
        .filter(|c| c.watched || c.blocked.is_some())
        .map(|c| {
            let state = if let Some(why) = &c.blocked {
                WatchState::Cannot(why.clone())
            } else {
                match data.run {
                    TwinRun::Running => WatchState::Watching(match data.stale.get(&c.context) {
                        Some(since) => Freshness::Stale { since: *since },
                        None => Freshness::Live,
                    }),
                    TwinRun::NotStarted | TwinRun::Paused => WatchState::NotWatching,
                }
            };
            WatchRow {
                context: c.context.clone(),
                state,
            }
        })
        .collect()
}

pub(crate) fn build(
    data: &TwinData,
    model: AssistantStatus,
    model_ready: bool,
    now: SystemTime,
) -> TwinView {
    let conditions = conditions(data, model_ready, now);
    let badge = badge(data.run, &conditions);
    let primary = data
        .policy
        .contexts
        .iter()
        .find(|c| c.watched)
        .or_else(|| data.policy.contexts.first())
        .map(|c| c.context.clone());
    let (budget, meters) = match &primary {
        Some(context) => (data.budget_of(context), data.meters(context, now)),
        None => (kubecortex_core::Budget::default(), Vec::new()),
    };
    let not_investigated = count(
        data.incidents
            .values()
            .filter(|i| matches!(i.state, IncidentState::New))
            .count(),
    );
    TwinView {
        run: data.run,
        badge,
        conditions,
        last_ran: data.last_ran,
        current: data.run == TwinRun::Running && data.stale.is_empty(),
        open: open_count(data),
        investigating: data.investigating.keys().copied().collect(),
        not_investigated,
        watching: watching(data, now),
        model,
        budget,
        meters,
        shift: shift(data),
        routine: data.routine.clone(),
        issues: data.issues.clone(),
        recent: data.activity.iter().take(5).cloned().collect(),
    }
}

/// Findings, with the freshness of a stale context's rows marked and the list's `current` flag.
pub(crate) fn findings(data: &TwinData, filter: &FindingFilter) -> TwinFindings {
    let mut list: Vec<Finding> = data
        .findings
        .values()
        .filter(|f| filter.context.as_ref().is_none_or(|c| &f.context == c))
        .filter(|f| filter.detector.is_none_or(|d| f.detector == d))
        .cloned()
        .map(|mut f| {
            if let Some(since) = data.stale.get(&f.context) {
                f.freshness = Freshness::Stale { since: *since };
            }
            f
        })
        .collect();
    list.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.context.cmp(&b.context))
            .then_with(|| a.key.cmp(&b.key))
    });
    TwinFindings {
        findings: list,
        current: data.run == TwinRun::Running && data.stale.is_empty(),
    }
}

/// Why a coverage row is not checked while the twin is idle.
pub(crate) fn idle_reason(run: TwinRun) -> Option<NotCheckedReason> {
    match run {
        TwinRun::NotStarted => Some(NotCheckedReason::NotStarted),
        TwinRun::Paused => Some(NotCheckedReason::Paused),
        TwinRun::Running => None,
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
