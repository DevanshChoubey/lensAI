//! The pod Metrics tab's phase 2 additions (Wave 17): network and filesystem I/O, one test per
//! mock state p01 to p07 (`design/mock/NOTES.md`, "Pod tab states (phase 2 additions)"). Rows are
//! fictional (rule E7).
//!
//! provenance: derived. Values come from the fixture inputs in kubecortex-api's
//! `fixture_backend/metrics_demo.rs` (`pod_io` per pod) and `metrics_scenarios.rs`, worked by hand
//! here, never read back from the engine:
//! - payments-gateway-66b4d7c8f-lm5sd: eth0 rx 419 KiB/s and tx 275 KiB/s, filesystem read
//!   11 KiB/s and write 50 KiB/s, no wobble; created 52 minutes before 08:00, so at 15 s steps the
//!   first sample is 07:08 and every chart says the pod started then.
//! - checkout-api-7d9f8c6b5-2xkqp: rx 96, tx 64, read 2, write 8 KiB/s; 3 h 12 min old (since
//!   04:48), so at 7 d (hourly samples on the hour) the first sample is 15 Jan 05:00. Capped
//!   (`with_debug_containers`): ten containers, so CPU, memory and restarts draw eight; network
//!   and filesystem are pod queries with one rx/tx or read/write pair, never capped.
//! - Steps, gaps and the cache as in `tests_node.rs`; the pod tab draws five charts.

use super::tests::{H, any, app_over, count, demo, open_metrics, pick, used, wait_for};
use egui_kittest::kittest::Queryable;
use kubecortex_api::PromScenario;

const GATEWAY: &str = "payments-gateway-66b4d7c8f-lm5sd";
const CHECKOUT: &str = "checkout-api-7d9f8c6b5-2xkqp";
const CADVISOR_1H: &str = "from Prometheus (cAdvisor), sampled 08:00 · step 15 s, 241 points";

fn tab(prom: &PromScenario, pod: &str) -> H {
    let (mut h, _clock) = app_over(demo(prom), used());
    open_metrics(&mut h, "Pods", pod);
    h
}

#[test]
fn p01_pod_network_and_filesystem_show_each_line_latest_never_a_sum() {
    let mut h = tab(&PromScenario::demo(), GATEWAY);
    wait_for(&mut h, CADVISOR_1H);
    h.get_by_label("latest rx 419 tx 275");
    h.get_by_label("latest read 11 write 50");
    h.get_by_label("KiB/s, rx and tx per interface");
    h.get_by_label("rx eth0");
    h.get_by_label("tx eth0");
    h.get_by_label("Network, 1 h");
    h.get_by_label("Filesystem I/O, 1 h");
    // CPU, memory, network and filesystem I/O name cAdvisor.
    assert_eq!(count(&h, CADVISOR_1H), 1, "Wave 19 (U13): one shared line");
}

#[test]
fn p02_pod_filesystem_unsupported_keeps_the_other_charts() {
    let mut h = tab(
        &PromScenario::demo().without_pod_fs("payments", GATEWAY),
        GATEWAY,
    );
    wait_for(
        &mut h,
        "cAdvisor reports no filesystem I/O for this pod: container_fs_reads_bytes_total and \
         container_fs_writes_bytes_total have no series for it.",
    );
    h.get_by_label("Unsupported");
    h.get_by_label("latest rx 419 tx 275");
    assert!(!any(&h, "latest read"), "no filesystem figure is made up");
    assert!(!any(&h, "Filesystem I/O, 1 h"));
}

#[test]
fn p03_pod_cached_result_says_its_age_on_every_chart() {
    let (mut h, clock) = app_over(demo(&PromScenario::demo()), used());
    open_metrics(&mut h, "Pods", GATEWAY);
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
        "Wave 19 (U13): the shared cAdvisor line once, restarts' kube-state-metrics line"
    );
}

#[test]
fn p04_pod_gaps_run_through_the_network_and_filesystem_charts() {
    let mut h = tab(
        &PromScenario::demo().with_gaps("payments", GATEWAY),
        GATEWAY,
    );
    wait_for(&mut h, CADVISOR_1H);
    h.get_by_label("Gaps in the data");
    h.get_by_label_contains("from 07:17 to 07:23 and from 07:44 to 07:46");
    // The network and filesystem charts are drawn with the same breaks.
    h.get_by_label("latest rx 419 tx 275");
    h.get_by_label("latest read 11 write 50");
}

#[test]
fn p05_pod_at_seven_days_network_and_filesystem_carry_the_same_no_data_before() {
    let mut h = tab(&PromScenario::demo(), CHECKOUT);
    wait_for(&mut h, CADVISOR_1H);
    pick(&mut h, "7 d");
    wait_for(&mut h, "step 1 h, 169 points");
    assert_eq!(
        count(
            &h,
            "Partial: no data before 15 Jan 05:00 (the pod started then)."
        ),
        5,
        "CPU, memory, restarts, network and filesystem I/O"
    );
    h.get_by_label("latest rx 96 tx 64");
    h.get_by_label("latest read 2 write 8");
}

#[test]
fn p06_pod_capped_containers_never_cap_network_and_filesystem() {
    let mut h = tab(
        &PromScenario::demo().with_debug_containers("checkout", CHECKOUT),
        CHECKOUT,
    );
    wait_for(&mut h, CADVISOR_1H);
    assert_eq!(count(&h, "Partial: 8 of 10 series drawn"), 3);
    h.get_by_label("latest rx 96 tx 64");
    h.get_by_label("latest read 2 write 8");
    h.get_by_label("rx eth0");
    h.get_by_label("write");
}

#[test]
fn p07_pod_without_kube_state_metrics_makes_only_restarts_unsupported() {
    let mut h = tab(&PromScenario::demo().without_kube_state_metrics(), GATEWAY);
    wait_for(
        &mut h,
        "kube-state-metrics not scraped: kube_pod_container_status_restarts_total has no series.",
    );
    assert_eq!(count(&h, "Unsupported"), 1);
    h.get_by_label("latest rx 419 tx 275");
    h.get_by_label("latest read 11 write 50");
    assert_eq!(count(&h, CADVISOR_1H), 1, "Wave 19 (U13): one shared line");
}
