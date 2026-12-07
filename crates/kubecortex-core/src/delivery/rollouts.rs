//! Argo Rollouts (`argoproj.io/v1alpha1`): rows, step progress, analysis runs. Field paths follow
//! the Rollout and `AnalysisRun` CRDs (`spec.strategy.canary.steps`, `status.currentStepIndex`,
//! `status.pauseConditions`, `status.canary.currentStepAnalysisRunStatus`); the tests carry
//! their own provenance. Phase and analysis phase stay closed.

use super::json::{count, field, field_text, items, text, time, walk};
use super::reported::Reported;
use crate::operators::{CustomObject, RolloutPhase, UnknownStatus};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::SystemTime;

/// `status.phase` of an `AnalysisRun` or one metric (argo-rollouts `AnalysisPhase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AnalysisPhase {
    /// `Pending`.
    Pending,
    /// `Running`.
    Running,
    /// `Successful`.
    Successful,
    /// `Failed`.
    Failed,
    /// `Error`.
    Error,
    /// `Inconclusive`.
    Inconclusive,
}

impl AnalysisPhase {
    /// Parses the exact upstream string.
    ///
    /// # Errors
    /// [`UnknownStatus`] for any other string.
    pub fn parse(text: &str) -> Result<Self, UnknownStatus> {
        match text {
            "Pending" => Ok(Self::Pending),
            "Running" => Ok(Self::Running),
            "Successful" => Ok(Self::Successful),
            "Failed" => Ok(Self::Failed),
            "Error" => Ok(Self::Error),
            "Inconclusive" => Ok(Self::Inconclusive),
            other => Err(UnknownStatus::new("analysis phase", other)),
        }
    }

    /// Whether the phase means the analysis went wrong (a failure or an error).
    pub fn is_failing(self) -> bool {
        match self {
            Self::Failed | Self::Error => true,
            Self::Pending | Self::Running | Self::Successful | Self::Inconclusive => false,
        }
    }

    /// How bad the phase is, to pick the worst of several.
    fn severity(self) -> u8 {
        match self {
            Self::Successful => 1,
            Self::Pending => 2,
            Self::Running => 3,
            Self::Inconclusive => 4,
            Self::Failed | Self::Error => 5,
        }
    }
}

/// Which analysis of the rollout a status entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AnalysisRole {
    /// The analysis step the canary is on (`currentStepAnalysisRunStatus`).
    Step,
    /// The background analysis (`currentBackgroundAnalysisRunStatus`).
    Background,
    /// Blue-green pre-promotion analysis.
    PrePromotion,
    /// Blue-green post-promotion analysis.
    PostPromotion,
}

/// One analysis run the Rollout's status points at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisRef {
    /// Which analysis.
    pub role: AnalysisRole,
    /// The `AnalysisRun`'s name.
    pub name: String,
    /// Its phase as the Rollout last recorded it.
    pub phase: Reported<AnalysisPhase>,
    /// The message the Rollout recorded.
    pub message: Option<String>,
}

/// What the Rollout's status says about analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnalysisState {
    /// The status names no analysis run. This does not say none is configured: the controller
    /// writes one only while an analysis step or background analysis is running.
    NotReported,
    /// The worst phase of the runs the status names.
    Phase(AnalysisPhase),
    /// A phase the app does not know.
    Unsupported {
        /// Why.
        reason: String,
    },
}

fn state_of(refs: &[AnalysisRef]) -> AnalysisState {
    let mut worst: Option<AnalysisPhase> = None;
    for r in refs {
        match &r.phase {
            Reported::Unsupported { reason } => {
                return AnalysisState::Unsupported {
                    reason: reason.clone(),
                };
            }
            Reported::Absent => {}
            Reported::Value(p) => {
                if worst.is_none_or(|w| p.severity() > w.severity()) {
                    worst = Some(*p);
                }
            }
        }
    }
    worst.map_or(AnalysisState::NotReported, AnalysisState::Phase)
}

