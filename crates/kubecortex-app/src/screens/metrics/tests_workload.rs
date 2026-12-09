//! The workload Metrics tab (Wave 17 phase 2) on a Deployment, a `StatefulSet` and a `DaemonSet`
//! over `FixtureBackend`, one test per mock state w01 to w12 (`design/mock/NOTES.md`, "Workload
//! states"). Rows are fictional (rule E7).
//!
//! provenance: derived. Values come from the fixture inputs in kubecortex-api's
//! `fixture_backend/metrics_demo.rs` (pod series and metrics-server use),
//! `metrics_demo_objects.rs` (owners, workloads, the phase 2 pods) and `metrics_scenarios.rs`,
//! worked by hand here, never read back from the engine:
//! - The clock stands at 1 800 000 000 s (15 Jan 2027 08:00:00 UTC); metrics-server's pod samples
//!   are dated 20 s earlier, 07:59:40.
//! - A series' value at a sample time `at` is its level plus a wobble of
//!   `(at × 2 654 435 761 mod 2^64) mod 2^32 mod (swing + 1)`. At 08:00, `at` × 2 654 435 761 =
//!   4 777 984 369 800 000 000 (below 2^64), which is 810 299 904 mod 2^32. So: swing 30 gives 18,
//!   swing 6 gives 1, swing 50 gives 21, swing 30 MiB (31 457 280) gives 23 867 879 bytes, 2 MiB
//!   gives 798 846 bytes, 90 MiB gives 55 325 176 bytes.
//! - checkout-api (Deployment, owners checkout-api-6c8d4b7f2 and checkout-api-7d9f8c6b5; the API
//!   resolves two running pods). Now: 205 + 198 = 403 m, 322 + 318 = 640 MiB. Total at 08:00, per
//!   pod api 180 + 18 and mesh-proxy 22 + 1, so 2 × 221 = 442 m; memory per pod 270 MiB +
//!   23 867 879 B + 41 MiB + 798 846 B, both pods 669.05 MiB, shown 670 MiB (used rounds up);
//!   restarts 0. The canary pod (another `ReplicaSet`, a name that starts with checkout-api-) and
//!   the pod of a `ReplicaSet` that no longer exists are never counted.
//! - payments-gateway: now 120 + 110 = 230 m and 240 + 231 = 471 MiB; total 2 × (80 + 21) = 202 m,
//!   2 × (150 MiB + 55 325 176 B) = 405.5 MiB, shown 406; restarts 17 + 16 = 33. Its pods were
//!   created 52 minutes before 08:00, so the first sample at 15 s is 07:08; the Deployment is
//!   240 days old, so that is not its first pod starting.
//! - fraud-score (`StatefulSet`): fraud-score-1 is Pending with no sample and no series; now per
//!   pod fraud-score-0 410 m, 1090 MiB; total 420 m, 1100 MiB.
//! - node-exporter (`DaemonSet`, 4 pods): node-exporter-m2zt8 on the `NotReady` node has no
//!   metrics-server sample and no series for the last 40 minutes, so the totals at 08:00 are the
//!   other three: 12 + 14 + 11 = 37 m and 24 + 26 + 23 = 73 MiB. Now per pod 12 m, 24 MiB;
//!   13 m, 25 MiB; 11 m, 23 MiB.
//! - Capped (`with_old_replica_set`): nine pods of checkout-api-6c8d4b7f2 at 100 + i m (i = 0..8
//!   in name order) until 3 h ago; the current pods peak above 180 m; so the eight highest CPU
//!   peaks leave out i = 0, 1, 2: -4bq7x, -6tz2k, -8wd5m. Memory (200 + i MiB against more than
//!   270) leaves out the same three.
//! - Steps, gaps and retention as in `tests_node.rs`. At 7 d with the short retention,
//!   checkout-api's pods (3 h 12 min old, so since 04:48) give the first hourly sample at 05:00.

use super::tests::{
    H, PROXY_SOURCE, any, app_over, count, demo, forbidden, holding_ranges, off, open_metrics,
    pick, used, wait_for,
};
use egui_kittest::kittest::Queryable;
use kubecortex_api::PromScenario;

const CHECKOUT: &str = "checkout-api";
const CADVISOR_1H: &str = "from Prometheus (cAdvisor), sampled 08:00 · step 15 s, 241 points";
const KSM_1H: &str = "from Prometheus (kube-state-metrics), sampled 08:00 · step 15 s, 241 points";
const CHECKOUT_NOTE: &str = "Pods resolved through owner references: Deployment → ReplicaSets \
    checkout-api-6c8d4b7f2, checkout-api-7d9f8c6b5 → 2 pods, matched in Prometheus by \
    kube_pod_owner, never by name. Pods of ReplicaSets that no longer exist are not counted. Each \
    header's workload total is the workload's own query, not a sum of the lines drawn.";

fn tab(prom: &PromScenario, screen: &str, row: &str) -> H {
    let (mut h, _clock) = app_over(demo(prom), used());
    open_metrics(&mut h, screen, row);
    h
}

