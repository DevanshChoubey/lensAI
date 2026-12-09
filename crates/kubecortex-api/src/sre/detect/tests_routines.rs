//! Helm, certificate, event spike, risky config, version support and the volume stub. Thresholds
//! are **P** (`docs/plans/wave-8.md`): Helm pending 10 min, certificate 30 days (High within 3),
//! spike 3x the baseline and at least 20 an hour. Helm status words are Helm's own (the
//! `ReleaseStatus` type's strings).

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::testkit::{ago, blank, now, obj, read};
use super::{Outcome, detect_all};
use crate::sre::Thresholds;
use kubecortex_core::sre::{
    CertificateStatus, DetectorKind as D, EventRate, FindingState, Input, ReadingValue, Severity,
    SupportEntry, WorkloadConfig,
};
use kubecortex_core::{ReleaseRow, ReleaseStatus, ResourceKind as K};
use std::time::Duration;

fn release(status: ReleaseStatus, updated_min: Option<u64>) -> ReleaseRow {
    ReleaseRow {
        name: "ledger".to_owned(),
        namespace: "payments".to_owned(),
        revision: 4,
        status,
        chart: None,
        chart_version: None,
        app_version: None,
        updated: updated_min.map(ago),
        pods_failing: None,
    }
}

/// derived (P, 10 min): failed is a finding at once; pending-upgrade at 9 min waits (opens at
/// updated + 10 min), at 10 min is open; deployed is nothing; pending with no time is not checked.
#[test]
fn helm_releases_are_stuck_when_failed_or_pending_past_ten_minutes() {
    let one = |r: ReleaseRow| {
        let mut i = blank();
        i.releases = read(vec![r]);
        detect_all(&i, &Thresholds::default())
    };
    let d = one(release(ReleaseStatus::Failed, Some(1)));
    assert_eq!(d.of(D::HelmReleaseStuck)[0].state, FindingState::Open);
    let d = one(release(ReleaseStatus::PendingUpgrade, Some(9)));
    assert_eq!(
        d.of(D::HelmReleaseStuck)[0].state,
        FindingState::Waiting {
            opens_incident_at: ago(9) + Duration::from_mins(10)
        }
    );
    let d = one(release(ReleaseStatus::PendingUpgrade, Some(10)));
    assert_eq!(d.of(D::HelmReleaseStuck)[0].state, FindingState::Open);
    assert_eq!(
        one(release(ReleaseStatus::Deployed, Some(500)))
            .of(D::HelmReleaseStuck)
            .len(),
        0
    );
    let d = one(release(ReleaseStatus::PendingInstall, None));
    assert_eq!(d.of(D::HelmReleaseStuck).len(), 0);
    assert!(
        matches!(d.outcome(D::HelmReleaseStuck), Some(Outcome::Ran { unchecked }) if unchecked.len() == 1)
    );
}

fn cert(days_from_now: i64) -> CertificateStatus {
    let secs = days_from_now * 86_400;
    let at = if secs >= 0 {
        now() + Duration::from_secs(secs.unsigned_abs())
    } else {
        now() - Duration::from_secs(secs.unsigned_abs())
    };
    CertificateStatus {
        certificate: obj(K::Secret, Some("checkout"), "checkout-tls"),
        not_after: Some(at),
    }
}

/// derived (P): 31 days left is nothing; 30 days is a finding (Medium); 3 days is High; expired
/// (-1 day) is High with -1 days left; not issued (no `not_after`) is nothing.
#[test]
fn certificates_are_findings_within_thirty_days_and_high_within_three() {
    let run = |c: CertificateStatus| {
        let mut i = blank();
        i.certificates = read(vec![c]);
        detect_all(&i, &Thresholds::default())
    };
    assert_eq!(run(cert(31)).of(D::CertificateExpiry).len(), 0);
    assert_eq!(
        run(cert(30)).of(D::CertificateExpiry)[0].severity,
        Severity::Medium
    );
    let d = run(cert(3));
    assert_eq!(d.of(D::CertificateExpiry)[0].severity, Severity::High);
    let d = run(cert(-1));
    let f = d.of(D::CertificateExpiry)[0];
    assert_eq!(f.severity, Severity::High);
    assert!(
        f.readings
            .iter()
            .any(|r| r.what == "Days left" && r.value == ReadingValue::Int(-1))
    );
    let mut none = cert(5);
    none.not_after = None;
    assert_eq!(run(none).of(D::CertificateExpiry).len(), 0);
}

/// derived (A1, wave-8.md): cert-manager missing gives `Unsupported`, never an empty list.
#[test]
fn unread_certificates_are_unsupported() {
    assert!(matches!(
        detect_all(&blank(), &Thresholds::default()).outcome(D::CertificateExpiry),
        Some(Outcome::Unsupported { .. })
    ));
}

