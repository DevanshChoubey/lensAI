//! The counting half of the Overview: stat cards and the "Objects by kind" table, worked out from
//! the latest results of the watches (rule C5). Never 0 for "not yet known" (rule A1).

use super::derived::Input;
use lensai_core::{
    Cell, Count, CountState, DeploymentRow, KindCount, KindList, KindRow, NodeReady, NodeRow,
    PodPhase, PodRow, QueryErrorKind, QueryResult, ResourceKind, ResultScope, SecretRow, Snapshot,
    Tone,
};
use std::collections::BTreeMap;

/// What an input says about a count: how far to trust it, and the list when there is one.
pub(super) fn state_of<'a, T>(
    input: &Input<'a, T>,
    narrowed: bool,
) -> (CountState, Option<&'a Snapshot<Vec<T>>>) {
    match input {
        Input::NotWatched | Input::Connecting => (CountState::Loading, None),
        Input::Result(QueryResult::Value(snapshot)) => {
            let partial = narrowed || matches!(snapshot.scope, ResultScope::Partial { .. });
            let state = if partial {
                CountState::Partial
            } else {
                CountState::Counted
            };
            (state, Some(snapshot))
        }
        Input::Result(QueryResult::Unsupported { .. }) => (CountState::Failed, None),
        Input::Result(QueryResult::Error(error)) => match error.kind {
            QueryErrorKind::Forbidden => (CountState::Forbidden, None),
            QueryErrorKind::NotServed
            | QueryErrorKind::ConnectionFailed
            | QueryErrorKind::AuthExpired
            | QueryErrorKind::BadKubeconfig
            | QueryErrorKind::Conflict
            | QueryErrorKind::Refused
            | QueryErrorKind::Unsupported
            | QueryErrorKind::Other => (CountState::Failed, None),
        },
    }
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A card with no number, only why.
fn no_number(state: CountState) -> Count {
    Count {
        have: None,
        of: None,
        state,
        unmet: Vec::new(),
        tone: Tone::Idle,
    }
}

/// A count with its numbers. The tone: `Ok` for a complete count with nothing unmet, `shortfall`
/// for a complete count with something unmet (the mock paints nodes and pods red, deployments
/// amber), `Idle` for a lower bound: no verdict.
fn counted(
    state: CountState,
    have: usize,
    of: usize,
    unmet: Vec<String>,
    shortfall: Tone,
) -> Count {
    let tone = match state {
        CountState::Counted if unmet.is_empty() => Tone::Ok,
        CountState::Counted => shortfall,
        CountState::Partial | CountState::Loading | CountState::Forbidden | CountState::Failed => {
            Tone::Idle
        }
    };
    Count {
        have: Some(to_u32(have)),
        of: Some(to_u32(of)),
        state,
        unmet,
        tone,
    }
}

/// Runs `f` over the rows when there are any; otherwise a card with no number.
fn card<T>(
    input: &Input<'_, T>,
    narrowed: bool,
    f: impl FnOnce(CountState, &[T]) -> Count,
) -> Count {
    match state_of(input, narrowed) {
        (state, Some(snapshot)) => f(state, &snapshot.value),
        (state, None) => no_number(state),
    }
}

/// Nodes whose `Ready` condition is `True`, out of all; `unmet` names the others.
pub(super) fn nodes_ready(input: &Input<'_, NodeRow>) -> Count {
    card(input, false, |state, rows| {
        let mut unmet: Vec<String> = rows
            .iter()
            .filter(|n| n.ready != NodeReady::Ready)
            .map(|n| n.name.clone())
            .collect();
        unmet.sort();
        counted(
            state,
            rows.len() - unmet.len(),
            rows.len(),
            unmet,
            Tone::Bad,
        )
    })
}

/// Whether a pod is running with every container ready.
fn is_running_ready(pod: &PodRow) -> bool {
    matches!(pod.phase, PodPhase::Running)
        && pod.status == "Running"
        && pod.ready.ready == pod.ready.total
}

/// Whether a pod counts as not ready in the Overview's kinds table and the sidebar's red count:
/// not running with every container ready, and not a finished (`Succeeded`) pod.
pub(super) fn pod_not_ready(pod: &PodRow) -> bool {
    !matches!(pod.phase, PodPhase::Succeeded) && !is_running_ready(pod)
}

/// Pods running with every container ready, out of all pods; `unmet` counts the others by
/// status word (`3 CrashLoopBackOff`), most first.
pub(super) fn pods_running(input: &Input<'_, PodRow>, narrowed: bool) -> Count {
    card(input, narrowed, |state, rows| {
        let mut words: BTreeMap<&str, usize> = BTreeMap::new();
        for pod in rows.iter().filter(|p| !is_running_ready(p)) {
            *words.entry(pod.status.as_str()).or_insert(0) += 1;
        }
        let mut ranked: Vec<(&str, usize)> = words.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let unmet_pods: usize = ranked.iter().map(|(_, n)| *n).sum();
        let unmet = ranked.iter().map(|(w, n)| format!("{n} {w}")).collect();
        counted(state, rows.len() - unmet_pods, rows.len(), unmet, Tone::Bad)
    })
}

/// Deployments whose available replicas reach the desired replicas, out of all.
pub(super) fn deployments_available(input: &Input<'_, DeploymentRow>, narrowed: bool) -> Count {
    card(input, narrowed, |state, rows| {
        let mut unmet: Vec<String> = rows
            .iter()
            .filter(|d| d.available < d.desired)
            .map(|d| d.name.clone())
            .collect();
        unmet.sort();
        counted(
            state,
            rows.len() - unmet.len(),
            rows.len(),
            unmet,
            Tone::Warn,
        )
    })
}

/// How many rows of a generic list are not ready, from the list's readiness cell (a
/// [`Cell::Count`]). `None` for a list without readiness, and when any row's cell is not a count
/// (the figure would be a guess).
fn kind_not_ready(list: KindList, rows: &[KindRow]) -> Option<u32> {
    let column = list.readiness_column()?;
    let mut n = 0_usize;
    for row in rows {
        match row.cells.get(column) {
            Some(Cell::Count { have, want, .. }) => n += usize::from(have < want),
            Some(
                Cell::Text(_)
                | Cell::Status { .. }
                | Cell::Time(_)
                | Cell::Duration(_)
                | Cell::Number(_)
                | Cell::None
                | Cell::Unknown { .. },
            )
            | None => return None,
        }
    }
    Some(to_u32(n))
}

fn entry(
    kind: ResourceKind,
    state: CountState,
    len: Option<usize>,
    not_ready: Option<u32>,
) -> KindCount {
    let known = len.is_some();
    KindCount {
        kind,
        count: len.map(to_u32),
        not_ready: not_ready.filter(|_| known),
        state,
        not_ready_tone: match not_ready.filter(|_| known) {
            Some(n) if n > 0 => Tone::Bad,
            Some(_) | None => Tone::Idle,
        },
    }
}

/// The kind rows that are not a generic list: pods, deployments and secrets.
pub(super) fn pods_entry(input: &Input<'_, PodRow>, narrowed: bool) -> KindCount {
    let (state, snapshot) = state_of(input, narrowed);
    let not_ready = snapshot.map(|s| to_u32(s.value.iter().filter(|p| pod_not_ready(p)).count()));
    entry(
        ResourceKind::Pod,
        state,
        snapshot.map(|s| s.value.len()),
        not_ready,
    )
}

/// The deployments row of the table.
pub(super) fn deployments_entry(input: &Input<'_, DeploymentRow>, narrowed: bool) -> KindCount {
    let (state, snapshot) = state_of(input, narrowed);
    let not_ready =
        snapshot.map(|s| to_u32(s.value.iter().filter(|d| d.available < d.desired).count()));
    entry(
        ResourceKind::Deployment,
        state,
        snapshot.map(|s| s.value.len()),
        not_ready,
    )
}

/// The secrets row of the table: a count, no readiness.
pub(super) fn secrets_entry(input: &Input<'_, SecretRow>, narrowed: bool) -> KindCount {
    let (state, snapshot) = state_of(input, narrowed);
    entry(
        ResourceKind::Secret,
        state,
        snapshot.map(|s| s.value.len()),
        None,
    )
}

/// The row of one generic list. A list the screen did not open is `Loading`.
pub(super) fn list_entry(
    kind: ResourceKind,
    list: KindList,
    source: Option<(&Input<'_, KindRow>, bool)>,
) -> KindCount {
    let Some((input, narrowed)) = source else {
        return entry(kind, CountState::Loading, None, None);
    };
    let (state, snapshot) = state_of(input, narrowed);
    entry(
        kind,
        state,
        snapshot.map(|s| s.value.len()),
        snapshot.and_then(|s| kind_not_ready(list, &s.value)),
    )
}
