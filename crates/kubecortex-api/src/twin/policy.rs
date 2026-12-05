//! Policies: what the twin watches and what each context may spend. In memory for step 0; the
//! settings keys (`twin.watched`, `twin.namespaces`, `twin.budget.*`) are task E8's. The switches
//! the mock draws disabled have no setting at all (rules D6, A10).

use super::data::TwinData;
use kubecortex_core::{ActivityKind, Budget, PolicyChange, Subject, TwinError, TwinPolicy};
use std::time::SystemTime;

/// The most any budget limit may be set to. Engine choices, not provenance-backed numbers: they
/// only bound a typo (pending: the owner may change them).
const MAX_PER_HOUR: u32 = 60;
const MAX_PER_DAY: u32 = 500;
const MAX_TOOL_CALLS: u32 = 100;
const MAX_MINUTES: u32 = 60;

fn refused(reason: &str) -> TwinError {
    TwinError::Refused {
        reason: reason.to_owned(),
    }
}

fn check_budget(budget: &Budget) -> Result<(), TwinError> {
    let in_range = |value: u32, max: u32| (1..=max).contains(&value);
    if !in_range(budget.investigations_per_hour, MAX_PER_HOUR) {
        return Err(refused("investigations per hour: between 1 and 60"));
    }
    if !in_range(budget.investigations_per_day, MAX_PER_DAY) {
        return Err(refused("investigations per day: between 1 and 500"));
    }
    if !in_range(budget.tool_calls, MAX_TOOL_CALLS) {
        return Err(refused("tool calls per investigation: between 1 and 100"));
    }
    if !in_range(budget.minutes, MAX_MINUTES) {
        return Err(refused("minutes per investigation: between 1 and 60"));
    }
    if budget.tokens_per_day == Some(0) {
        return Err(refused("tokens per day: at least 1, or no limit"));
    }
    Ok(())
}

/// Applies `change`. A context or namespace that cannot be watched (signed out, forbidden) is
/// refused, not silently ignored; turning a switch on starts nothing (rule D6).
pub(crate) fn apply(
    data: &mut TwinData,
    now: SystemTime,
    change: PolicyChange,
) -> Result<TwinPolicy, TwinError> {
    let (context, what) = match &change {
        PolicyChange::WatchContext { context, watched } => (
            context.clone(),
            format!(
                "{} {context}.",
                if *watched {
                    "Watching"
                } else {
                    "Stopped watching"
                }
            ),
        ),
        PolicyChange::WatchNamespace {
            context,
            namespace,
            watched,
        } => (
            context.clone(),
            format!(
                "{} namespace {namespace} of {context}.",
                if *watched {
                    "Watching"
                } else {
                    "Stopped watching"
                }
            ),
        ),
        PolicyChange::SetBudget { context, .. } => {
            (context.clone(), format!("Changed the budget of {context}."))
        }
    };
    let entry = data
        .policy
        .contexts
        .iter_mut()
        .find(|c| c.context == context)
        .ok_or_else(|| refused("no such context"))?;
    match change {
        PolicyChange::WatchContext { watched, .. } => {
            if watched && let Some(why) = &entry.blocked {
                return Err(refused(&why.text()));
            }
            entry.watched = watched;
        }
        PolicyChange::WatchNamespace {
            namespace, watched, ..
        } => {
            let ns = entry
                .namespaces
                .iter_mut()
                .find(|n| n.name == namespace)
                .ok_or_else(|| refused("no such namespace"))?;
            if watched && let Some(why) = &ns.blocked {
                return Err(refused(&why.text()));
            }
            ns.watched = watched;
        }
        PolicyChange::SetBudget { budget, .. } => {
            check_budget(&budget)?;
            entry.budget = budget;
        }
    }
    data.note(
        now,
        Subject::Local,
        ActivityKind::Noted,
        &context,
        None,
        what,
    );
    Ok(data.policy.clone())
}
