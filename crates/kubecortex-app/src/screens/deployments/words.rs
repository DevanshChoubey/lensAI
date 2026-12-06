//! The words and colours of a deployment row: the rollout pill, the strategy, the images. The
//! rollout state is the row's (`DeploymentRow::rollout`, worked out in `kubecortex-core` from the
//! conditions, rule C5); this only names it and picks a colour, exhaustively (rule A3).

use crate::screens::PillTone;
use kubecortex_core::{DeploymentRow, DeploymentStrategy, RolloutState};

/// How a rollout state is coloured: finished is ok, moving is waiting, stuck and failing are bad,
/// and a state the app has no word for is neutral.
pub(super) fn rollout_tone(rollout: &RolloutState) -> PillTone {
    match rollout {
        RolloutState::Complete => PillTone::Ok,
        RolloutState::InProgress => PillTone::Warn,
        RolloutState::Stalled | RolloutState::ReplicaFailure { .. } => PillTone::Bad,
        RolloutState::Other(_) | RolloutState::Unknown => PillTone::Idle,
    }
}

/// The words on the rollout pill. A paused deployment says so, because a paused rollout does not
/// move whatever its conditions last said.
pub(super) fn rollout_label(row: &DeploymentRow) -> String {
    let word = match &row.rollout {
        RolloutState::Complete => "Complete".to_owned(),
        RolloutState::InProgress => "In progress".to_owned(),
        RolloutState::Stalled => "Stalled".to_owned(),
        RolloutState::ReplicaFailure { .. } => "Replica failure".to_owned(),
        RolloutState::Other(reason) => reason.clone(),
        RolloutState::Unknown => "Unknown".to_owned(),
    };
    if row.paused {
        format!("{word}, paused")
    } else {
        word
    }
}

/// What the pill's hover says when the state carries a reason of its own.
pub(super) fn rollout_detail(rollout: &RolloutState) -> Option<String> {
    match rollout {
        RolloutState::ReplicaFailure { reason } => Some(format!("ReplicaFailure: {reason}")),
        RolloutState::Unknown => {
            Some("The deployment reports no Progressing condition.".to_owned())
        }
        RolloutState::Complete
        | RolloutState::InProgress
        | RolloutState::Stalled
        | RolloutState::Other(_) => None,
    }
}

/// The strategy's name for the list.
pub(super) fn strategy_name(strategy: &DeploymentStrategy) -> String {
    match strategy {
        DeploymentStrategy::RollingUpdate { .. } => "RollingUpdate".to_owned(),
        DeploymentStrategy::Recreate => "Recreate".to_owned(),
        DeploymentStrategy::Other(other) => other.clone(),
    }
}

/// The strategy with its limits, for the detail panel (the mock's "`RollingUpdate`, 25% surge, 25%
/// unavailable").
pub(super) fn strategy_long(strategy: &DeploymentStrategy) -> String {
    match strategy {
        DeploymentStrategy::RollingUpdate {
            max_surge,
            max_unavailable,
        } => format!("RollingUpdate, {max_surge} surge, {max_unavailable} unavailable"),
        DeploymentStrategy::Recreate | DeploymentStrategy::Other(_) => strategy_name(strategy),
    }
}