/// derived (P): spike needs rate > 3 x upper bound and rate >= 20: (60 vs 20) no (60 > 60 is
/// false), (61 vs 20) yes, (19 vs 1) no (under the floor), (30 vs 5) yes; no baseline is not checked.
#[test]
fn event_spikes_need_three_times_the_baseline_and_twenty_an_hour() {
    for (rate, bound, expected) in [(60, 20, 0), (61, 20, 1), (19, 1, 0), (30, 5, 1)] {
        let mut i = blank();
        i.event_rates = read(vec![EventRate {
            anchor: obj(K::Namespace, None, "payments"),
            warnings_last_hour: rate,
            upper_bound_per_hour: Some(bound),
        }]);
        assert_eq!(
            detect_all(&i, &Thresholds::default())
                .of(D::EventSpike)
                .len(),
            expected,
            "{rate} {bound}"
        );
    }
    let mut i = blank();
    i.event_rates = read(vec![EventRate {
        anchor: obj(K::Namespace, None, "payments"),
        warnings_last_hour: 500,
        upper_bound_per_hour: None,
    }]);
    let d = detect_all(&i, &Thresholds::default());
    assert_eq!(d.of(D::EventSpike).len(), 0);
    assert!(
        matches!(d.outcome(D::EventSpike), Some(Outcome::Ran { unchecked }) if unchecked.len() == 1)
    );
}

/// derived (wave-8.md RiskyConfig: one replica, no PDB, container without a limit; info only):
/// a workload with 3 replicas, a PDB and limits is nothing; each weakness is a reading; a PDB
/// state that could not be listed (`None`) is not claimed missing.
#[test]
fn risky_config_lists_each_weakness_and_never_claims_an_unread_one() {
    let cfg = |replicas, pdb, limitless: Vec<&str>| WorkloadConfig {
        workload: obj(K::Deployment, Some("payments"), "api"),
        replicas,
        has_pdb: pdb,
        containers_without_limit: limitless.into_iter().map(str::to_owned).collect(),
    };
    let run = |c| {
        let mut i = blank();
        i.workload_config = read(vec![c]);
        detect_all(&i, &Thresholds::default())
    };
    assert_eq!(run(cfg(3, Some(true), vec![])).of(D::RiskyConfig).len(), 0);
    let d = run(cfg(1, Some(false), vec!["app"]));
    assert_eq!(d.of(D::RiskyConfig)[0].readings.len(), 3);
    assert_eq!(d.of(D::RiskyConfig)[0].severity, Severity::Info);
    let d = run(cfg(1, None, vec![]));
    assert_eq!(d.of(D::RiskyConfig)[0].readings.len(), 1);
}

/// derived (wave-8.md: the table "shipped empty", no entry: "unknown, not fine"): an empty
/// or unread table is `Unsupported`; an entry ending in 60 days (< 90) is an Info finding;
/// one ending in 91 days is nothing; a version with no entry is not checked.
#[test]
fn version_support_uses_only_a_shipped_table() {
    let mut i = blank();
    i.server_version = read(vec!["v1.34.1".to_owned()]);
    assert!(matches!(
        detect_all(&i, &Thresholds::default()).outcome(D::VersionSupport),
        Some(Outcome::Unsupported { .. })
    ));
    i.support_table = read(vec![]);
    assert!(matches!(
        detect_all(&i, &Thresholds::default()).outcome(D::VersionSupport),
        Some(Outcome::Unsupported { .. })
    ));
    let entry = |days: u64| SupportEntry {
        major: 1,
        minor: 34,
        end_of_support: now() + Duration::from_hours(24 * days),
    };
    i.support_table = read(vec![entry(60)]);
    assert_eq!(
        detect_all(&i, &Thresholds::default())
            .of(D::VersionSupport)
            .len(),
        1
    );
    i.support_table = read(vec![entry(91)]);
    assert_eq!(
        detect_all(&i, &Thresholds::default())
            .of(D::VersionSupport)
            .len(),
        0
    );
    i.server_version = read(vec!["v1.40.0".to_owned()]);
    let d = detect_all(&i, &Thresholds::default());
    assert!(
        matches!(d.outcome(D::VersionSupport), Some(Outcome::Ran { unchecked }) if unchecked.len() == 1)
    );
}

/// derived (wave-8.md, IR-4 declined): PvcNearFull is `Unsupported` for every input.
#[test]
fn pvc_near_full_is_always_unsupported() {
    let d = detect_all(&blank(), &Thresholds::default());
    assert!(matches!(
        d.outcome(D::PvcNearFull),
        Some(Outcome::Unsupported { .. })
    ));
    let _ = Input::<u8>::unsupported("x");
}
