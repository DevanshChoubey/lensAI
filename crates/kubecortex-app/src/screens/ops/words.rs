//! How the engine's closed values read on screen: a pill tone and a label for each, from the
//! mock's maps (`HEALTH`, `SYNC`, `READY`, `fluxChip` and the scaling rows' `st` in
//! `design/mock/index.html`). One arm per value, no wildcard (rule A3); a value the engine could
//! not read is `"Unsupported: <reason>"`, never the nearest known one (rule A1).

use crate::screens::pill::PillTone;
use kubecortex_core::esync::{Ready, RefreshState};
use kubecortex_core::{
    ArgoHealth, ArgoSync, FluxReady, FluxRow, KedaPause, OperatorPresence, Reported, RolloutPhase,
    RowStatus, ScalerKind, StepState,
};

/// The mock's `HEALTH`.
pub(super) fn health(value: &Reported<ArgoHealth>) -> (PillTone, String) {
    match value {
        Reported::Value(h) => {
            let tone = match h {
                ArgoHealth::Healthy => PillTone::Ok,
                ArgoHealth::Progressing | ArgoHealth::Missing => PillTone::Warn,
                ArgoHealth::Degraded => PillTone::Bad,
                ArgoHealth::Suspended | ArgoHealth::Unknown => PillTone::Idle,
            };
            (tone, h.as_str().to_owned())
        }
        Reported::Unsupported { reason } => (PillTone::Idle, unsupported(reason)),
        Reported::Absent => (PillTone::Idle, "Not reported".to_owned()),
    }
}

/// The mock's `SYNC`.
pub(super) fn sync(value: &Reported<ArgoSync>) -> (PillTone, String) {
    match value {
        Reported::Value(s) => {
            let tone = match s {
                ArgoSync::Synced => PillTone::Ok,
                ArgoSync::OutOfSync => PillTone::Warn,
                ArgoSync::Unknown => PillTone::Idle,
            };
            (tone, s.as_str().to_owned())
        }
        Reported::Unsupported { reason } => (PillTone::Idle, unsupported(reason)),
        Reported::Absent => (PillTone::Idle, "Not reported".to_owned()),
    }
}

/// `fluxChip`: Suspended first, then the Ready condition (`READY`).
pub(super) fn flux_state(row: &FluxRow) -> (PillTone, String) {
    if row.suspended {
        return (PillTone::Idle, "Suspended".to_owned());
    }
    match &row.ready {
        Reported::Value(FluxReady::True { .. }) => (PillTone::Ok, "Ready".to_owned()),
        Reported::Value(FluxReady::False { .. }) => (PillTone::Bad, "Failing".to_owned()),
        Reported::Value(FluxReady::Unknown { .. }) => (PillTone::Warn, "Reconciling".to_owned()),
        Reported::Value(FluxReady::Absent) | Reported::Absent => {
            (PillTone::Idle, "No Ready condition yet".to_owned())
        }
        Reported::Unsupported { reason } => (PillTone::Idle, unsupported(reason)),
    }
}

/// A rollout's phase, as the controller reports it.
pub(super) fn rollout_phase(value: &Reported<RolloutPhase>) -> (PillTone, String) {
    match value {
        Reported::Value(phase) => {
            let tone = match phase {
                RolloutPhase::Healthy => PillTone::Ok,
                RolloutPhase::Progressing | RolloutPhase::Paused => PillTone::Warn,
                RolloutPhase::Degraded => PillTone::Bad,
            };
            (tone, phase.as_str().to_owned())
        }
        Reported::Unsupported { reason } => (PillTone::Idle, unsupported(reason)),
        Reported::Absent => (PillTone::Idle, "Not reported".to_owned()),
    }
}

/// A canary step's state in the steps list.
pub(super) fn step_state(state: StepState) -> (PillTone, &'static str) {
    match state {
        StepState::Done => (PillTone::Ok, "Done"),
        StepState::Current => (PillTone::Warn, "Current"),
        StepState::PausedHere => (PillTone::Warn, "Paused here"),
        StepState::Waiting => (PillTone::Idle, "Waiting"),
        StepState::NotReported => (PillTone::Idle, "Not reported"),
    }
}

/// The scaling rows' state (`WLS[].st`).
pub(super) fn row_status(status: &RowStatus) -> (PillTone, String) {
    match status {
        RowStatus::PendingPods { count } => (
            PillTone::Warn,
            match count {
                1 => "1 pod pending".to_owned(),
                n => format!("{n} pods pending"),
            },
        ),
        RowStatus::NotActive { reason } => (PillTone::Bad, format!("Not active: {reason}")),
        RowStatus::Paused => (PillTone::Idle, "Paused".to_owned()),
        RowStatus::HeldAtMinimum => (PillTone::Idle, "Held at minimum".to_owned()),
        RowStatus::HeldAtMaximum => (PillTone::Warn, "Held at maximum".to_owned()),
        RowStatus::WithinRange => (PillTone::Ok, "Within range".to_owned()),
        RowStatus::VerticalOnly => (PillTone::Ok, "Vertical only".to_owned()),
        RowStatus::NoAutoscaler => (PillTone::Ok, "No autoscaler".to_owned()),
        RowStatus::Unknown { reason } => (PillTone::Idle, format!("Unknown: {reason}")),
    }
}