fn checkout_now(h: &mut H) {
    wait_for(
        h,
        "sum over all 2 pods, from metrics-server, sampled 07:59:40",
    );
    h.get_by_label("403m");
    h.get_by_label("640 MiB");
}

#[test]
fn w01_deployment_values_total_is_its_own_query_and_pods_come_from_owner_references() {
    let mut h = tab(&PromScenario::demo(), "Deployments", CHECKOUT);
    checkout_now(&mut h);
    wait_for(&mut h, CADVISOR_1H);
    h.get_by_label(PROXY_SOURCE);
    h.get_by_label(CHECKOUT_NOTE);
    h.get_by_label("workload total 442m");
    h.get_by_label("workload total 670 MiB");
    h.get_by_label("workload total 0");
    h.get_by_label(KSM_1H);
    assert_eq!(
        count(&h, "checkout-api-7d9f8c6b5-2xkqp"),
        3,
        "a line on each chart"
    );
    assert_eq!(count(&h, "checkout-api-7d9f8c6b5-9wq4m"), 3);
    // Never by name: the canary and the gone ReplicaSet's pod are not this Deployment's.
    assert!(!any(&h, "checkout-api-canary-5b7d9c-q8zt1"));
    assert!(!any(&h, "checkout-api-5d6c7b8a9-zz1kq"));
}

#[test]
fn w02_deployment_loading_draws_nothing_and_keeps_now() {
    let (mut h, _clock) = app_over(holding_ranges(&PromScenario::demo()), used());
    open_metrics(&mut h, "Deployments", CHECKOUT);
    // Wave 18: the region is named from the first frame; its label shows from 2 s.
    wait_for(&mut h, "Loading history from Prometheus");
    assert_eq!(count(&h, "asking Prometheus · step 15 s"), 3);
    h.get_by_label("CPU, 1 h, reading");
    assert!(!any(&h, "workload total"), "no total before the answer");
    checkout_now(&mut h);
}

#[test]
fn w03_deployment_gaps_are_named_for_the_workload() {
    let mut h = tab(
        &PromScenario::demo().with_object_gaps(),
        "Deployments",
        CHECKOUT,
    );
    wait_for(&mut h, CADVISOR_1H);
    h.get_by_label(
        "Prometheus has no samples for this workload from 07:17 to 07:23 and from 07:44 to \
         07:46. They are drawn as breaks: not zero, not joined, not filled in.",
    );
}

#[test]
fn w04_deployment_at_seven_days_has_no_data_before_its_pods_first_sample() {
    let mut h = tab(
        &PromScenario::demo().with_short_retention(),
        "Deployments",
        CHECKOUT,
    );
    wait_for(&mut h, CADVISOR_1H);
    pick(&mut h, "7 d");
    wait_for(&mut h, "step 1 h, 169 points");
    assert_eq!(
        count(
            &h,
            "Partial: no data before 15 Jan 05:00 (the source has nothing older)."
        ),
        3
    );
}

#[test]
fn w05_deployment_capped_draws_eight_pods_names_the_rest_and_keeps_the_total() {
    let mut h = tab(
        &PromScenario::demo().with_old_replica_set(),
        "Deployments",
        CHECKOUT,
    );
    wait_for(&mut h, CADVISOR_1H);
    pick(&mut h, "24 h");
    let line = "from Prometheus (cAdvisor), sampled 08:00 · step 6 m, 241 points";
    wait_for(&mut h, line);
    assert_eq!(
        count(
            &h,
            "Partial: 8 of 11 series drawn (at most 8, the highest peaks). Not drawn: \
             checkout-api-6c8d4b7f2-4bq7x, checkout-api-6c8d4b7f2-6tz2k, \
             checkout-api-6c8d4b7f2-8wd5m."
        ),
        2,
        "CPU and memory"
    );
    // The total is the workload's own query, whichever lines are drawn.
    h.get_by_label("workload total 442m");
    h.get_by_label("workload total 670 MiB");
    // Restarts ties at 0 and may draw only old pods; it is still sampled when its total was.
    h.get_by_label("from Prometheus (kube-state-metrics), sampled 08:00 · step 6 m, 241 points");
    assert!(
        !any(&h, "Partial: no data before"),
        "the old pods ran all day"
    );
}

#[test]
fn w06_deployment_without_kube_state_metrics_is_unsupported_never_matched_by_name() {
    let mut h = tab(
        &PromScenario::demo().without_kube_state_metrics(),
        "Deployments",
        CHECKOUT,
    );
    let why = "kube-state-metrics not scraped: kube_pod_owner has no series, so Prometheus \
               cannot tell which pods belong to checkout-api. KubeCortex AI matches pods to a workload \
               through owner references, never by name.";
    wait_for(&mut h, why);
    assert_eq!(count(&h, why), 3);
    assert_eq!(
        count(
            &h,
            "This is not zero. Each pod's own Metrics tab still has its history."
        ),
        3
    );
    assert!(!any(&h, "workload total"));
    assert!(!any(&h, "Pods resolved through owner references"));
    checkout_now(&mut h);
}

