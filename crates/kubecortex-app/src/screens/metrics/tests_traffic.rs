//! The Traffic section of a workload's Metrics tab (Wave 38) over `FixtureBackend`, one test per
//! mock state (`gred`: values, partial, nomesh, noprom; `design/mock/index.html`).
//!
//! provenance: derived. The scripted figures are in kubecortex-api's
//! `fixture_backend/metrics_demo_traffic.rs`; the strings below are those figures shown by hand:
//! `182_000` milli/s is "182/s"; `4_000` ppm is "0.4%"; p50 38 ms; p95 640 ms; `110_000` ppm is "11%".
//! Per pod: `61_000` and `60_000` milli/s are "61/s" and "60/s"; `3_000`, `2_000` and `8_000` ppm are
//! "0.3%", "0.2%" and "0.8%"; p95 120, 118 and `1_900` ms are "120 ms", "118 ms" and "1.9 s";
//! throttled `20_000`, `30_000` and `310_000` ppm are "2%", "3%" and "31%" (below 10% a share has
//! tenths, and no ".0"). The odd pod is k7c2n: its
//! p95 `1_900` is at least 4 times the others' lower-middle median 118 and 100 ms above it, and
//! its throttling `310_000` is `290_000` above `20_000` (at least `200_000`).

use super::tests::{H, any, app_over, demo, off, open_metrics, used, wait_for};
use egui_kittest::kittest::Queryable;
use kubecortex_api::PromScenario;

fn traffic(prom: &PromScenario) -> H {
    let (mut h, _clock) = app_over(demo(prom), used());
    open_metrics(&mut h, "Deployments", "checkout-api");
    h
}

#[test]
fn values_show_the_tiles_the_pods_and_the_odd_one_out() {
    let mut h = traffic(&PromScenario::demo().with_traffic());
    wait_for(&mut h, "182/s");
    for text in [
        "Requests",
        "Errors (5xx)",
        "0.4%",
        "Latency p50",
        "38 ms",
        "Latency p95",
        "640 ms",
        "CPU throttled",
        "11%",
        "Odd one out",
        "1.9 s",
        "31%",
        "k7c2n stands out: p95 is 1.9 s against 118 ms on the other pods; 31% of its CPU \
         periods are throttled against 2%.",
    ] {
        assert!(any(&h, text), "no {text:?} on screen");
    }
    assert!(any(&h, "From Prometheus"));
    assert!(any(&h, "Errors count 5xx answers only."));
    assert!(!any(&h, "Partial:"));
}

#[test]
fn a_pod_with_no_series_is_named_in_one_partial_line_and_two_pods_mark_no_one() {
    let mut h = traffic(
        &PromScenario::demo()
            .with_traffic()
            .without_pod_traffic("checkout", "checkout-api-7d9f8c6b5-k7c2n"),
    );
    wait_for(
        &mut h,
        "Partial: 1 of 3 pods have no series (k7c2n). The workload figures leave them out.",
    );
    assert!(any(&h, "No series"));
    // Two pods are too few to point at one.
    assert!(!any(&h, "Odd one out"));
}

#[test]
fn without_a_mesh_the_request_tiles_are_unsupported_and_throttling_is_still_shown() {
    let mut h = traffic(&PromScenario::demo().with_traffic().without_mesh());
    wait_for(&mut h, "Latency p50 and p95");
    assert!(any(
        &h,
        "No request series for these pods. This is not zero."
    ));
    assert!(any(&h, "11%"), "throttling still shown");
    assert!(any(&h, "(no series)"));
    assert!(!any(&h, "182/s"));
}

#[test]
fn with_no_prometheus_set_the_section_is_one_line_with_the_way_to_set_it() {
    let (mut h, _clock) = app_over(demo(&PromScenario::demo()), off());
    open_metrics(&mut h, "Deployments", "checkout-api");
    wait_for(
        &mut h,
        "Not set: no Prometheus is set for staging-eu, so requests, errors, latency and \
         throttling are not read.",
    );
    // One link in this section and one in the History notice below it.
    assert_eq!(h.get_all_by_label("Metrics source settings").count(), 2);
}
