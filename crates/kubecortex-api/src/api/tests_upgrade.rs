// Fixture-backed tests of the Upgrade check's tickets (Wave 39). Provenance: `derived`. The engine's
// rules are tested in `kubecortex_core::upgrade` (table rows `observed` from the Kubernetes
// deprecation guide read 2026-12-09, skew from the version skew policy read 2026-12-10); here: that
// the reads reach the report and that this screen and Problems read the same budgets. Scripted
// inputs are inputs; no report is copied. Hand arithmetic is in each test.
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket};
use crate::FixtureBackend;
use kubecortex_core::sre::Input;
use kubecortex_core::{ContextId, KubeVersion, QueryResult, ReadScope, UpgradePart};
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

#[test]
fn best_practice_over_the_demo_counts_what_the_scripted_templates_hold() {
    // Scripted templates (inputs): ten workloads. cart-worker has no memory limit and no
    // runAsNonRoot; edge-proxy has no runAsNonRoot and no allowPrivilegeEscalation; metrics-relay has
    // no readiness probe and no memory limit; node-exporter uses hostNetwork and hostPID.
    // Replicas 1: cart-worker, edge-proxy, ledger-sync-api, metrics-relay, ledger-cache = 5
    // (DaemonSets are not applicable). Budgets select app=checkout-api and app=ledger-cache only: the
    // other 8 workloads have none. Hand count per check: replica 5, pdb 8, probe 1, limits 2,
    // requests 0, tag 0, root 2, esc 1, host 1, priv 0 = 20 failures over 7 checks.
    use kubecortex_core::{CheckId, CheckSkips};
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let QueryResult::Value(read) =
        wait_ticket(api.best_practice_reads(&staging(), &ReadScope::All))
    else {
        panic!("the inputs were read");
    };
    let report = api.best_practice(&read.value, &CheckSkips::default());
    let counts: Vec<(CheckId, usize)> = report
        .rows
        .iter()
        .map(|r| (r.check, r.failing.len()))
        .collect();
    assert_eq!(
        counts,
        [
            (CheckId::Replica, 5),
            (CheckId::Pdb, 8),
            (CheckId::Probe, 1),
            (CheckId::Limits, 2),
            (CheckId::Requests, 0),
            (CheckId::Tag, 0),
            (CheckId::Root, 2),
            (CheckId::Escalation, 1),
            (CheckId::Host, 1),
            (CheckId::Privileged, 0),
        ]
    );
    assert_eq!(report.workloads, 10);
    assert_eq!(report.checks_to_look_at(), 7);
}

#[test]
fn the_demo_release_hooks_come_from_the_stored_revision_and_a_missing_revision_is_not_empty() {
    // Scripted: revision 3 of ledger-sync has a running post-upgrade Job (weight -5) and a Pod that
    // has not run (weight 5). Revision 2 exists in the demo history and has no hooks scripted: none.
    // Revision 9 does not exist: Unsupported, never an empty list.
    use kubecortex_core::{HookPhase, ReleaseRef};
    let api = api_over(Arc::new(FixtureBackend::demo()));
    let release = ReleaseRef {
        context: staging(),
        namespace: "ledger-sync".to_owned(),
        name: "ledger-sync".to_owned(),
    };
    let QueryResult::Value(r3) = wait_ticket(api.release_hooks(&release, 3)) else {
        panic!("revision 3 has hooks")
    };
    let hooks = &r3.value.hooks;
    assert_eq!(hooks.len(), 2);
    assert_eq!(
        (hooks[0].name.as_str(), hooks[0].weight),
        ("ledger-migrate", -5)
    );
    assert_eq!(hooks[0].phase, HookPhase::Running);
    assert_eq!(hooks[1].phase, HookPhase::NotRun);
    assert_eq!(r3.value.running(), 1);
    assert_eq!(r3.value.failed().len(), 0);
    let QueryResult::Value(r2) = wait_ticket(api.release_hooks(&release, 2)) else {
        panic!("revision 2 has no hooks")
    };
    assert_eq!(r2.value.hooks.len(), 0);
    assert!(matches!(
        wait_ticket(api.release_hooks(&release, 9)),
        QueryResult::Unsupported { .. }
    ));
}