#[test]
fn w07_deployment_cached_result_says_its_age() {
    let (mut h, clock) = app_over(demo(&PromScenario::demo()), used());
    open_metrics(&mut h, "Deployments", CHECKOUT);
    pick(&mut h, "6 h");
    wait_for(&mut h, "sampled 08:00 · step 90 s, 241 points");
    clock.advance(40);
    pick(&mut h, "1 h");
    wait_for(&mut h, CADVISOR_1H);
    pick(&mut h, "6 h");
    wait_for(&mut h, "Cached result");
    assert_eq!(
        count(
            &h,
            "read 40 s ago, cached (kept for one step, 90 s) · step 90 s, 241 points"
        ),
        2,
        "Wave 19 (U13): the shared cAdvisor line once, the kube-state-metrics chart's own line"
    );
}

#[test]
fn w08_deployment_source_off() {
    let (mut h, _clock) = app_over(demo(&PromScenario::demo()), off());
    open_metrics(&mut h, "Deployments", CHECKOUT);
    wait_for(&mut h, "Metrics source is off for staging-eu");
    // Wave 38: the Traffic section above History has its own link to the same settings (mock
    // `gred` noprom), so the notice's link is now one of two.
    assert_eq!(h.get_all_by_label("Metrics source settings").count(), 2);
    checkout_now(&mut h);
    assert!(!any(&h, "workload total"));
}

#[test]
fn w09_deployment_proxy_forbidden() {
    let mut h = tab(&forbidden(), "Deployments", CHECKOUT);
    wait_for(&mut h, "Can't read history: no permission");
    h.get_by_label("Use port-forward instead");
    h.get_by_label("See the rule in settings");
    assert!(!any(&h, "workload total"));
}

#[test]
fn w10_deployment_crashlooping_pods_count_restarts_and_start_inside_the_hour() {
    let mut h = tab(&PromScenario::demo(), "Deployments", "payments-gateway");
    wait_for(
        &mut h,
        "sum over all 2 pods, from metrics-server, sampled 07:59:40",
    );
    h.get_by_label("230m");
    h.get_by_label("471 MiB");
    wait_for(&mut h, CADVISOR_1H);
    h.get_by_label("workload total 202m");
    h.get_by_label("workload total 406 MiB");
    h.get_by_label("workload total 33");
    assert_eq!(
        count(
            &h,
            "Partial: no data before 07:08 (the source has nothing older)."
        ),
        3
    );
    h.get_by_label_contains(
        "Deployment → ReplicaSets payments-gateway-5f8c9d7b6, payments-gateway-66b4d7c8f → 2 pods",
    );
}

#[test]
fn w11_statefulset_pending_pod_has_no_series_and_no_total_now() {
    let mut h = tab(&PromScenario::demo(), "StatefulSets", "fraud-score");
    wait_for(
        &mut h,
        "No workload total now: fraud-score-1 has no metrics-server sample (Pending). Per pod: \
         fraud-score-0 410m, 1090 MiB.",
    );
    wait_for(&mut h, CADVISOR_1H);
    h.get_by_label(
        "Pods resolved through owner references: StatefulSet → 2 pods, matched in Prometheus by \
         kube_pod_owner, never by name. Each header's workload total is the workload's own query, \
         not a sum of the lines drawn. No series: fraud-score-1 (Pending, never ran).",
    );
    h.get_by_label("workload total 420m");
    h.get_by_label("workload total 1100 MiB");
}

#[test]
fn w12_daemonset_pod_on_the_notready_node_has_no_sample_now_and_no_total_share() {
    let mut h = tab(&PromScenario::demo(), "DaemonSets", "node-exporter");
    wait_for(
        &mut h,
        "No workload total now: node-exporter-m2zt8 has no metrics-server sample (Running). Per \
         pod: node-exporter-4xk2p 12m, 24 MiB; node-exporter-7hn3d 13m, 25 MiB; \
         node-exporter-b9qw6 11m, 23 MiB.",
    );
    wait_for(&mut h, CADVISOR_1H);
    h.get_by_label_contains("DaemonSet → 4 pods");
    h.get_by_label("workload total 37m");
    h.get_by_label("workload total 73 MiB");
}

#[test]
fn a_workload_or_claim_started_at_its_creation_time_names_why_data_starts_then() {
    use super::object_tab::Subject;
    use kubecortex_api::{StartReason, Started};
    use std::time::{Duration, UNIX_EPOCH};
    // Created at 1 800 000 000 s (500 000 h): 1 800 000 000 000 ms.
    let created = UNIX_EPOCH.checked_add(Duration::from_hours(500_000));
    let at = |reason| {
        Some(Started {
            at_millis: 1_800_000_000_000,
            reason,
        })
    };
    assert_eq!(
        Subject::Workload.started(created),
        at(StartReason::FirstPodStarted)
    );
    assert_eq!(
        Subject::Claim.started(created),
        at(StartReason::VolumeBound)
    );
    assert_eq!(Subject::Node.started(created), at(StartReason::NodeJoined));
    // No creation time: no reason is made up; a leading run reads "the source has nothing older".
    assert_eq!(Subject::Workload.started(None), None);
}
