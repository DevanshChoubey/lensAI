//! The rest of the fixture twin: memory, policies, coverage, routine checks, gaps and activity.
//! From the mock's Memory, Policies, Twin home and Activity log screens (read 2026-11-29).

use super::data::TwinData;
use super::seed::ctx;
use kubecortex_core::{
    ActivityEntry, ActivityKind, Baseline, BaselineMeasure, Budget, ContextPolicy, Coverage, Fact,
    FactHow, Freshness, GapWhy, IncidentId, NamespaceCoverage, NamespacePolicy, NamespaceResult,
    NotCheckedReason, NotifyTargets, RoutineCheck, RoutineState, Runbook, Subject, TwinPolicy,
    WatchGap,
};
use std::time::{Duration, SystemTime};

/// The provider host the fixture investigations name (the fixture provider's).
pub(super) const HOST: &str = "api.example.com";

fn ago(now: SystemTime, secs: u64) -> SystemTime {
    now - Duration::from_secs(secs)
}

pub(super) fn fill(data: &mut TwinData, now: SystemTime) {
    data.session_start = Some(ago(now, 17_652));
    data.gaps = vec![WatchGap {
        from: ago(now, 17_652 + 52_200),
        until: Some(ago(now, 17_652)),
        why: GapWhy::AppClosed,
    }];
    memory(data, now);
    policy(data);
    coverage(data, now);
    routine(data, now);
    activity(data, now);
}

fn memory(data: &mut TwinData, now: SystemTime) {
    let c = ctx("staging-eu");
    data.memory.baselines.push(Baseline {
        context: c.clone(),
        namespace: Some("checkout".to_owned()),
        workload: "checkout-api".to_owned(),
        measure: BaselineMeasure::RestartsPerDay,
        low: 0,
        high: 2,
        window_days: 14,
        days_covered: 14,
        updated: ago(now, 3_600),
        edited_by_you: false,
    });
    let fact = |id: u64, text: &str, source: &str, how| Fact {
        id,
        context: c.clone(),
        text: text.to_owned(),
        source: source.to_owned(),
        how,
        added: ago(now, 86_400 * id),
    };
    data.memory.facts = vec![
        fact(
            1,
            "payments-gateway depends on ledger-db.payments.svc port 5432",
            "INC-0411 diagnosis, confirmed by you on 2026-11-12",
            FactHow::Confirmed,
        ),
        fact(
            2,
            "Node ip-10-4-3-08 was cordoned on purpose at 13:52 (planned drain)",
            "you",
            FactHow::YouToldIt,
        ),
        fact(
            3,
            "ledger-sync 1.9.0 and later include a database migration",
            "Runbook: ledger-sync rollback",
            FactHow::FromRunbook,
        ),
        fact(
            4,
            "Renewing checkout-api-tls takes about 3 minutes and pods pick it up on their next restart",
            "INC-0291, verified 2026-10-02",
            FactHow::Learned,
        ),
    ];
    runbooks(data, &c, now);
    data.next_item = 100;
}

fn policy(data: &mut TwinData) {
    let ns = |name: &str, watched, blocked| NamespacePolicy {
        name: name.to_owned(),
        watched,
        blocked,
    };
    let context = |name: &str, watched, blocked, namespaces| ContextPolicy {
        context: ctx(name),
        watched,
        blocked,
        namespaces,
        budget: Budget::default(),
        notify: NotifyTargets::default(),
    };
    data.policy = TwinPolicy {
        contexts: vec![
            context(
                "edge-lab",
                false,
                Some(NotCheckedReason::SignedOut),
                Vec::new(),
            ),
            context("kind-dev", false, None, vec![ns("default", false, None)]),
            context(
                "prod-payments",
                true,
                None,
                vec![
                    ns("checkout", true, None),
                    ns("payments", true, None),
                    ns("cert-manager", false, Some(NotCheckedReason::Forbidden)),
                ],
            ),
            context(
                "staging-eu",
                true,
                None,
                vec![
                    ns("checkout", true, None),
                    ns("ledger-sync", true, None),
                    ns("payments", true, None),
                    ns("kube-system", false, Some(NotCheckedReason::Forbidden)),
                    ns("monitoring", false, Some(NotCheckedReason::Forbidden)),
                ],
            ),
        ],
    };
}

fn coverage(data: &mut TwinData, now: SystemTime) {
    let row = |name: &str, result| NamespaceCoverage {
        name: name.to_owned(),
        result,
    };
    let forbidden = || NamespaceResult::NotChecked(NotCheckedReason::Forbidden);
    let at = ago(now, 60);
    data.coverage = vec![
        Coverage {
            context: ctx("edge-lab"),
            namespaces: vec![row(
                "every namespace",
                NamespaceResult::NotChecked(NotCheckedReason::SignedOut),
            )],
            ran_at: ago(now, 86_400),
            freshness: Freshness::Snapshot {
                at: ago(now, 86_400),
            },
        },
        Coverage {
            context: ctx("prod-payments"),
            namespaces: vec![
                row("checkout", NamespaceResult::Checked),
                row("payments", NamespaceResult::Checked),
                row("cert-manager", forbidden()),
            ],
            ran_at: at,
            freshness: Freshness::Live,
        },
        Coverage {
            context: ctx("staging-eu"),
            namespaces: vec![
                row("checkout", NamespaceResult::Checked),
                row("ledger-sync", NamespaceResult::Checked),
                row("payments", NamespaceResult::Checked),
                row("kube-system", forbidden()),
                row("monitoring", forbidden()),
            ],
            ran_at: at,
            freshness: Freshness::Live,
        },
    ];
}

