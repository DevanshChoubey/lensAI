// Fixture-backed tests of the Insights tickets (Wave 40): Vulnerabilities and Cost. Provenance:
// `derived` from the plan's area 3 and the mock's states (design/mock/NOTES.md, "Vulnerabilities
// and Cost"). The fixture clock is `fixture_epoch()`; the fixture's report ages are minutes before it.
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket};
use crate::{CostScenario, FixtureBackend, VulnScenario, fixture_epoch};
use kubecortex_core::{
    ContextId, CostGroup, CostRowValue, CostSourceStatus, CostWindow, ProxyAccess, QueryResult,
    ReportKey, VulnRead,
};
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn read(backend: &Arc<FixtureBackend>) -> VulnRead {
    let api = api_over(backend.clone());
    match wait_ticket(api.vulnerability_reads(&staging())) {
        QueryResult::Value(s) => s.value,
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => panic!("{other:?}"),
    }
}

#[test]
fn the_demo_lists_eight_images_with_critical_and_high_counts() {
    // derived: mock W40_IMG: eight images; Critical sum 0+1+0+2+1+0+0+0 = 4, High sum
    // 2+4+0+5+3+1+1+0 = 16; only edge-proxy (22 h) is under 24 h so none is stale; every
    // image has a report.
    let backend = Arc::new(FixtureBackend::demo());
    let api = api_over(backend.clone());
    let overview = api
        .vulnerability_overview(&read(&backend), fixture_epoch())
        .unwrap();
    assert_eq!(overview.rows.len(), 8);
    assert_eq!((overview.critical, overview.high), (4, 16));
    assert_eq!((overview.no_report, overview.stale), (0, 0));
    let cart = overview
        .rows
        .iter()
        .find(|r| r.short == "cart-worker:2.3.1")
        .unwrap();
    assert_eq!(cart.age.map(|a| a.as_secs()), Some(190 * 60));
    assert_eq!(cart.workloads[0].name, "cart-worker");
}

#[test]
fn stale_not_installed_and_no_report_are_each_their_own_state() {
    // derived: mock `w40v=stale`: every report 3 days older than the 24 h threshold -> all eight
    // are stale; `notinst`: the CRD is not served, which is a state of the read and no overview;
    // `noreport`: metrics-relay is a row without counts, counted once in no_report.
    let backend = Arc::new(FixtureBackend::demo());
    let api = api_over(backend.clone());
    backend.script_vulnerabilities(VulnScenario::Stale);
    let o = api
        .vulnerability_overview(&read(&backend), fixture_epoch())
        .unwrap();
    assert_eq!(o.stale, 8);
    backend.script_vulnerabilities(VulnScenario::NotInstalled);
    let r = read(&backend);
    assert!(
        matches!(&r, VulnRead::NotInstalled { crd } if crd == "vulnerabilityreports.aquasecurity.github.io")
    );
    assert!(api.vulnerability_overview(&r, fixture_epoch()).is_none());
    backend.script_vulnerabilities(VulnScenario::NoReport);
    let o = api
        .vulnerability_overview(&read(&backend), fixture_epoch())
        .unwrap();
    assert_eq!(o.no_report, 1);
    let relay = o
        .rows
        .iter()
        .find(|r| r.short == "metrics-relay:0.8.4")
        .unwrap();
    assert!(relay.counts.is_none() && relay.report.is_none());
}

#[test]
fn a_full_report_lists_the_critical_and_high_findings_of_the_summary() {
    // derived: cart-worker's summary says 1 Critical and 4 High, so the opened report lists
    // exactly 5 findings, Critical first; a report the cluster does not have is an error.
    let backend = Arc::new(FixtureBackend::demo());
    let api = api_over(backend);
    let key = ReportKey {
        namespace: "checkout".to_owned(),
        name: "cart-worker".to_owned(),
    };
    let QueryResult::Value(detail) = wait_ticket(api.vulnerability_report(&staging(), key)) else {
        panic!("no report");
    };
    assert_eq!(detail.value.findings.len(), 5);
    assert_eq!(
        detail.value.findings[0].severity,
        kubecortex_core::VulnSeverity::Critical
    );
    let missing = ReportKey {
        namespace: "checkout".to_owned(),
        name: "nope".to_owned(),
    };
    assert!(matches!(
        wait_ticket(api.vulnerability_report(&staging(), missing)),
        QueryResult::Error(_)
    ));
}