/// A scaler badge's word.
pub(super) fn scaler(kind: ScalerKind) -> &'static str {
    match kind {
        ScalerKind::ScaledObject => "KEDA",
        ScalerKind::Hpa => "HPA",
        ScalerKind::Vpa => "VPA",
    }
}

/// A `ScaledObject`'s pause state.
pub(super) fn keda_pause(pause: &KedaPause) -> (PillTone, String) {
    match pause {
        KedaPause::Running => (PillTone::Ok, "Scaling".to_owned()),
        KedaPause::Paused => (PillTone::Idle, "Paused".to_owned()),
        KedaPause::PausedAtReplicas { replicas } => {
            (PillTone::Idle, format!("Paused at {replicas} replicas"))
        }
        KedaPause::Unsupported { reason } => (PillTone::Idle, unsupported(reason)),
    }
}

/// An External Secrets `Ready` condition.
pub(super) fn ready(value: &Ready) -> (PillTone, String) {
    match value {
        Ready::Ready { .. } => (PillTone::Ok, "Synced".to_owned()),
        Ready::NotReady { reason, .. } => (PillTone::Bad, format!("Failing: {reason}")),
        Ready::Unknown { reason, .. } => (PillTone::Warn, format!("Unknown: {reason}")),
        Ready::NoCondition => (PillTone::Idle, "No Ready condition yet".to_owned()),
        Ready::Unsupported { reason } => (PillTone::Idle, unsupported(reason)),
    }
}

/// An `ExternalSecret`'s refresh state, as the engine judged it.
pub(super) fn refresh(value: &RefreshState) -> (PillTone, String) {
    match value {
        RefreshState::Fresh { .. } => (PillTone::Ok, "Fresh".to_owned()),
        RefreshState::Stale { .. } => (PillTone::Warn, "Stale".to_owned()),
        RefreshState::NotPeriodic(_) => (PillTone::Idle, "Not periodic".to_owned()),
        RefreshState::Unknown { reason } => (PillTone::Idle, format!("Unknown: {reason}")),
    }
}

/// The tool panel's pill (`toolPanel` chip): Found, Not installed, Cannot list, or the version.
pub(super) fn presence(value: &OperatorPresence) -> (PillTone, &'static str) {
    match value {
        OperatorPresence::Installed { .. } => (PillTone::Ok, "Found"),
        OperatorPresence::NotInstalled { .. } => (PillTone::Idle, "Not installed"),
        OperatorPresence::NotReadable { .. } => (PillTone::Warn, "Cannot list"),
        OperatorPresence::UnsupportedVersion { .. } => (PillTone::Warn, "Unsupported version"),
    }
}

/// The mock's "Unsupported: <value>" for a value the app does not know.
pub(super) fn unsupported(reason: &str) -> String {
    format!("Unsupported: {reason}")
}

/// An analysis run's or metric's phase, as the controller reports it.
pub(super) fn analysis_phase(
    value: &Reported<kubecortex_core::AnalysisPhase>,
) -> (PillTone, String) {
    use kubecortex_core::AnalysisPhase;
    match value {
        Reported::Value(phase) => match phase {
            AnalysisPhase::Pending => (PillTone::Idle, "Pending".to_owned()),
            AnalysisPhase::Running => (PillTone::Warn, "Running".to_owned()),
            AnalysisPhase::Successful => (PillTone::Ok, "Successful".to_owned()),
            AnalysisPhase::Failed => (PillTone::Bad, "Failed".to_owned()),
            AnalysisPhase::Error => (PillTone::Bad, "Error".to_owned()),
            AnalysisPhase::Inconclusive => (PillTone::Warn, "Inconclusive".to_owned()),
        },
        Reported::Unsupported { reason } => (PillTone::Idle, unsupported(reason)),
        Reported::Absent => (PillTone::Idle, "Not reported".to_owned()),
    }
}

/// A rollout's strategy.
pub(super) fn strategy(value: &Reported<kubecortex_core::RolloutStrategy>) -> String {
    use kubecortex_core::RolloutStrategy;
    match value {
        Reported::Value(RolloutStrategy::Canary) => "Canary".to_owned(),
        Reported::Value(RolloutStrategy::BlueGreen) => "Blue green".to_owned(),
        Reported::Unsupported { reason } => unsupported(reason),
        Reported::Absent => "Not reported".to_owned(),
    }
}

/// A scaling tool's name, as the mock's panels title it.
pub(super) fn tool(tool: kubecortex_core::ScalingTool) -> &'static str {
    use kubecortex_core::ScalingTool;
    match tool {
        ScalingTool::Hpa => "HPA",
        ScalingTool::Keda => "KEDA",
        ScalingTool::Vpa => "VPA",
        ScalingTool::Karpenter => "Karpenter",
    }
}

/// A closed value or "Unsupported: <reason>".
pub(super) fn known<T>(
    value: &kubecortex_core::Known<T>,
    wire: impl Fn(&T) -> &'static str,
) -> String {
    match value {
        kubecortex_core::Known::Value(v) => wire(v).to_owned(),
        kubecortex_core::Known::Unsupported { reason } => unsupported(reason),
    }
}
