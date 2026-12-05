//! The node's Metrics tab (Wave 17 phase 2) over `FixtureBackend`, one test per mock state
//! n01 to n13 (`design/mock/NOTES.md`, "Node states"). Rows are fictional (rule E7).
//!
//! provenance: derived. Values come from the fixture inputs in kubecortex-api's
//! `fixture_backend/metrics_demo_objects.rs` (node series), `demo_kinds.rs` (`metrics()`, node
//! use now) and `metrics_scenarios.rs` (the state builders), worked by hand here, never read back
//! from the engine:
//! - The test clock stands at the fixture epoch, 1 800 000 000 s = Fri 15 Jan 2027 08:00:00 UTC.
//!   metrics-server's node samples are dated 30 s earlier: 07:59:30.
//! - ip-10-4-2-57 now: 3720 m; 15 309 210 KiB = 15 676 631 040 bytes = 14 950.4 MiB, shown 14 951
//!   MiB (memory used rounds up). Its pods now: five of the demo's staging-eu pods run on it,
//!   against 58 allocatable (the Nodes screen's own count, `nodes/tests.rs`).
//! - ip-10-4-2-57 history, no wobble: CPU used 1240 m, memory available 6400 MiB, 23 pods; `/`
//!   41 GiB + 330 MiB = 41.32 GiB free, shown 41.3 (free rounds down), `/var/lib/kubelet` 18 GiB
//!   + 900 MiB = 18.88 GiB, shown 18.8.
//! - Steps (owner answer 4): 1 h at 15 s, 3600 / 15 + 1 = 241 points (both ends, as the pod tab
//!   counts); 6 h at 90 s, 241; 24 h at 6 min, 241; 7 d at 1 h, 168 + 1 = 169.
//! - Gaps (`with_object_gaps`): samples 43 to 37 and 16 to 14 minutes before 08:00 are missing,
//!   so 07:17 to 07:23 and 07:44 to 07:46.
//! - Short retention (`with_short_retention`): 4 d 17 h 50 min kept, so nothing before
//!   15 Jan 08:00 minus that = 10 Jan 14:10; at 7 d the samples fall on whole hours (8 Jan
//!   08:00 plus k hours), so the first one with data is 10 Jan 15:00, which the note names.
//! - ip-10-4-1-90 joined 2 days ago (series since 13 Jan 08:00) and has no metrics-server sample;
//!   one demo pod is on it, so 1 of 58. History: 310 m, 13 000 MiB, 4 pods.
//! - Eleven mountpoints (`with_many_mountpoints`): free 10 + k GiB for k = 0..10, so the eight
//!   highest are /mnt/disk-03 to /mnt/disk-10 and disk-00 to disk-02 are not drawn.
//! - n09 counts (`without_node_label`): 1236, 4 and 44 series without a `node` label.

use super::tests::{
    H, PROXY_SOURCE, any, app_over, app_sized, count, demo, forbidden, holding_ranges, off,
    open_metrics, pick, used, wait_for,
};
use egui_kittest::kittest::Queryable;
use kubecortex_api::PromScenario;

const N2: &str = "ip-10-4-2-57.example.internal";
const N4: &str = "ip-10-4-1-90.example.internal";
const SAMPLED_1H: &str = "from Prometheus (node-exporter), sampled 08:00 · step 15 s, 241 points";
const PODS_1H: &str = "from Prometheus (kube-state-metrics), sampled 08:00 · step 15 s, 241 points";

fn node_tab(prom: &PromScenario, node: &str) -> H {
    let (mut h, _clock) = app_over(demo(prom), used());
    open_metrics(&mut h, "Nodes", node);
    h
}

fn node_now(h: &mut H) {
    wait_for(
        h,
        "from metrics-server, sampled 07:59:30 (memory: working set)",
    );
    h.get_by_label("3720m");
    h.get_by_label("14951 MiB");
    wait_for(h, "5 of 58");
    h.get_by_label("from the API (pods watch), live");
}