/// `spec.strategy`: a Rollout has exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RolloutStrategy {
    /// `canary`.
    Canary,
    /// `blueGreen`.
    BlueGreen,
}

/// One step of a canary strategy. Closed over the step kinds the app knows; any other key is
/// `Unsupported`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RolloutStepKind {
    /// `setWeight`: the canary's share of traffic, in percent.
    SetWeight {
        /// The percent.
        percent: u32,
    },
    /// `pause`: with no duration it waits for a promotion.
    Pause {
        /// The duration as written (`10s`, or a number of seconds), when there is one.
        duration: Option<String>,
    },
    /// `setCanaryScale`.
    SetCanaryScale,
    /// `analysis`.
    Analysis,
    /// `experiment`.
    Experiment,
    /// `setHeaderRoute`.
    SetHeaderRoute,
    /// `setMirrorRoute`.
    SetMirrorRoute,
    /// A step key the app does not know.
    Unsupported {
        /// Why.
        reason: String,
    },
}

/// Where a step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StepState {
    /// Before the current step.
    Done,
    /// The step being executed.
    Current,
    /// The current step, and the rollout is paused on it.
    PausedHere,
    /// After the current step.
    Waiting,
    /// The status has no `currentStepIndex`, so no step can be called done or waiting.
    NotReported,
}

/// One step with its place and state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolloutStep {
    /// 1-based position, as shown.
    pub number: u32,
    /// What the step is.
    pub kind: RolloutStepKind,
    /// The step as written, for example `setWeight: 20`.
    pub label: String,
    /// Where it stands.
    pub state: StepState,
}

/// Progress through a canary's steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepProgress {
    /// `status.currentStepIndex`, 0-based, as the controller wrote it.
    pub current_index: u32,
    /// How many steps `spec.strategy.canary.steps` has.
    pub total: u32,
    /// The current step as shown: `current_index + 1`, at most `total`.
    pub number: u32,
    /// Whether every step is done (`current_index` is at or past `total`).
    pub complete: bool,
}

/// Replica counts from `spec` and `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicaCounts {
    /// `spec.replicas`.
    pub desired: Option<u32>,
    /// `status.replicas`.
    pub total: Option<u32>,
    /// `status.readyReplicas`.
    pub ready: Option<u32>,
    /// `status.updatedReplicas`.
    pub updated: Option<u32>,
    /// `status.availableReplicas`.
    pub available: Option<u32>,
}

/// One row of the Rollouts list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolloutRow {
    /// The namespace.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// The version a gated patch binds to (rule A5).
    pub resource_version: String,
    /// `spec.strategy`.
    pub strategy: Reported<RolloutStrategy>,
    /// `status.phase`.
    pub phase: Reported<RolloutPhase>,
    /// `status.message`.
    pub message: Option<String>,
    /// `spec.paused`: someone paused the rollout. Not the same as a step's pause.
    pub paused: bool,
    /// The reasons in `status.pauseConditions`, as the controller wrote them (for example
    /// `CanaryPauseStep`). A step's pause is waiting for a promotion while this is not empty.
    pub pause_reasons: Vec<String>,
    /// When the oldest `status.pauseConditions[]` entry started (`startTime`): how long the
    /// rollout has been held. `None` when no condition records a time.
    #[serde(default)]
    pub paused_since: Option<SystemTime>,
    /// `status.abort`.
    pub aborted: bool,
    /// Step progress; `None` for blue-green or a canary with no steps.
    pub progress: Option<StepProgress>,
    /// `status.canary.weights.canary.weight`, when a traffic router reports it.
    pub canary_weight: Option<u32>,
    /// Replica counts.
    pub replicas: ReplicaCounts,
    /// The container images of the pod template, in container order.
    pub images: Vec<String>,
    /// What the status says about analysis.
    pub analysis: AnalysisState,
    /// `metadata.creationTimestamp`.
    pub created: Option<SystemTime>,
}

