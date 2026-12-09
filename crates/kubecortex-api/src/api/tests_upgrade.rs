// Fixture-backed tests of the Upgrade check's tickets (Wave 39). Provenance: `derived`. The engine's
// rules are tested in `kubecortex_core::upgrade` (table rows `observed` from the Kubernetes
// deprecation guide read 2026-12-09, skew from the version skew policy read 2026-12-10); here: that
// the reads reach the report and that this screen and Problems read the same budgets. Scripted
// inputs are inputs; no report is copied. Hand arithmetic is in each test.
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket};
use crate::FixtureBackend;
use kubecortex_core::sre::Input;
use kubecortex_core::{ContextId, KubeVersion, ReadScope, UpgradePart};
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn v(minor: u32) -> KubeVersion {
    KubeVersion { major: 1, minor }
}

#[test]
fn the_demo_cluster_against_v1_35_counts_what_the_scripted_reads_hold() {
    // Scripted inputs: release ledger-sync holds an autoscaling/v2beta2 HPA (removed in v1.26);
    // release ledger-reports holds a batch/v1beta1 CronJob (removed in v1.25): 2 removed APIs.
    // The nodes run v1.34.2, v1.34.2, v1.34.1, v1.34.2: each is 1 minor behind v1.35, within 3: 0.
    // One budget (ledger-cache) allows 0: 1. Sum: 2 + 0 + 1 = 3.
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let reads = wait_ticket(api.upgrade_reads(&staging(), &ReadScope::All));
    let report = api.upgrade_check(v(35), &reads);
    assert_eq!(report.removed_count(), Some(2));
    assert_eq!(report.skew_blockers(), Some(0));
    assert_eq!(report.budgets_at_zero(), Some(1));
    assert_eq!(report.blocks(), 3);
    let UpgradePart::Read(removed) = &report.removed else {
        panic!("removed APIs were read");
    };
    // The guide has no section after v1.32, so v1.33 to v1.35 are named as not covered.
    assert_eq!(removed.not_covered, Some((33, 35)));
}

#[test]
fn the_upgrade_check_and_problems_read_the_same_budgets_and_aggregated_apis() {
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let upgrade = wait_ticket(api.upgrade_reads(&staging(), &ReadScope::All));
    let problems = wait_ticket(api.problem_reads(&staging(), &ReadScope::All));
    let (Input::Read { rows: a, .. }, Input::Read { rows: b, .. }) =
        (&upgrade.budgets, &problems.budgets)
    else {
        panic!("both read the budgets");
    };
    assert_eq!(a, b);
    let (Input::Read { rows: a, .. }, Input::Read { rows: b, .. }) =
        (&upgrade.api_services, &problems.api_services)
    else {
        panic!("both read the aggregated APIs");
    };
    assert_eq!(a, b);
}

#[test]
fn a_context_the_fixture_does_not_know_is_unsupported_everywhere_never_nothing_found() {
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let reads = wait_ticket(api.upgrade_reads(&ContextId("unknown".to_owned()), &ReadScope::All));
    let report = api.upgrade_check(v(35), &reads);
    assert_eq!(report.blocks(), 0);
    assert_eq!(
        report.unchecked(),
        [
            "Removed APIs",
            "Kubelet version skew",
            "Disruption budgets",
            "Aggregated APIs"
        ]
    );
}