#[test]
fn n01_node_values_now_and_history_with_a_hover_read_out() {
    // Tall enough that the second row of charts is on screen to hover.
    let (mut h, _clock) = app_sized(
        demo(&PromScenario::demo()),
        used(),
        egui::vec2(1440.0, 1400.0),
    );
    open_metrics(&mut h, "Nodes", N2);
    node_now(&mut h);
    wait_for(&mut h, SAMPLED_1H);
    h.get_by_label(PROXY_SOURCE);
    assert_eq!(
        count(&h, SAMPLED_1H),
        1,
        "Wave 19 (U13): CPU, memory and filesystem share one node-exporter line, said once"
    );
    h.get_by_label("latest 1240m");
    h.get_by_label("latest 6400 MiB");
    // Mountpoints are never summed: they can share a device.
    h.get_by_label("no total: mounts can share a device");
    let rect = h.get_by_label("Filesystem free, 1 h").rect();
    h.hover_at(egui::pos2(rect.right() - 14.0, rect.center().y));
    h.run_steps(2);
    h.get_by_label_contains("Filesystem free, 1 h. ");
    assert!(any(&h, "/ 41.3 GiB"), "free rounds down to the tenth");
    assert!(any(&h, "/var/lib/kubelet 18.8 GiB"));
}

#[test]
fn n02_node_pod_count_chart_comes_from_kube_state_metrics_on_the_second_row() {
    let mut h = node_tab(&PromScenario::demo(), N2);
    wait_for(&mut h, PODS_1H);
    h.get_by_label("latest 23");
    // Two charts per row: CPU and memory, then filesystem and pods.
    let cpu = h.get_by_label("CPU used, 1 h").rect();
    let pods = h.get_by_label("Pods, 1 h").rect();
    assert!(pods.min.y > cpu.max.y, "the pod chart is on the second row");
}

#[test]
fn n03_node_loading_draws_nothing_until_prometheus_answers() {
    let (mut h, _clock) = app_over(holding_ranges(&PromScenario::demo()), used());
    open_metrics(&mut h, "Nodes", N2);
    // Wave 18: the region is named from the first frame; its label shows from 2 s.
    wait_for(&mut h, "Loading history from Prometheus");
    assert_eq!(count(&h, "asking Prometheus · step 15 s"), 4);
    h.get_by_label("CPU used, 1 h, reading");
    h.get_by_label("Pods, 1 h, reading");
    assert!(!any(&h, "points"), "no source line before the answer");
    // "Now" does not wait for Prometheus.
    node_now(&mut h);
}

#[test]
fn n04_node_gaps_are_named_and_never_joined() {
    let mut h = node_tab(&PromScenario::demo().with_object_gaps(), N2);
    wait_for(&mut h, SAMPLED_1H);
    h.get_by_label("Gaps in the data");
    h.get_by_label(
        "Prometheus has no samples for this node from 07:17 to 07:23 and from 07:44 to 07:46. \
         They are drawn as breaks: not zero, not joined, not filled in.",
    );
}

#[test]
fn n05_node_at_seven_days_has_no_data_before_the_source_retention() {
    let mut h = node_tab(&PromScenario::demo().with_short_retention(), N2);
    wait_for(&mut h, SAMPLED_1H);
    pick(&mut h, "7 d");
    let line = "from Prometheus (node-exporter), sampled 08:00 · step 1 h, 169 points";
    wait_for(&mut h, line);
    assert_eq!(
        count(
            &h,
            "Partial: no data before 10 Jan 15:00 (the source has nothing older)."
        ),
        4,
        "every chart carries the note"
    );
}

#[test]
fn n06_node_that_joined_two_days_ago_has_no_data_before_it_joined_and_no_sample_now() {
    let mut h = node_tab(&PromScenario::demo(), N4);
    wait_for(&mut h, "metrics-server has no sample for this node");
    h.get_by_label("no sample");
    wait_for(&mut h, "1 of 58");
    pick(&mut h, "7 d");
    wait_for(&mut h, "step 1 h, 169 points");
    assert_eq!(
        count(
            &h,
            "Partial: no data before 13 Jan 08:00 (the node joined then)."
        ),
        4
    );
    h.get_by_label("latest 310m");
    h.get_by_label("latest 13000 MiB");
    h.get_by_label("latest 4");
}

#[test]
fn n07_node_with_eleven_mountpoints_draws_the_eight_highest_and_names_the_rest() {
    let mut h = node_tab(&PromScenario::demo().with_many_mountpoints(N2), N2);
    wait_for(&mut h, SAMPLED_1H);
    pick(&mut h, "24 h");
    wait_for(&mut h, "step 6 m, 241 points");
    h.get_by_label(
        "Partial: 8 of 11 series drawn (at most 8, the highest peaks). Not drawn: /mnt/disk-00, \
         /mnt/disk-01, /mnt/disk-02.",
    );
    for k in 3..=10 {
        h.get_by_label(&format!("/mnt/disk-{k:02}"));
    }
    assert!(h.query_by_label("/mnt/disk-00").is_none());
    h.get_by_label("no total: mounts can share a device");
}