fn analysis_refs(o: &CustomObject) -> Vec<AnalysisRef> {
    let Some(status) = o.fields.get("status") else {
        return Vec::new();
    };
    let places = [
        (
            AnalysisRole::Step,
            ["canary", "currentStepAnalysisRunStatus"],
        ),
        (
            AnalysisRole::Background,
            ["canary", "currentBackgroundAnalysisRunStatus"],
        ),
        (
            AnalysisRole::PrePromotion,
            ["blueGreen", "prePromotionAnalysisRunStatus"],
        ),
        (
            AnalysisRole::PostPromotion,
            ["blueGreen", "postPromotionAnalysisRunStatus"],
        ),
    ];
    places
        .into_iter()
        .filter_map(|(role, path)| {
            let at = walk(status, &path)?;
            Some(AnalysisRef {
                role,
                name: text(at, &["name"])?.to_owned(),
                phase: Reported::parse(text(at, &["status"]), AnalysisPhase::parse),
                message: text(at, &["message"]).map(str::to_owned),
            })
        })
        .collect()
}

fn strategy_of(o: &CustomObject) -> Reported<RolloutStrategy> {
    let has = |key: &str| field(o, "spec", &["strategy", key]).is_some_and(|v| !v.is_null());
    match (has("canary"), has("blueGreen")) {
        (true, false) => Reported::Value(RolloutStrategy::Canary),
        (false, true) => Reported::Value(RolloutStrategy::BlueGreen),
        (false, false) => Reported::Absent,
        (true, true) => Reported::Unsupported {
            reason: "the strategy sets both canary and blueGreen".to_owned(),
        },
    }
}

fn step_count(o: &CustomObject) -> u32 {
    let n = field(o, "spec", &["strategy", "canary", "steps"])
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl RolloutRow {
    /// Parses one Rollout. Never fails: what cannot be read is `Absent` or `Unsupported`.
    pub fn from_object(o: &CustomObject) -> Self {
        let status = o.fields.get("status");
        let n = |name: &str| status.and_then(|s| count(s, &[name]));
        let total = step_count(o);
        let current = status.and_then(|s| count(s, &["currentStepIndex"]));
        let progress = match current {
            Some(current_index) if total > 0 => Some(StepProgress {
                current_index,
                total,
                number: current_index.saturating_add(1).min(total),
                complete: current_index >= total,
            }),
            Some(_) | None => None,
        };
        let refs = analysis_refs(o);
        Self {
            namespace: o.namespace.clone(),
            name: o.name.clone(),
            resource_version: o.resource_version.clone(),
            strategy: strategy_of(o),
            phase: Reported::parse(field_text(o, "status", &["phase"]), RolloutPhase::parse),
            message: field_text(o, "status", &["message"]).map(str::to_owned),
            paused: field(o, "spec", &["paused"])
                .and_then(Value::as_bool)
                .unwrap_or(false),
            pause_reasons: status.map_or_else(Vec::new, |s| {
                items(s, &["pauseConditions"])
                    .iter()
                    .filter_map(|c| text(c, &["reason"]).map(str::to_owned))
                    .collect()
            }),
            paused_since: status.and_then(|s| {
                items(s, &["pauseConditions"])
                    .iter()
                    .filter_map(|c| super::json::time(c, &["startTime"]))
                    .min()
            }),
            aborted: field(o, "status", &["abort"])
                .and_then(Value::as_bool)
                .unwrap_or(false),
            progress,
            canary_weight: status
                .and_then(|s| count(s, &["canary", "weights", "canary", "weight"])),
            replicas: ReplicaCounts {
                desired: field(o, "spec", &["replicas"])
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok()),
                total: n("replicas"),
                ready: n("readyReplicas"),
                updated: n("updatedReplicas"),
                available: n("availableReplicas"),
            },
            images: field(o, "spec", &["template", "spec", "containers"])
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |cs| {
                    cs.iter()
                        .filter_map(|c| text(c, &["image"]).map(str::to_owned))
                        .collect()
                }),
            analysis: state_of(&refs),
            created: o.created,
        }
    }
}