fn cost(backend: &Arc<FixtureBackend>, w: CostWindow, g: CostGroup) -> kubecortex_core::CostReply {
    let api = api_over(backend.clone());
    match wait_ticket(api.cost_reads(&staging(), w, g)) {
        QueryResult::Value(s) => s.value,
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => panic!("{other:?}"),
    }
}

#[test]
fn cost_by_namespace_scales_with_the_window_and_totals_in_cents() {
    // derived: mock W40_CNS per 24 h: cpu 710+820+260+190+120+150 = 2250, memory
    // 540+610+230+270+90+130 = 1870, storage 210+90+330+410+0+0 = 1040: 5160 cents = $51.60 per
    // day, $361.20 for 7 days and $1,548.00 for 30 days.
    let backend = Arc::new(FixtureBackend::demo());
    let total = |w| {
        cost(&backend, w, CostGroup::Namespace)
            .totals()
            .total
            .unwrap()
            .to_string()
    };
    assert_eq!(total(CostWindow::Day), "$51.60");
    assert_eq!(total(CostWindow::Week), "$361.20");
    assert_eq!(total(CostWindow::Month), "$1,548.00");
    let r = cost(&backend, CostWindow::Week, CostGroup::Namespace);
    assert_eq!(
        r.rows[0].name, "checkout",
        "820+610+90 = 1520 a day is the most"
    );
}

#[test]
fn each_failing_cost_source_is_its_own_state_with_no_rows() {
    // derived: mock `w40c=notinst|forbidden|nodata`: three states, none of them rows or $0.00; the
    // forbidden one carries the Service and the access review's answer.
    let backend = Arc::new(FixtureBackend::demo());
    let status = |s| {
        backend.script_cost(s);
        cost(&backend, CostWindow::Week, CostGroup::Namespace)
    };
    let r = status(CostScenario::NotInstalled);
    assert!(matches!(r.source, CostSourceStatus::NotInstalled));
    assert_eq!(r.rows.len(), 0);
    let r = status(CostScenario::Forbidden);
    assert!(
        matches!(&r.source, CostSourceStatus::ProxyForbidden { review: ProxyAccess::Denied, service, .. } if service.port == 9003)
    );
    assert_eq!(r.rows.len(), 0);
    let r = status(CostScenario::NoData);
    assert!(matches!(r.source, CostSourceStatus::NoData { .. }));
    assert_eq!(r.rows.len(), 0);
}

#[test]
fn a_value_that_is_not_finite_leaves_its_row_out_of_the_total() {
    // derived: mock `w40c=unsupported&w40cb=wl`: orders-worker is Unsupported; the nine workloads'
    // total per 7 days without it: per-day sums cpu 360+250+430+210+180+120+110+90+120 = 1870,
    // memory 330+170+320+160+130+110+90+150+90 = 1550, storage 210+0+0+0+90+330+0+410+0 = 1040;
    // total 4460 a day; orders-worker is 180+130+90 = 400, so 4060 x 7 = 28420 cents = $284.20.
    let backend = Arc::new(FixtureBackend::demo());
    backend.script_cost(CostScenario::NotFinite);
    let r = cost(&backend, CostWindow::Week, CostGroup::Workload);
    let orders = r.rows.iter().find(|x| x.name == "orders-worker").unwrap();
    assert!(matches!(orders.value, CostRowValue::Unsupported { .. }));
    let t = r.totals();
    assert_eq!((t.counted, t.unsupported), (8, 1));
    assert_eq!(t.total.unwrap().to_string(), "$284.20");
}
