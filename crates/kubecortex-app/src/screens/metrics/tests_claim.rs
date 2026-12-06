//! The claim's Metrics tab (Wave 17 phase 2) over `FixtureBackend`, one test per mock state v01
//! to v09 (`design/mock/NOTES.md`, "PVC states"). Rows are fictional (rule E7).
//!
//! provenance: derived. Values come from the fixture inputs in kubecortex-api's
//! `fixture_backend/metrics_demo_objects.rs` (`pvc_series`, `claims`) and `metrics_scenarios.rs`,
//! worked by hand here, never read back from the engine:
//! - data-fraud-score-0 is Bound to pvc-3f2a91c0 and requests 20Gi (its spec, shown as written).
//!   Used is 7 GiB + 256 MiB = 7.25 GiB, shown 7.3 (used rounds up to the tenth); capacity is
//!   20 957 446 144 bytes = 19.518... GiB, shown 19.5 (capacity rounds down). Both have samples
//!   at 08:00, the window's end.
//! - data-fraud-score-1 is Pending with no volume.
//! - Steps, gaps, retention and the cache as in `tests_node.rs`.

use super::tests::{
    H, PROXY_SOURCE, any, app_over, count, demo, forbidden, holding_ranges, off, open_metrics,
    pick, used, wait_for,
};
use egui_kittest::kittest::Queryable;
use kubecortex_api::PromScenario;

const BOUND: &str = "data-fraud-score-0";
const PENDING: &str = "data-fraud-score-1";
const KUBELET_1H: &str = "from Prometheus (kubelet), sampled 08:00 · step 15 s, 241 points";
const SPEC: &str = "the claim's spec, from the API. metrics-server has no volume figures; use and \
                    capacity come from Prometheus, below.";

fn tab(prom: &PromScenario, claim: &str) -> H {
    let (mut h, _clock) = app_over(demo(prom), used());
    open_metrics(&mut h, "Volume claims", claim);
    h
}

fn requested(h: &mut H) {
    wait_for(h, SPEC);
    h.get_by_label("20Gi");
}

#[test]
fn v01_claim_values_requested_from_the_api_and_used_against_capacity() {
    let mut h = tab(&PromScenario::demo(), BOUND);
    requested(&mut h);
    wait_for(&mut h, KUBELET_1H);
    h.get_by_label(PROXY_SOURCE);
    h.get_by_label("latest used 7.3 of 19.5 GiB");
    h.get_by_label("used");
    h.get_by_label("capacity");
}

#[test]
fn v02_claim_loading_draws_nothing_and_keeps_the_spec() {
    let (mut h, _clock) = app_over(holding_ranges(&PromScenario::demo()), used());
    open_metrics(&mut h, "Volume claims", BOUND);
    // Wave 18: the region is named from the first frame; its label shows from 2 s.
    wait_for(&mut h, "Loading history from Prometheus");
    h.get_by_label("Volume, 1 h, reading");
    assert_eq!(count(&h, "asking Prometheus · step 15 s"), 1);
    assert!(!any(&h, "latest used"));
    requested(&mut h);
}

#[test]
fn v03_claim_gaps_are_named_for_the_volume_claim() {
    let mut h = tab(&PromScenario::demo().with_object_gaps(), BOUND);
    wait_for(&mut h, KUBELET_1H);
    h.get_by_label(
        "Prometheus has no samples for this volume claim from 07:17 to 07:23 and from 07:44 to \
         07:46. They are drawn as breaks: not zero, not joined, not filled in.",
    );
}

#[test]
fn v04_claim_at_seven_days_has_no_data_before_the_source_retention() {
    let mut h = tab(&PromScenario::demo().with_short_retention(), BOUND);
    wait_for(&mut h, KUBELET_1H);
    pick(&mut h, "7 d");
    wait_for(
        &mut h,
        "from Prometheus (kubelet), sampled 08:00 · step 1 h, 169 points",
    );
    h.get_by_label("Partial: no data before 10 Jan 15:00 (the source has nothing older).");
    h.get_by_label("latest used 7.3 of 19.5 GiB");
}

#[test]
fn v05_claim_without_volume_stats_is_unsupported_not_zero_use() {
    let mut h = tab(&PromScenario::demo().without_volume_stats(), BOUND);
    wait_for(
        &mut h,
        "Kubelet volume stats not scraped: kubelet_volume_stats_used_bytes and \
         kubelet_volume_stats_capacity_bytes have no series.",
    );
    h.get_by_label("Unsupported");
    h.get_by_label("This is not zero use. The claim's requested size is above, from the API.");
    assert!(!any(&h, "latest used"));
    requested(&mut h);
}

#[test]
fn v06_claim_cached_result_says_its_age() {
    let (mut h, clock) = app_over(demo(&PromScenario::demo()), used());
    open_metrics(&mut h, "Volume claims", BOUND);
    pick(&mut h, "6 h");
    wait_for(&mut h, "sampled 08:00 · step 90 s, 241 points");
    clock.advance(40);
    pick(&mut h, "1 h");
    wait_for(&mut h, KUBELET_1H);
    pick(&mut h, "6 h");
    wait_for(&mut h, "Cached result");
    h.get_by_label(
        "from Prometheus (kubelet), sampled 08:00 · read 40 s ago, cached (kept for one step, \
         90 s) · step 90 s, 241 points",
    );
}

#[test]
fn v07_claim_source_off_keeps_the_spec() {
    let (mut h, _clock) = app_over(demo(&PromScenario::demo()), off());
    open_metrics(&mut h, "Volume claims", BOUND);
    wait_for(&mut h, "Metrics source is off for staging-eu");
    h.get_by_label("Metrics source settings");
    requested(&mut h);
    assert!(!any(&h, "latest used"));
}

#[test]
fn v08_claim_proxy_forbidden() {
    let mut h = tab(&forbidden(), BOUND);
    wait_for(&mut h, "Can't read history: no permission");
    h.get_by_label("Use port-forward instead");
    h.get_by_label("See the rule in settings");
    assert!(!any(&h, "latest used"));
}

#[test]
fn v09_pending_claim_has_no_volume_yet_not_zero_use() {
    let mut h = tab(&PromScenario::demo(), PENDING);
    wait_for(&mut h, "No volume yet");
    h.get_by_label(
        "data-fraud-score-1 is Pending: no volume is bound, so the kubelet has nothing to report. \
         This is not zero use.",
    );
    requested(&mut h);
    assert!(!any(&h, "latest used"));
    assert!(
        !any(&h, "Volume, 1 h"),
        "no chart for a volume that does not exist"
    );
}