/// One metric of an analysis run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricResult {
    /// The metric's name.
    pub name: String,
    /// Its phase.
    pub phase: Reported<AnalysisPhase>,
    /// `spec.metrics[].successCondition`: when a measurement passes.
    pub success_condition: Option<String>,
    /// `spec.metrics[].failureLimit`: failures tolerated before the run fails (0 when unset).
    pub failure_limit: u32,
    /// `status.metricResults[].successful`.
    pub successful: u32,
    /// `status.metricResults[].failed`.
    pub failed: u32,
    /// `status.metricResults[].error`.
    pub errors: u32,
    /// `status.metricResults[].inconclusive`.
    pub inconclusive: u32,
    /// The values of the recorded measurements, oldest first.
    pub measurements: Vec<String>,
}

/// One `AnalysisRun`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisRunRow {
    /// The namespace.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// The version.
    pub resource_version: String,
    /// `status.phase`.
    pub phase: Reported<AnalysisPhase>,
    /// `status.message`.
    pub message: Option<String>,
    /// `status.startedAt`.
    pub started_at: Option<SystemTime>,
    /// The metrics, in `spec.metrics` order.
    pub metrics: Vec<MetricResult>,
}

impl AnalysisRunRow {
    /// Parses one `AnalysisRun`.
    pub fn from_object(o: &CustomObject) -> Self {
        let status = o.fields.get("status");
        let results = status.map_or(&[][..], |s| items(s, &["metricResults"]));
        let metrics = o.fields.get("spec").map_or_else(Vec::new, |spec| {
            items(spec, &["metrics"])
                .iter()
                .filter_map(|m| {
                    let name = text(m, &["name"])?;
                    let result = results.iter().find(|r| text(r, &["name"]) == Some(name));
                    let n = |key: &str| result.and_then(|r| count(r, &[key])).unwrap_or(0);
                    Some(MetricResult {
                        name: name.to_owned(),
                        phase: result.map_or(Reported::Absent, |r| {
                            Reported::parse(text(r, &["phase"]), AnalysisPhase::parse)
                        }),
                        success_condition: text(m, &["successCondition"]).map(str::to_owned),
                        failure_limit: count(m, &["failureLimit"]).unwrap_or(0),
                        successful: n("successful"),
                        failed: n("failed"),
                        errors: n("error"),
                        inconclusive: n("inconclusive"),
                        measurements: result.map_or_else(Vec::new, |r| {
                            items(r, &["measurements"])
                                .iter()
                                .filter_map(|v| text(v, &["value"]).map(str::to_owned))
                                .collect()
                        }),
                    })
                })
                .collect()
        });
        Self {
            namespace: o.namespace.clone(),
            name: o.name.clone(),
            resource_version: o.resource_version.clone(),
            phase: Reported::parse(field_text(o, "status", &["phase"]), AnalysisPhase::parse),
            message: field_text(o, "status", &["message"]).map(str::to_owned),
            started_at: status.and_then(|s| time(s, &["startedAt"])),
            metrics,
        }
    }
}

/// A Rollout with its steps and the analysis runs its status names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolloutDetail {
    /// The list row.
    pub row: RolloutRow,
    /// The canary steps, empty for blue-green.
    pub steps: Vec<RolloutStep>,
    /// The analysis the Rollout's status names, with the phase it recorded.
    pub analysis_refs: Vec<AnalysisRef>,
    /// The runs named by `analysis_refs`, matched by exact name in the Rollout's namespace.
    pub analysis_runs: Vec<AnalysisRunRow>,
    /// `status.currentPodHash`: the newest `ReplicaSet`'s pod-template hash.
    pub current_pod_hash: Option<String>,
    /// `status.stableRS`: the stable `ReplicaSet`'s pod-template hash.
    pub stable_pod_hash: Option<String>,
}

