//! Rollout actions as one merge patch each. The Argo Rollouts CLI sends two patches for some of
//! these; a second patch could not bind to the version the confirmation showed, so each action
//! here is one patch to one subresource and never chained. Whether the controller then acts is
//! not claimed: the confirmation says what is sent, not what happens.

use super::patch::{DeliveryWarning, PatchSubresource, Refusal, WarningKind};
use super::reported::Reported;
use super::rollouts::{AnalysisState, RolloutRow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What the user can ask of a Rollout. Closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RolloutAction {
    /// Set `spec.paused`.
    Pause,
    /// Clear `spec.paused`.
    Resume,
    /// Clear `status.pauseConditions`: move past the pause the rollout waits on.
    Promote,
    /// Set `status.promoteFull`: skip the remaining steps and analysis.
    PromoteFull,
    /// Set `status.abort`.
    Abort,
    /// Clear `status.abort`.
    Retry,
}

impl RolloutAction {
    /// Every action, in the order the pane shows them.
    pub const ALL: [Self; 6] = [
        Self::Pause,
        Self::Resume,
        Self::Promote,
        Self::PromoteFull,
        Self::Abort,
        Self::Retry,
    ];

    /// The button label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::Promote => "Promote",
            Self::PromoteFull => "Promote fully",
            Self::Abort => "Abort",
            Self::Retry => "Retry",
        }
    }

    /// Where the patch goes: `spec` changes to the object, the rest to the status subresource.
    pub fn subresource(self) -> PatchSubresource {
        match self {
            Self::Pause | Self::Resume => PatchSubresource::Main,
            Self::Promote | Self::PromoteFull | Self::Abort | Self::Retry => {
                PatchSubresource::Status
            }
        }
    }

    /// Warnings the confirmation carries for this row. Promoting a rollout whose analysis is
    /// failing is red: promotion neither stops nor fixes the analysis.
    pub fn warnings(self, row: &RolloutRow) -> Vec<DeliveryWarning> {
        let failing = row.analysis == AnalysisState::Phase(super::rollouts::AnalysisPhase::Failed)
            || row.analysis == AnalysisState::Phase(super::rollouts::AnalysisPhase::Error);
        match self {
            Self::Promote | Self::PromoteFull if failing => vec![DeliveryWarning {
                kind: WarningKind::AnalysisFailing,
                title: "The analysis is failing".to_owned(),
                lines: vec![
                    "The Rollout's status reports a failed or errored analysis run.".to_owned(),
                    "This patch does not stop or fix the analysis; the controller decides what \
                     happens next."
                        .to_owned(),
                ],
            }],
            Self::Promote
            | Self::PromoteFull
            | Self::Pause
            | Self::Resume
            | Self::Abort
            | Self::Retry => Vec::new(),
        }
    }
}

/// The merge patch for `action` on `row`.
///
/// # Errors
/// [`Refusal`] when the row's own status shows the action does not apply.
pub fn rollout_patch(row: &RolloutRow, action: RolloutAction) -> Result<Value, Refusal> {
    if let Reported::Unsupported { reason } = &row.phase {
        return Err(Refusal::new(format!(
            "the rollout's phase is not understood ({reason}), so no action is offered"
        )));
    }
    match action {
        RolloutAction::Pause if row.paused => Err(Refusal::new("the rollout is already paused")),
        RolloutAction::Pause => Ok(json!({"spec": {"paused": true}})),
        RolloutAction::Resume if !row.paused => Err(Refusal::new("the rollout is not paused")),
        RolloutAction::Resume => Ok(json!({"spec": {"paused": false}})),
        RolloutAction::Promote if row.paused => Err(Refusal::new(
            "the rollout is paused by hand (spec.paused): resume it first",
        )),
        RolloutAction::Promote if row.pause_reasons.is_empty() => Err(Refusal::new(
            "the rollout is not waiting on a pause (status.pauseConditions is empty)",
        )),
        RolloutAction::Promote => Ok(json!({"status": {"pauseConditions": null}})),
        RolloutAction::PromoteFull if row.aborted => Err(Refusal::new(
            "the rollout is aborted: retry it before promoting",
        )),
        RolloutAction::PromoteFull => Ok(json!({"status": {"promoteFull": true}})),
        RolloutAction::Abort if row.aborted => Err(Refusal::new("the rollout is already aborted")),
        RolloutAction::Abort => Ok(json!({"status": {"abort": true}})),
        RolloutAction::Retry if !row.aborted => Err(Refusal::new("the rollout is not aborted")),
        RolloutAction::Retry => Ok(json!({"status": {"abort": false}})),
    }
}