fn routine(data: &mut TwinData, now: SystemTime) {
    let check = |name: &str,
                 schedule: &str,
                 last: Option<u64>,
                 result: &str,
                 state,
                 incident: Option<u32>| RoutineCheck {
        name: name.to_owned(),
        schedule: schedule.to_owned(),
        last_ran: last.map(|s| ago(now, s)),
        result: result.to_owned(),
        state,
        incident: incident.map(IncidentId),
    };
    data.routine = vec![
        check(
            "Daily health report",
            "08:00 daily",
            Some(21_960),
            "3 contexts checked, 2 with findings",
            RoutineState::Done,
            None,
        ),
        check(
            "Certificate expiry",
            "Every 6 hours",
            Some(7_568),
            "1 certificate within 30 days: checkout-api-tls on prod-payments",
            RoutineState::Attention,
            Some(408),
        ),
        check(
            "Version end-of-support",
            "Daily",
            Some(21_941),
            "No end-of-support table is loaded, so the support status is unknown, not fine.",
            RoutineState::CouldNotCheck,
            None,
        ),
        check(
            "Risky config",
            "Daily",
            Some(21_928),
            "Not run: needs a read the engine does not have yet (IR-1).",
            RoutineState::CouldNotCheck,
            None,
        ),
        check(
            "edge-lab, all checks",
            "Daily",
            None,
            "Not run: signed out. The twin knows nothing about edge-lab.",
            RoutineState::CouldNotCheck,
            None,
        ),
    ];
}

fn runbooks(data: &mut TwinData, c: &kubecortex_core::ContextId, now: SystemTime) {
    let book = |id, title: &str, label: &str, text: &str, used: &[u32]| Runbook {
        id,
        context: c.clone(),
        title: title.to_owned(),
        source_label: label.to_owned(),
        text: text.to_owned(),
        ask_first: text
            .lines()
            .any(|l| l.trim_start().to_lowercase().starts_with("ask first")),
        read_at: ago(now, 86_400 * 9),
        used_by: used.iter().map(|n| IncidentId(*n)).collect(),
    };
    data.memory.runbooks = vec![
        book(
            5,
            "payments-gateway rollback",
            "Team runbook, read 2026-11-20",
            "Roll back with helm rollback to the last good revision.\nCheck the database host first.",
            &[411],
        ),
        book(
            6,
            "ledger-sync rollback: ask ledger-core first",
            "Team runbook, read 2026-11-20",
            "Ask first: the ledger-core team signs off on any rollback of ledger-sync.\nVersion 1.9.0 and later include a database migration.",
            &[413],
        ),
        book(
            7,
            "Restarting fraud-score safely",
            "Team runbook, read 2026-11-18",
            "Restart one pod at a time and wait for Ready.",
            &[],
        ),
    ];
}

fn activity(data: &mut TwinData, now: SystemTime) {
    let c = ctx("staging-eu");
    let mut add = |secs: u64, who, kind, incident: Option<u32>, text: &str| {
        data.activity.push(ActivityEntry {
            at: ago(now, secs),
            who,
            kind,
            context: c.clone(),
            incident: incident.map(IncidentId),
            text: text.to_owned(),
        });
    };
    add(
        102,
        Subject::Twin,
        ActivityKind::Noted,
        Some(414),
        "Finding opened: node not ready. Started INC-0414.",
    );
    add(
        452,
        Subject::Twin,
        ActivityKind::Noted,
        Some(413),
        "Finding opened: image pull failure. Started INC-0413.",
    );
    add(
        480,
        Subject::Twin,
        ActivityKind::Noted,
        Some(409),
        "Reopened INC-0409: release ledger-sync in pending-upgrade again.",
    );
    add(
        1_317,
        Subject::Engine,
        ActivityKind::Did,
        Some(412),
        "Closed INC-0412 with no action needed; reason recorded.",
    );
    add(
        1_411,
        Subject::Twin,
        ActivityKind::Read,
        Some(412),
        "Pod checkout-api-7d9f8c6b5-k7c2n status and the checkout-api restart baseline.",
    );
    add(
        2_900,
        Subject::Twin,
        ActivityKind::Proposed,
        Some(411),
        "Helm rollback of payments-gateway to revision 14. Waiting for approval.",
    );
    add(
        2_931,
        Subject::Twin,
        ActivityKind::Read,
        Some(411),
        "Helm changes, payments-gateway revision 14 to 15: the changed object list only. No values.",
    );
    add(
        2_947,
        Subject::Twin,
        ActivityKind::Read,
        Some(411),
        "Logs of payments-gateway-66b4d7c8f-lm5sd, last 50 lines.",
    );
    activity_tail(&mut add);
    data.activity.sort_by_key(|e| std::cmp::Reverse(e.at));
}

fn activity_tail(add: &mut impl FnMut(u64, Subject, ActivityKind, Option<u32>, &str)) {
    add(
        6_282,
        Subject::Local,
        ActivityKind::Did,
        Some(410),
        "Applied approved change: Deployment cart-worker memory limit 160 MiB to 256 MiB. Approved by you.",
    );
    add(
        9_292,
        Subject::Local,
        ActivityKind::Did,
        Some(409),
        "Applied approved action: retry Helm release ledger-sync. Approved by you.",
    );
}