fn describe_step(step: &Value) -> (RolloutStepKind, String) {
    let Value::Object(map) = step else {
        return unsupported_step("a step that is not an object");
    };
    let mut keys = map.keys();
    let (Some(key), None) = (keys.next(), keys.next()) else {
        return unsupported_step("a step with no key or several");
    };
    let value = map.get(key);
    match key.as_str() {
        "setWeight" => value
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .map_or_else(
                || unsupported_step("a setWeight that is not a whole number"),
                |percent| {
                    (
                        RolloutStepKind::SetWeight { percent },
                        format!("setWeight: {percent}"),
                    )
                },
            ),
        "pause" => {
            let duration = value.and_then(|p| p.get("duration")).and_then(|d| match d {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                Value::Null | Value::Bool(_) | Value::Array(_) | Value::Object(_) => None,
            });
            let label = duration
                .as_ref()
                .map_or_else(|| "pause".to_owned(), |d| format!("pause: {d}"));
            (RolloutStepKind::Pause { duration }, label)
        }
        "setCanaryScale" => (RolloutStepKind::SetCanaryScale, "setCanaryScale".to_owned()),
        "analysis" => (RolloutStepKind::Analysis, "analysis".to_owned()),
        "experiment" => (RolloutStepKind::Experiment, "experiment".to_owned()),
        "setHeaderRoute" => (RolloutStepKind::SetHeaderRoute, "setHeaderRoute".to_owned()),
        "setMirrorRoute" => (RolloutStepKind::SetMirrorRoute, "setMirrorRoute".to_owned()),
        other => (
            RolloutStepKind::Unsupported {
                reason: format!("unknown rollout step '{other}'"),
            },
            other.to_owned(),
        ),
    }
}

fn unsupported_step(why: &str) -> (RolloutStepKind, String) {
    (
        RolloutStepKind::Unsupported {
            reason: why.to_owned(),
        },
        "unsupported step".to_owned(),
    )
}

fn steps_of(o: &CustomObject, row: &RolloutRow) -> Vec<RolloutStep> {
    let Some(spec) = o.fields.get("spec") else {
        return Vec::new();
    };
    let held = row.paused || !row.pause_reasons.is_empty();
    items(spec, &["strategy", "canary", "steps"])
        .iter()
        .enumerate()
        .map(|(i, step)| {
            let index = u32::try_from(i).unwrap_or(u32::MAX);
            let state = match row.progress {
                None => StepState::NotReported,
                Some(p) if index < p.current_index => StepState::Done,
                Some(p) if index == p.current_index && held => StepState::PausedHere,
                Some(p) if index == p.current_index => StepState::Current,
                Some(_) => StepState::Waiting,
            };
            let (kind, label) = describe_step(step);
            RolloutStep {
                number: index.saturating_add(1),
                kind,
                label,
                state,
            }
        })
        .collect()
}

