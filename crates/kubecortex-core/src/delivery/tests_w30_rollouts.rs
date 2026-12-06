//! Wave 30: the Rollouts screen's home filters and the pauses in Recent activity.
//!
//! provenance (derived; read 2026-12-07): argo-rollouts `pkg/apis/rollouts/v1alpha1/types.go`
//! on GitHub, `PauseCondition { Reason json:"reason", StartTime json:"startTime" }` and
//! `RolloutStatus.PauseConditions json:"pauseConditions"`. So a pause's start is
//! `status.pauseConditions[].startTime`; with several conditions the rollout has been held since
//! the earliest. The filters are the Rollouts card's own counts (`rollouts_card`): the mock's
//! `rfilt` (`design/mock/index.html`, Wave 29, owner approved 2026-12-06) narrows the list to
//! the rows each home number counts.

use super::json::tests::object;
use super::*;
use serde_json::json;
use std::time::{Duration, UNIX_EPOCH};

fn rollout(name: &str, fields: serde_json::Value) -> RolloutRow {
    RolloutRow::from_object(&object("shop", name, "1", fields))
}

fn at(secs: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

fn three() -> Vec<RolloutRow> {
    vec![
        // Waiting at step 2 of 3 since 2026-11-30T10:00:00Z (1796032800), with a second
        // condition from 10:05 (1796033100): held since the earlier.
        rollout(
            "web",
            json!({"spec": {"strategy": {"canary": {"steps": [{"setWeight": 20}, {"pause": {}}, {"setWeight": 60}]}}},
                   "status": {"phase": "Paused", "currentStepIndex": 1, "pauseConditions": [
                       {"reason": "CanaryPauseStep", "startTime": "2026-11-30T10:05:00Z"},
                       {"reason": "InconclusiveAnalysis", "startTime": "2026-11-30T10:00:00Z"}]}}),
        ),
        // Paused by a person (`spec.paused`), no condition time recorded.
        rollout(
            "api",
            json!({"spec": {"paused": true}, "status": {"phase": "Paused"}}),
        ),
        // Healthy, its analysis failed.
        rollout(
            "cart",
            json!({"status": {"phase": "Healthy",
                   "canary": {"currentStepAnalysisRunStatus": {"name": "cart-1", "status": "Failed"}}}}),
        ),
    ]
}

#[test]
fn the_pause_start_is_the_earliest_condition_time() {
    let rows = three();
    assert_eq!(
        rows.first().and_then(|r| r.paused_since),
        Some(at(1_796_032_800))
    );
    assert_eq!(rows.get(1).and_then(|r| r.paused_since), None);
}

#[test]
fn each_filter_keeps_the_rows_its_home_number_counts() {
    let rows = three();
    let names = |pick: RolloutPick| -> Vec<&str> {
        rows.iter()
            .filter(|r| pick.keeps(r))
            .map(|r| r.name.as_str())
            .collect()
    };
    // Derived: web and api are paused (phase Paused, or spec.paused); cart's analysis failed.
    assert_eq!(names(RolloutPick::Paused), vec!["web", "api"]);
    assert_eq!(names(RolloutPick::AnalysisFailing), vec!["cart"]);
    let card = rollouts_card(&rows);
    assert_eq!((card.paused, card.analysis_failing), (2, 1));
    assert_eq!(RolloutPick::Paused.words(), "Paused");
    assert_eq!(RolloutPick::AnalysisFailing.words(), "Analysis failing");
}

#[test]
fn recent_activity_has_one_line_per_timed_pause() {
    // Derived: only web records when its pause began (api has no condition time, cart is not
    // paused), at step 2 of 3 (currentStepIndex 1, three steps).
    let lines = rollout_activity(&three());
    assert_eq!(
        lines,
        vec![RolloutActivity {
            namespace: Some("shop".to_owned()),
            name: "web".to_owned(),
            at: at(1_796_032_800),
            words: "Paused at step 2 of 3".to_owned(),
        }]
    );
}
