//! The Metrics tab states added to the mock while building phase 2 (o01 to o06,
//! `design/mock/NOTES.md`, "Added while building phase 2"), waiting for owner review. Rows are
//! fictional (rule E7).
//!
//! provenance: derived. Each state is set up by hand here and its wording comes from the mock:
//! - o01: every range task dies before it answers (`Rig::LoseRanges`), so the history ticket's
//!   sender is dropped and nothing can be drawn.
//! - o02, o04: the API refuses the workload's `ReplicaSets` and the claim (`Rig::RefuseObjects`)
//!   with the message "<what> is forbidden: the API server answered 403", which the tab repeats as
//!   written.
//! - o05: checkout-api's resolution is given no pods (`PromScenario::workloads`).
//! - o06: data-fraud-score-0's facts say Lost with no volume (`PromScenario::claims`).
//! - o03: metrics-server's node read fails (`Rig::RefuseNodeMetrics`) with "the metrics API
//!   answered 503: service unavailable", repeated as written; history is still drawn.

use super::tests::{Rig, any, app_over, demo, open_metrics, rigged, used, wait_for};
use egui_kittest::kittest::Queryable;
use kubecortex_api::PromScenario;
use kubecortex_core::ClaimPhase;

const NODE: &str = "ip-10-4-2-57.example.internal";
const CHECKOUT: &str = "checkout-api";
const BOUND: &str = "data-fraud-score-0";

#[test]
fn o01_history_lost_names_it_and_draws_nothing() {
    let (mut h, _clock) = app_over(rigged(&PromScenario::demo(), Rig::LoseRanges), used());
    open_metrics(&mut h, "Nodes", NODE);
    wait_for(&mut h, "History was not read");
    h.get_by_label("The request stopped before Prometheus answered. Nothing is drawn.");
    h.get_by_label("Read again");
    assert!(!any(&h, "sampled 08:00 · step"), "no chart is drawn");
}

#[test]
fn o02_workload_history_not_read_when_the_api_refuses_its_owners() {
    let (mut h, _clock) = app_over(rigged(&PromScenario::demo(), Rig::RefuseObjects), used());
    open_metrics(&mut h, "Deployments", CHECKOUT);
    wait_for(&mut h, "History was not read");
    h.get_by_label("replicasets is forbidden: the API server answered 403. Nothing is drawn.");
    wait_for(
        &mut h,
        "CPU and memory now: not read (replicasets is forbidden: the API server answered 403).",
    );
    assert!(!any(&h, "sampled 08:00 · step"), "no chart is drawn");
}

#[test]
fn o03_node_now_not_read_names_the_error_and_keeps_the_history() {
    let (mut h, _clock) = app_over(
        rigged(&PromScenario::demo(), Rig::RefuseNodeMetrics),
        used(),
    );
    open_metrics(&mut h, "Nodes", NODE);
    wait_for(
        &mut h,
        "CPU and memory now: not read (the metrics API answered 503: service unavailable).",
    );
    assert!(!any(&h, "CPU now"), "no figure is made up");
    wait_for(
        &mut h,
        "from Prometheus (node-exporter), sampled 08:00 · step 15 s, 241 points",
    );
}

#[test]
fn o04_claim_requested_not_read_when_the_api_refuses_the_claim() {
    let (mut h, _clock) = app_over(rigged(&PromScenario::demo(), Rig::RefuseObjects), used());
    open_metrics(&mut h, "Volume claims", BOUND);
    wait_for(
        &mut h,
        "Requested: not read (persistentvolumeclaims is forbidden: the API server answered 403).",
    );
    wait_for(&mut h, "History was not read");
    assert!(!any(&h, "20Gi"), "no requested size is made up");
    assert!(!any(&h, "latest used"));
}

#[test]
fn o05_workload_with_no_pods_now_says_so_not_zero() {
    let mut prom = PromScenario::demo();
    let resolution = prom
        .workloads
        .get_mut(&("checkout".to_owned(), CHECKOUT.to_owned()))
        .unwrap_or_else(|| panic!("checkout-api in the fixture"));
    resolution.pods.clear();
    let (mut h, _clock) = app_over(demo(&prom), used());
    open_metrics(&mut h, "Deployments", CHECKOUT);
    wait_for(&mut h, "CPU and memory now: the workload has no pods now.");
    // The owners still resolve; they have no pods (history of earlier pods is still drawn).
    wait_for(
        &mut h,
        "Deployment → ReplicaSets checkout-api-6c8d4b7f2, checkout-api-7d9f8c6b5 → 0 pods",
    );
    assert!(!any(&h, "403m"), "no figure is made up");
}

#[test]
fn o06_lost_claim_has_no_volume_not_zero_use() {
    let mut prom = PromScenario::demo();
    let facts = prom
        .claims
        .get_mut(&("payments".to_owned(), BOUND.to_owned()))
        .unwrap_or_else(|| panic!("data-fraud-score-0 in the fixture"));
    facts.phase = ClaimPhase::Lost;
    facts.volume = None;
    let (mut h, _clock) = app_over(demo(&prom), used());
    open_metrics(&mut h, "Volume claims", BOUND);
    wait_for(
        &mut h,
        "data-fraud-score-0 is Lost: its volume is gone, so the kubelet has nothing to report.",
    );
    assert!(any(&h, "No volume"));
    assert!(!any(&h, "No volume yet"), "Lost is not Pending");
    assert!(!any(&h, "latest used"));
    assert!(
        !any(&h, "Volume, 1 h"),
        "no chart for a volume that is gone"
    );
}