impl RolloutDetail {
    /// Parses one Rollout with its steps. `runs` are the `AnalysisRun`s of the namespace; only the
    /// ones the Rollout's status names are attached, by exact name.
    pub fn from_object(o: &CustomObject, runs: &[CustomObject]) -> Self {
        let row = RolloutRow::from_object(o);
        let refs = analysis_refs(o);
        let analysis_runs = refs
            .iter()
            .filter_map(|r| {
                runs.iter()
                    .find(|run| run.name == r.name && run.namespace == o.namespace)
                    .map(AnalysisRunRow::from_object)
            })
            .collect();
        Self {
            steps: steps_of(o, &row),
            analysis_refs: refs,
            analysis_runs,
            current_pod_hash: field_text(o, "status", &["currentPodHash"]).map(str::to_owned),
            stable_pod_hash: field_text(o, "status", &["stableRS"]).map(str::to_owned),
            row,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::json::tests::object;
    use super::*;
    use serde_json::json;

    // provenance: `pending` verification for field paths, recalled from the Argo Rollouts CRD
    // reference (argo-rollouts.readthedocs.io, "Rollout Specification" and "Canary Strategy"; not
    // re-read this session, no network): `status.currentStepIndex` is the index of the step being
    // executed, 0-based; a pause step without `duration` waits for promotion and is shown as a
    // `status.pauseConditions` entry with reason `CanaryPauseStep`; `spec.paused` is the user's
    // pause. `AnalysisRun` `spec.metrics[].successCondition/failureLimit`, `status.metricResults[]`
    // with `successful/failed/error/inconclusive` and `measurements[].value`. The mock state is
    // design/mock/index.html ROLL ("paused at step 2 of 5, analysis failing").

    fn checkout_web() -> CustomObject {
        object(
            "checkout",
            "checkout-web",
            "9001",
            json!({
            "spec": {"replicas": 5, "paused": false,
                "strategy": {"canary": {"steps": [
                    {"setWeight": 10}, {"pause": {}}, {"setWeight": 50}, {"pause": {"duration": "10m"}}, {"analysis": {}}]}},
                "template": {"spec": {"containers": [{"image": "registry.example.com/checkout-web:3.9.0-rc1"}]}}},
            "status": {"phase": "Paused", "currentStepIndex": 1, "replicas": 5, "readyReplicas": 5,
                "updatedReplicas": 1, "availableReplicas": 5,
                "pauseConditions": [{"reason": "CanaryPauseStep"}],
                "canary": {"weights": {"canary": {"weight": 20}},
                    "currentStepAnalysisRunStatus": {"name": "checkout-web-7a41b2-2", "status": "Failed", "message": "metric error-rate failed"}},
                "currentPodHash": "7a41b2", "stableRS": "6c8f9d"}}),
        )
    }

    #[test]
    fn paused_at_step_two_of_five_with_the_analysis_failing() {
        let row = RolloutRow::from_object(&checkout_web());
        assert_eq!(row.phase, Reported::Value(RolloutPhase::Paused));
        assert_eq!(row.strategy, Reported::Value(RolloutStrategy::Canary));
        // currentStepIndex 1 is the second step: shown as "step 2 of 5".
        assert_eq!(
            row.progress,
            Some(StepProgress {
                current_index: 1,
                total: 5,
                number: 2,
                complete: false
            })
        );
        assert_eq!(row.pause_reasons, vec!["CanaryPauseStep".to_owned()]);
        assert!(!row.paused);
        assert_eq!(row.canary_weight, Some(20));
        assert_eq!(row.analysis, AnalysisState::Phase(AnalysisPhase::Failed));
        assert_eq!(row.replicas.updated, Some(1));
        assert_eq!(
            row.images,
            vec!["registry.example.com/checkout-web:3.9.0-rc1".to_owned()]
        );
    }

    #[test]
    fn steps_are_done_current_and_waiting_and_labelled_as_written() {
        let d = RolloutDetail::from_object(&checkout_web(), &[]);
        let states: Vec<StepState> = d.steps.iter().map(|s| s.state).collect();
        assert_eq!(
            states,
            vec![
                StepState::Done,
                StepState::PausedHere,
                StepState::Waiting,
                StepState::Waiting,
                StepState::Waiting
            ]
        );
        let labels: Vec<&str> = d.steps.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "setWeight: 10",
                "pause",
                "setWeight: 50",
                "pause: 10m",
                "analysis"
            ]
        );
        assert_eq!(d.steps[1].kind, RolloutStepKind::Pause { duration: None });
        assert_eq!(d.current_pod_hash.as_deref(), Some("7a41b2"));
    }