#[cfg(test)]
mod tests {
    use super::super::json::tests::object;
    use super::*;

    // provenance: `pending` verification. Recalled from the Argo Rollouts kubectl plugin
    // (`kubectl argo rollouts pause|promote|abort|retry`, argo-rollouts docs "kubectl plugin"; not
    // re-read this session, no network): pause sets `spec.paused`; promote clears
    // `status.pauseConditions` (and `spec.paused`); `--full` sets `status.promoteFull`; abort sets
    // `status.abort`; retry clears it. The status ones need the status subresource: derived from
    // the Kubernetes CRD docs "status subresource" (main-resource writes ignore `status`).

    fn row(fields: serde_json::Value) -> RolloutRow {
        RolloutRow::from_object(&object("shop", "web", "5", fields))
    }

    fn waiting() -> RolloutRow {
        row(
            json!({"status": {"phase": "Paused", "pauseConditions": [{"reason": "CanaryPauseStep"}],
            "canary": {"currentStepAnalysisRunStatus": {"name": "web-1", "status": "Failed"}}}}),
        )
    }

    #[test]
    fn each_action_is_one_patch_to_one_subresource() {
        let r = waiting();
        assert_eq!(
            rollout_patch(&r, RolloutAction::Promote),
            Ok(json!({"status": {"pauseConditions": null}}))
        );
        assert_eq!(
            rollout_patch(&r, RolloutAction::Pause),
            Ok(json!({"spec": {"paused": true}}))
        );
        assert_eq!(
            rollout_patch(&r, RolloutAction::Abort),
            Ok(json!({"status": {"abort": true}}))
        );
        assert_eq!(
            rollout_patch(&r, RolloutAction::PromoteFull),
            Ok(json!({"status": {"promoteFull": true}}))
        );
        assert_eq!(RolloutAction::Pause.subresource(), PatchSubresource::Main);
        assert_eq!(
            RolloutAction::Promote.subresource(),
            PatchSubresource::Status
        );
    }

    #[test]
    fn actions_the_status_rules_out_are_refused() {
        let steady = row(json!({"status": {"phase": "Healthy"}}));
        assert!(rollout_patch(&steady, RolloutAction::Promote).is_err());
        assert!(rollout_patch(&steady, RolloutAction::Resume).is_err());
        assert!(rollout_patch(&steady, RolloutAction::Retry).is_err());
        let aborted = row(json!({"status": {"phase": "Degraded", "abort": true}}));
        assert!(rollout_patch(&aborted, RolloutAction::Abort).is_err());
        assert_eq!(
            rollout_patch(&aborted, RolloutAction::Retry),
            Ok(json!({"status": {"abort": false}}))
        );
        let odd = row(json!({"status": {"phase": "Exploded"}}));
        assert!(
            RolloutAction::ALL
                .iter()
                .all(|a| rollout_patch(&odd, *a).is_err())
        );
    }

    #[test]
    fn promoting_past_a_failing_analysis_carries_a_warning() {
        let w = RolloutAction::Promote.warnings(&waiting());
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].kind, WarningKind::AnalysisFailing);
        assert_eq!(RolloutAction::Abort.warnings(&waiting()).len(), 0);
        assert_eq!(
            RolloutAction::Promote
                .warnings(&row(json!({"status": {"phase": "Paused"}})))
                .len(),
            0
        );
    }
}
