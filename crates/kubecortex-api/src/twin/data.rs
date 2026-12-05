//! The twin's state in memory: what the engine holds between frames. One lock, short sections,
//! never held across an `.await` (rule D1). Everything the screens draw is derived from it by
//! the functions in `view.rs` (rule C5).

use kubecortex_core::{
    ActivityEntry, ActivityKind, ApprovalRecord, Budget, BudgetUse, BudgetWhich, ContextId,
    Coverage, Finding, FindingKey, Incident, IncidentId, IncidentState, MemorySnapshot, Meter,
    Proposal, ProposalId, RoutineCheck, Subject, TwinIssue, TwinPolicy, TwinRun, WatchGap,
};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

/// A proposal the twin made, with what its review checks it against (rule A5).
#[derive(Debug, Clone)]
pub(crate) struct Registered {
    pub proposal: Proposal,
    pub incident: IncidentId,
    pub epoch: u64,
    pub seen_revision: Option<i64>,
}

/// One investigation the user pressed, for the budget counters.
#[derive(Debug, Clone)]
pub(crate) struct Spend {
    pub context: ContextId,
    pub at: SystemTime,
    pub tokens: Option<u64>,
}

/// Everything the twin knows.
#[derive(Debug)]
pub(crate) struct TwinData {
    pub run: TwinRun,
    pub last_ran: Option<SystemTime>,
    pub paused_at: Option<SystemTime>,
    pub session_start: Option<SystemTime>,
    pub incidents: BTreeMap<IncidentId, Incident>,
    pub findings: BTreeMap<FindingKey, Finding>,
    pub coverage: Vec<Coverage>,
    pub memory: MemorySnapshot,
    /// Newest first.
    pub activity: Vec<ActivityEntry>,
    pub approvals: Vec<ApprovalRecord>,
    pub policy: TwinPolicy,
    pub spend: Vec<Spend>,
    pub stale: BTreeMap<ContextId, SystemTime>,
    pub model_unreachable: Option<SystemTime>,
    pub routine: Vec<RoutineCheck>,
    pub gaps: Vec<WatchGap>,
    pub issues: Vec<TwinIssue>,
    /// Running investigations, with the state each incident returns to if it does not finish.
    pub investigating: BTreeMap<IncidentId, IncidentState>,
    pub registry: BTreeMap<ProposalId, Registered>,
    pub next_item: u64,
    pub next_approval: u64,
}

impl Default for TwinData {
    fn default() -> Self {
        Self {
            run: TwinRun::NotStarted,
            last_ran: None,
            paused_at: None,
            session_start: None,
            incidents: BTreeMap::new(),
            findings: BTreeMap::new(),
            coverage: Vec::new(),
            memory: MemorySnapshot::default(),
            activity: Vec::new(),
            approvals: Vec::new(),
            policy: TwinPolicy {
                contexts: Vec::new(),
            },
            spend: Vec::new(),
            stale: BTreeMap::new(),
            model_unreachable: None,
            routine: Vec::new(),
            gaps: Vec::new(),
            issues: Vec::new(),
            investigating: BTreeMap::new(),
            registry: BTreeMap::new(),
            next_item: 1,
            next_approval: 1,
        }
    }
}

/// Locks `m`, recovering a poisoned lock (a panicked task must not freeze the UI).
pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

const HOUR: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

impl TwinData {
    /// Adds a line to the activity log, newest first.
    pub(crate) fn note(
        &mut self,
        at: SystemTime,
        who: Subject,
        kind: ActivityKind,
        context: &ContextId,
        incident: Option<IncidentId>,
        text: impl Into<String>,
    ) {
        self.activity.insert(
            0,
            ActivityEntry {
                at,
                who,
                kind,
                context: context.clone(),
                incident,
                text: text.into(),
            },
        );
    }

    /// The budget of `context`: its policy's, or the default.
    pub(crate) fn budget_of(&self, context: &ContextId) -> Budget {
        self.policy
            .contexts
            .iter()
            .find(|c| &c.context == context)
            .map_or_else(Budget::default, |c| c.budget)
    }

    fn within(&self, context: &ContextId, now: SystemTime, span: Duration) -> Vec<&Spend> {
        self.spend
            .iter()
            .filter(|s| &s.context == context)
            .filter(|s| now.duration_since(s.at).is_ok_and(|age| age < span))
            .collect()
    }

    /// Which budget, if any, is used up for `context` at `now`.
    pub(crate) fn budget_used(&self, context: &ContextId, now: SystemTime) -> Option<BudgetWhich> {
        let budget = self.budget_of(context);
        let hour = self.within(context, now, HOUR).len() as u64;
        if hour >= u64::from(budget.investigations_per_hour) {
            return Some(BudgetWhich::PerHour);
        }
        let day = self.within(context, now, DAY);
        if day.len() as u64 >= u64::from(budget.investigations_per_day) {
            return Some(BudgetWhich::PerDay);
        }
        let cap = budget.tokens_per_day?;
        let used: u64 = day.iter().filter_map(|s| s.tokens).sum();
        (used >= cap).then_some(BudgetWhich::Tokens)
    }

    /// The meters for `context`.
    pub(crate) fn meters(&self, context: &ContextId, now: SystemTime) -> Vec<BudgetUse> {
        let budget = self.budget_of(context);
        let hour = self.within(context, now, HOUR).len() as u64;
        let day = self.within(context, now, DAY);
        let mut meters = vec![
            (
                BudgetWhich::PerDay,
                Meter::Count {
                    used: day.len() as u64,
                    limit: u64::from(budget.investigations_per_day),
                },
            ),
            (
                BudgetWhich::PerHour,
                Meter::Count {
                    used: hour,
                    limit: u64::from(budget.investigations_per_hour),
                },
            ),
        ];
        if let Some(cap) = budget.tokens_per_day {
            let reported = day.iter().any(|s| s.tokens.is_some());
            let meter = if reported || day.is_empty() {
                Meter::Count {
                    used: day.iter().filter_map(|s| s.tokens).sum(),
                    limit: cap,
                }
            } else {
                Meter::NotReported
            };
            meters.push((BudgetWhich::Tokens, meter));
        }
        meters
            .into_iter()
            .map(|(which, meter)| BudgetUse {
                context: context.clone(),
                which,
                meter,
            })
            .collect()
    }
}
