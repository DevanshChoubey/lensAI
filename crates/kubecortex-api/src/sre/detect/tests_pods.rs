//! Restart, OomKill and ProbeFailing. Thresholds are **P** (3 kills in 2 h, 10 events in 10 min,
//! 7 days of baseline), `docs/plans/wave-8.md`; expected values are hand arithmetic. The event
//! reason `Unhealthy` is **pending K** (no documentation URL recorded).

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::testkit::{ago, blank, obj, read};
use super::{Outcome, detect_all};
use crate::sre::Thresholds;
use kubecortex_core::sre::{DetectorKind as D, OomSighting, ReadingValue, RestartBaseline};
use kubecortex_core::{EventRow, EventType, PodPhase, PodRow, ReadyCount, ResourceKind as K};

fn pod(name: &str, restarts: u32) -> PodRow {
    PodRow {
        namespace: "payments".to_owned(),
        name: name.to_owned(),
        phase: PodPhase::Running,
        status: "Running".to_owned(),
        ready: ReadyCount { ready: 1, total: 1 },
        restarts,
        node: Some("n".to_owned()),
        created: Some(ago(600)),
    }
}

fn pod_ref(name: &str) -> kubecortex_core::ObjectRef {
    obj(K::Pod, Some("payments"), name)
}

/// derived (P): 3 kills in 2 h of one container is a finding; 2 is not; a kill at 121 min is
/// outside the window (so 2 inside + 1 outside = no finding); a second container counts apart.
#[test]
fn oom_needs_three_kills_of_one_container_in_two_hours() {
    let kill = |c: &str, m: u64| OomSighting {
        pod: pod_ref("api-1"),
        container: c.to_owned(),
        at: ago(m),
    };
    let cases: [(Vec<OomSighting>, usize); 4] = [
        (vec![kill("app", 10), kill("app", 50), kill("app", 119)], 1),
        (vec![kill("app", 10), kill("app", 50)], 0),
        (vec![kill("app", 10), kill("app", 50), kill("app", 121)], 0),
        (vec![kill("app", 10), kill("app", 50), kill("side", 60)], 0),
    ];
    for (sightings, expected) in cases {
        let mut i = blank();
        i.oom_sightings = read(sightings);
        assert_eq!(
            detect_all(&i, &Thresholds::default()).of(D::OomKill).len(),
            expected
        );
    }
}

/// derived (P, baseline 7 days): restarts with no baseline are a finding that says
/// "baseline: 0 of 7 days"; 3 days is still not enough; 7 days and restarts within the
/// baseline's max (2 <= 2) is no finding; 3 > 2 is; zero restarts never is.
#[test]
fn restarts_are_judged_against_a_baseline_only_when_it_has_seven_days() {
    let baseline = |days, max| RestartBaseline {
        pod: pod_ref("api-1"),
        days_covered: days,
        normal_max: max,
    };
    let cases = [
        (2, None, 1, "0 of 7 days"),
        (2, Some(baseline(3, 5)), 1, "3 of 7 days"),
        (2, Some(baseline(7, 2)), 0, ""),
        (3, Some(baseline(7, 2)), 1, ""),
        (0, None, 0, ""),
    ];
    for (restarts, b, expected, said) in cases {
        let mut i = blank();
        i.pods = read(vec![pod("api-1", restarts)]);
        if let Some(b) = b {
            i.restart_baselines = read(vec![b]);
        }
        let d = detect_all(&i, &Thresholds::default());
        let found = d.of(D::Restart);
        assert_eq!(found.len(), expected, "{restarts}");
        if !said.is_empty() {
            assert!(
                found[0]
                    .readings
                    .iter()
                    .any(|r| matches!(&r.value, ReadingValue::Text(t) if t.contains(said))),
                "{said}"
            );
        }
    }
}

fn unhealthy(count: u32, first: u64, last: u64) -> EventRow {
    EventRow {
        namespace: "payments".to_owned(),
        involved: ("Pod".to_owned(), "api-1".to_owned()),
        event_type: EventType::Warning,
        reason: "Unhealthy".to_owned(),
        message: "Readiness probe failed".to_owned(),
        count,
        first_seen: Some(ago(first)),
        last_seen: Some(ago(last)),
    }
}

/// derived (P, 10 in 10 min): 10 events all inside 10 min is a finding, 9 is not; an event
/// series that started 30 min ago cannot be placed in the window, so it is reported as not
/// checked rather than counted or dropped silently.
#[test]
fn probe_failures_are_counted_in_the_window_and_long_series_are_not_checked() {
    for (count, expected) in [(10, 1), (9, 0)] {
        let mut i = blank();
        i.events = read(vec![unhealthy(count, 9, 1)]);
        assert_eq!(
            detect_all(&i, &Thresholds::default())
                .of(D::ProbeFailing)
                .len(),
            expected
        );
    }
    let mut i = blank();
    i.events = read(vec![unhealthy(500, 30, 1)]);
    let d = detect_all(&i, &Thresholds::default());
    assert_eq!(d.of(D::ProbeFailing).len(), 0);
    match d.outcome(D::ProbeFailing) {
        Some(Outcome::Ran { unchecked }) => assert_eq!(unchecked.len(), 1),
        other => panic!("{other:?}"),
    }
}

/// derived (A1): sightings not kept means OomKill is `Unsupported`, not "no kills".
#[test]
fn unread_sightings_make_oom_unsupported() {
    assert!(matches!(
        detect_all(&blank(), &Thresholds::default()).outcome(D::OomKill),
        Some(Outcome::Unsupported { .. })
    ));
}
