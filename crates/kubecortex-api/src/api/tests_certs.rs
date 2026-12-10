// Fixture-backed tests of the Certificates tickets (Wave 39b). Provenance: `derived`. The parse
// and the expiry rules are tested in `kubecortex_core::certs` against openssl output; here: that
// the reads reach the report, the 30-day window is the SRE detector's, the Ingress join, and that
// a failed read says so. The fixture clock is 2027-01-15T08:00:00Z (`fixture_epoch`); the dates
// are the ones in `testdata/certs/expected.txt`.
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket};
use crate::{FixtureBackend, fixture_epoch};
use kubecortex_core::{CertStatus, ContextId, Expiry, IngressUse, QueryResult, ReadScope, UsedBy};
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

#[test]
fn the_demo_certificates_are_sorted_by_expiry_and_join_their_ingresses() {
    // pay (payments-gateway-tls) notAfter 2027-01-22 00:00, shop (edge-proxy-tls) 2027-02-16,
    // checkout 2027-04-09. From 2027-01-15 08:00: 6 d 16 h, 31 d 16 h, 83 d 16 h.
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let reads = wait_ticket(api.certificate_reads(&staging(), &ReadScope::All));
    let report = api.certificate_report(&reads, fixture_epoch()).unwrap();
    let got: Vec<(&str, Expiry)> = report
        .rows
        .iter()
        .map(|r| match &r.status {
            CertStatus::Read { expiry, .. } => (r.name.as_str(), *expiry),
            CertStatus::Unsupported(why) => panic!("{}: {why}", r.name),
        })
        .collect();
    assert_eq!(
        got,
        [
            ("payments-gateway-tls", Expiry::Soon { days_left: 6 }),
            ("edge-proxy-tls", Expiry::Later { days_left: 31 }),
            ("checkout-api-tls", Expiry::Later { days_left: 83 }),
        ]
    );
    assert_eq!(report.window_days, 30);
    let ing = |ns: &str, n: &str| IngressUse {
        namespace: ns.into(),
        name: n.into(),
    };
    assert_eq!(
        report
            .row("payments", "payments-gateway-tls")
            .unwrap()
            .used_by,
        UsedBy::Ingresses(vec![ing("payments", "payments")])
    );
    assert_eq!(
        report.row("checkout", "checkout-api-tls").unwrap().used_by,
        UsedBy::Ingresses(vec![])
    );
}

#[test]
fn the_window_is_the_one_the_sre_detector_uses() {
    // Thresholds: certificate_window = 30 days (kubecortex-api sre/thresholds.rs).
    assert_eq!(
        crate::sre::Thresholds::default().certificate_window,
        std::time::Duration::from_hours(30 * 24)
    );
}

#[test]
fn a_refused_secret_list_gives_no_report_and_keeps_the_error() {
    let backend = FixtureBackend::demo();
    backend.script_tls_secrets(QueryResult::Error(kubecortex_core::QueryError {
        kind: kubecortex_core::QueryErrorKind::Forbidden,
        target: kubecortex_core::Target {
            context: staging(),
            namespace: None,
            kind: "Secret".to_owned(),
            name: None,
        },
        message: "secrets is forbidden".to_owned(),
    }));
    let api = api_over(Arc::new(backend));
    let reads = wait_ticket(api.certificate_reads(&staging(), &ReadScope::All));
    assert!(api.certificate_report(&reads, fixture_epoch()).is_none());
    assert!(matches!(reads.secrets, QueryResult::Error(_)));
}

#[test]
fn the_extra_bundles_show_an_expired_and_an_unreadable_row() {
    let backend = FixtureBackend::demo();
    backend.script_tls_secrets(QueryResult::Value(kubecortex_core::Snapshot {
        value: FixtureBackend::demo_tls_secrets(),
        freshness: kubecortex_core::Freshness::Snapshot {
            at: fixture_epoch(),
        },
        scope: kubecortex_core::ResultScope::Complete,
    }));
    let api = api_over(Arc::new(backend));
    let reads = wait_ticket(api.certificate_reads(&staging(), &ReadScope::All));
    let report = api.certificate_report(&reads, fixture_epoch()).unwrap();
    // old.example.com notAfter 2027-01-12 00:00: 3 d 8 h before the clock.
    assert_eq!(report.expired, 1);
    assert_eq!(
        report.rows.first().map(|r| r.name.as_str()),
        Some("legacy-batch-tls")
    );
    assert_eq!(report.unsupported, 1);
    assert_eq!(
        report.rows.last().map(|r| r.name.as_str()),
        Some("dash-tls")
    );
}