    #[test]
    fn an_index_at_the_end_is_complete_and_no_index_is_not_reported() {
        let mut o = checkout_web();
        o.fields.insert(
            "status".into(),
            json!({"phase": "Healthy", "currentStepIndex": 5}),
        );
        let done = RolloutDetail::from_object(&o, &[]);
        assert!(
            done.row
                .progress
                .is_some_and(|p| p.complete && p.number == 5)
        );
        assert!(done.steps.iter().all(|s| s.state == StepState::Done));
        o.fields
            .insert("status".into(), json!({"phase": "Progressing"}));
        let fresh = RolloutDetail::from_object(&o, &[]);
        assert_eq!(fresh.row.progress, None);
        assert!(
            fresh
                .steps
                .iter()
                .all(|s| s.state == StepState::NotReported)
        );
    }

    #[test]
    fn strategies_unknown_phases_and_unknown_steps_stay_closed() {
        let bg = RolloutRow::from_object(&object(
            "p",
            "fraud-ui",
            "1",
            json!({
            "spec": {"strategy": {"blueGreen": {"autoPromotionEnabled": false}}},
            "status": {"phase": "Paused", "pauseConditions": [{"reason": "BlueGreenPause"}]}}),
        ));
        assert_eq!(bg.strategy, Reported::Value(RolloutStrategy::BlueGreen));
        assert_eq!(bg.progress, None);
        assert_eq!(bg.analysis, AnalysisState::NotReported);
        let odd = RolloutRow::from_object(&object(
            "p",
            "x",
            "1",
            json!({
            "spec": {"strategy": {"canary": {}, "blueGreen": {}}}, "status": {"phase": "Aborted"}}),
        ));
        assert!(odd.strategy.is_unsupported());
        assert_eq!(
            odd.phase,
            Reported::Unsupported {
                reason: "unknown rollout phase 'Aborted'".to_owned()
            }
        );
        let d = RolloutDetail::from_object(
            &object(
                "p",
                "y",
                "1",
                json!({
            "spec": {"strategy": {"canary": {"steps": [{"setWeight": 5}, {"surprise": {}}]}}},
            "status": {"currentStepIndex": 0}}),
            ),
            &[],
        );
        assert!(matches!(
            &d.steps[1].kind,
            RolloutStepKind::Unsupported { reason } if reason == "unknown rollout step 'surprise'"
        ));
    }

    #[test]
    fn analysis_runs_are_attached_by_exact_name_only() {
        let run = object(
            "checkout",
            "checkout-web-7a41b2-2",
            "9101",
            json!({
            "spec": {"metrics": [{"name": "error-rate", "successCondition": "result[0] < 0.05", "failureLimit": 3}]},
            "status": {"phase": "Failed", "message": "metric error-rate failed",
                "startedAt": "2026-11-30T09:00:00Z",
                "metricResults": [{"name": "error-rate", "phase": "Failed", "successful": 1, "failed": 2,
                    "measurements": [{"value": "[0.01]"}, {"value": "[0.09]"}, {"value": "[0.11]"}]}]}}),
        );
        let lookalike = object("checkout", "checkout-web-7a41b2-3", "9102", json!({}));
        let other_ns = object("elsewhere", "checkout-web-7a41b2-2", "9103", json!({}));
        let d = RolloutDetail::from_object(&checkout_web(), &[lookalike, other_ns, run]);
        assert_eq!(d.analysis_runs.len(), 1);
        let metric = &d.analysis_runs[0].metrics[0];
        assert_eq!(
            (metric.failed, metric.successful, metric.failure_limit),
            (2, 1, 3)
        );
        assert_eq!(metric.phase, Reported::Value(AnalysisPhase::Failed));
        assert_eq!(metric.measurements, vec!["[0.01]", "[0.09]", "[0.11]"]);
        assert!(d.analysis_runs[0].started_at.is_some());
    }
}