#[test]
fn n08_node_exporter_missing_makes_its_three_charts_unsupported_and_keeps_the_pod_count() {
    let mut h = node_tab(&PromScenario::demo().without_node_exporter(), N2);
    wait_for(&mut h, PODS_1H);
    for metric in [
        "node_cpu_seconds_total",
        "node_memory_MemAvailable_bytes",
        "node_filesystem_avail_bytes",
    ] {
        h.get_by_label(&format!(
            "node-exporter not scraped: {metric} has no series."
        ));
    }
    assert_eq!(count(&h, "Unsupported"), 3);
    assert_eq!(
        count(
            &h,
            "This is not zero. Pod count still comes from kube-state-metrics."
        ),
        3
    );
    h.get_by_label("latest 23");
    assert!(!any(&h, "latest 1240m"), "no CPU figure is made up");
}

#[test]
fn n09_node_exporter_without_a_node_label_is_unsupported_never_inferred_from_instance() {
    let mut h = node_tab(&PromScenario::demo().without_node_label(), N2);
    wait_for(&mut h, PODS_1H);
    for (metric, n) in [
        ("node_cpu_seconds_total", 1236),
        ("node_memory_MemAvailable_bytes", 4),
        ("node_filesystem_avail_bytes", 44),
    ] {
        h.get_by_label(&format!(
            "No node label on node-exporter series: {metric} has {n} series and none carries a \
             node label. KubeCortex AI does not work out the node from instance."
        ));
    }
    assert_eq!(
        count(
            &h,
            "This is not zero. A scrape config that copies the pod's node name into a node label \
             fixes it."
        ),
        3
    );
    h.get_by_label("latest 23");
}

#[test]
fn n10_node_cached_result_says_its_age_and_the_step_it_is_kept_for() {
    let (mut h, clock) = app_over(demo(&PromScenario::demo()), used());
    open_metrics(&mut h, "Nodes", N2);
    pick(&mut h, "6 h");
    let fresh = "from Prometheus (node-exporter), sampled 08:00 · step 90 s, 241 points";
    wait_for(&mut h, fresh);
    // Away and back within one step (90 s at 6 h): the same answer, not asked again. The 1 h
    // answer read on opening is older than its own step (15 s) by then, so 1 h is read again.
    clock.advance(40);
    pick(&mut h, "1 h");
    wait_for(&mut h, SAMPLED_1H);
    pick(&mut h, "6 h");
    wait_for(&mut h, "Cached result");
    h.get_by_label(
        "Read from Prometheus 40 s ago and kept for one step (90 s), so opening this tab again \
         did not ask again. It is read again after the step, or now.",
    );
    assert_eq!(
        count(
            &h,
            "read 40 s ago, cached (kept for one step, 90 s) · step 90 s, 241 points"
        ),
        2,
        "Wave 19 (U13): the shared node-exporter line once, the Pods chart's own line"
    );
    h.get_by_label("Read again");
}

#[test]
fn n11_node_source_off_links_to_settings_and_keeps_now() {
    let (mut h, _clock) = app_over(demo(&PromScenario::demo()), off());
    open_metrics(&mut h, "Nodes", N2);
    wait_for(&mut h, "Metrics source is off for staging-eu");
    h.get_by_label(
        "No Prometheus is queried on this context. The \"now\" figures above come from \
         metrics-server and are not affected.",
    );
    h.get_by_label("Metrics source settings");
    node_now(&mut h);
    assert!(!any(&h, "CPU used, 1 h"), "no chart");
}

#[test]
fn n12_node_proxy_forbidden_offers_port_forward_and_the_rule() {
    let mut h = node_tab(&forbidden(), N2);
    wait_for(&mut h, "Can't read history: no permission");
    h.get_by_label(
        "Your account may not use services/proxy in monitoring (the API server answered 403). \
         You may use pods/portforward there, which does not need the proxy.",
    );
    h.get_by_label("Use port-forward instead");
    h.get_by_label("See the rule in settings");
    assert!(!any(&h, "CPU used, 1 h"), "no chart");
}

#[test]
fn n13_node_at_seven_days_steps_one_hour() {
    let mut h = node_tab(&PromScenario::demo(), N2);
    wait_for(&mut h, SAMPLED_1H);
    pick(&mut h, "7 d");
    let line = "from Prometheus (node-exporter), sampled 08:00 · step 1 h, 169 points";
    wait_for(&mut h, line);
    assert_eq!(count(&h, line), 1, "Wave 19 (U13): said once");
    h.get_by_label("CPU used, 7 d");
    h.get_by_label("Pods, 7 d");
    h.get_by_label("latest 1240m");
    assert!(!any(&h, "Partial"), "the demo node has a week of data");
}
