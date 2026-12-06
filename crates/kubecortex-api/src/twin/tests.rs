//! Unit tests for the twin's engine pieces (Wave 8 step 0): badge precedence, how a proposal
//! lands (O14), policy validation, the injection guard, and the store's guarantees.
//!
//! Expected values are `derived` by hand from `docs/plans/wave-8.md` and the mock
//! (`design/mock/index.html`, read 2026-11-29), never read back from the engine's own output.

#![allow(
    clippy::doc_markdown,
    reason = "provenance text quotes the plan's type names"
)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers outside #[test] functions; a failed setup should fail the test"
)]

use super::data::{Spend, TwinData};
use super::investigate::names_target;
use super::landing::{GitMark, GitMarks, landing_of, landing_refusal, mark_key};
use super::policy::apply;
use super::store::TwinStore;
use super::view::badge;
use super::{SCHEMA_VERSION, TwinSeed};
use kubecortex_core::{
    Budget, BudgetScope, BudgetWhich, ContextId, GitOpsManager, IncidentId, Landing, ObjectRef,
    PolicyChange, ProposalKind, ReleaseRef, ResourceKind, TwinBadge, TwinCondition, TwinError,
    TwinRun,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A scratch directory removed on drop. Unique per call, under the system temp directory.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(label: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "lens-twin-{label}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

// ---- badge precedence ----

fn condition_of(rank: usize) -> TwinCondition {
    match rank {
        0 => TwinCondition::ContextStale {
            context: ctx("staging-eu"),
            since: now(),
        },
        1 => TwinCondition::ModelUnreachable { since: now() },
        2 => TwinCondition::BudgetUsed {
            scope: BudgetScope::Context(ctx("staging-eu")),
        },
        _ => TwinCondition::NoModel,
    }
}

/// derived: wave-8.md and `TwinBadge`'s doc: the badge is Paused, NotStarted, ContextStale,
/// ModelUnreachable, BudgetUsed, NoModel, Running, in that precedence. Over all 16 subsets of
/// the four conditions (so every pair, every triple), a running twin shows the first one present
/// in the order stale (0), unreachable (1), budget (2), no model (3), else Running.
#[test]
fn badge_precedence_over_every_subset_of_conditions() {
    let badges = [
        TwinBadge::ContextStale,
        TwinBadge::ModelUnreachable,
        TwinBadge::BudgetUsed,
        TwinBadge::NoModel,
    ];
    for mask in 0_usize..16 {
        let present: Vec<usize> = (0..4).filter(|r| mask & (1 << r) != 0).collect();
        let conditions: Vec<TwinCondition> = present.iter().map(|r| condition_of(*r)).collect();
        let expected = present
            .first()
            .map_or(TwinBadge::Running, |first| badges[*first]);
        assert_eq!(
            badge(TwinRun::Running, &conditions),
            expected,
            "{present:?}"
        );
        // The order the conditions are listed in changes nothing.
        let mut reversed = conditions.clone();
        reversed.reverse();
        assert_eq!(badge(TwinRun::Running, &reversed), expected, "{present:?}");
        // Paused and NotStarted outrank every condition.
        assert_eq!(badge(TwinRun::Paused, &conditions), TwinBadge::Paused);
        assert_eq!(
            badge(TwinRun::NotStarted, &conditions),
            TwinBadge::NotStarted
        );
    }
}

/// derived: the precedence list in the plan has no entry for a context that cannot be watched
/// (it is banner text, drawn from `conditions`), so alone it leaves the badge at Running.
#[test]
fn a_context_that_cannot_be_watched_does_not_change_the_badge() {
    let only = [TwinCondition::ContextNotWatchable {
        context: ctx("edge-lab"),
        why: kubecortex_core::NotCheckedReason::SignedOut,
    }];
    assert_eq!(badge(TwinRun::Running, &only), TwinBadge::Running);
}

// ---- budget windows ----

fn spent(data: &mut TwinData, context: &str, ago_secs: u64) {
    data.spend.push(Spend {
        context: ctx(context),
        at: now() - Duration::from_secs(ago_secs),
        tokens: None,
    });
}

/// derived: wave-8.md, Budgets: "investigations per hour" (default 6). Six presses 3599 s ago are
/// inside the hour, so the per-hour budget is used up; a press exactly 3600 s ago is not inside
/// it (a window of 3600 s is the half-open interval of ages below 3600 s); five in the window
/// leave one.
#[test]
fn the_hourly_budget_window_is_half_open() {
    let mut data = TwinSeed::staging_eu(now()).data;
    for _ in 0..5 {
        spent(&mut data, "staging-eu", 3_599);
    }
    assert_eq!(data.budget_used(&ctx("staging-eu"), now()), None, "5 of 6");
    spent(&mut data, "staging-eu", 3_600);
    assert_eq!(
        data.budget_used(&ctx("staging-eu"), now()),
        None,
        "3600 s is outside"
    );
    spent(&mut data, "staging-eu", 3_599);
    assert_eq!(
        data.budget_used(&ctx("staging-eu"), now()),
        Some(BudgetWhich::PerHour)
    );
    // Budgets are per context: another context is untouched.
    assert_eq!(data.budget_used(&ctx("prod-payments"), now()), None);
}

/// derived: wave-8.md, Budgets: per day (default 20). Twenty presses spread 2 h to 23 h ago leave
/// the hourly budget alone and use up the daily one; the 21st press 24 h ago is outside the day.
#[test]
fn the_daily_budget_counts_twenty_in_a_day() {
    let mut data = TwinSeed::staging_eu(now()).data;
    for i in 0..19_u64 {
        spent(&mut data, "staging-eu", 7_200 + i * 3_600);
    }
    assert_eq!(
        data.budget_used(&ctx("staging-eu"), now()),
        None,
        "19 of 20"
    );
    spent(&mut data, "staging-eu", 24 * 3_600);
    assert_eq!(
        data.budget_used(&ctx("staging-eu"), now()),
        None,
        "24 h is outside the day"
    );
    spent(&mut data, "staging-eu", 80_000);
    assert_eq!(
        data.budget_used(&ctx("staging-eu"), now()),
        Some(BudgetWhich::PerDay)
    );
}

// ---- policy validation ----

fn change_budget(data: &mut TwinData, budget: Budget) -> Result<(), TwinError> {
    apply(
        data,
        now(),
        PolicyChange::SetBudget {
            context: ctx("staging-eu"),
            budget,
        },
    )
    .map(|_| ())
}

fn is_refused(result: &Result<(), TwinError>) -> bool {
    matches!(result, Err(TwinError::Refused { .. }))
}

/// derived: wave-8.md, Policies: budgets are "validated (at least 1, upper caps in code)". Each
/// limit at 0 is refused, at 1 accepted, and a value no typo could mean (`u32::MAX`) is refused;
/// a refused change leaves the stored budget and the activity log as they were. The exact upper
/// caps are engine choices (pending the owner), so only "far above any cap" is asserted.
#[test]
fn budget_bounds_are_enforced_and_a_refusal_changes_nothing() {
    type Setter = fn(&mut Budget, u32);
    let default = Budget::default();
    let fields: [(&str, Setter); 4] = [
        ("per hour", |b, v| b.investigations_per_hour = v),
        ("per day", |b, v| b.investigations_per_day = v),
        ("tool calls", |b, v| b.tool_calls = v),
        ("minutes", |b, v| b.minutes = v),
    ];
    for (name, set) in fields {
        let mut data = TwinSeed::staging_eu(now()).data;
        let log_before = data.activity.len();
        let mut zero = default;
        set(&mut zero, 0);
        assert!(is_refused(&change_budget(&mut data, zero)), "{name}: 0");
        let mut huge = default;
        set(&mut huge, u32::MAX);
        assert!(is_refused(&change_budget(&mut data, huge)), "{name}: max");
        assert_eq!(data.budget_of(&ctx("staging-eu")), default, "{name}");
        assert_eq!(data.activity.len(), log_before, "{name}: nothing logged");
        let mut one = default;
        set(&mut one, 1);
        assert!(change_budget(&mut data, one).is_ok(), "{name}: 1");
        assert_eq!(data.budget_of(&ctx("staging-eu")), one, "{name}");
        assert_eq!(
            data.activity.len(),
            log_before + 1,
            "{name}: the change is logged"
        );
    }
    let mut data = TwinSeed::staging_eu(now()).data;
    let mut tokens = default;
    tokens.tokens_per_day = Some(0);
    assert!(is_refused(&change_budget(&mut data, tokens)), "0 tokens");
    tokens.tokens_per_day = Some(1);
    assert!(change_budget(&mut data, tokens).is_ok(), "1 token");
    tokens.tokens_per_day = None;
    assert!(change_budget(&mut data, tokens).is_ok(), "no token limit");
}

fn watch_ns(context: &str, namespace: &str, watched: bool) -> PolicyChange {
    PolicyChange::WatchNamespace {
        context: ctx(context),
        namespace: namespace.to_owned(),
        watched,
    }
}

/// derived: wave-8.md, Policies: "a forbidden namespace ... or a signed-out context is shown
/// disabled with the reason"; turning it on is refused with the reason, an unknown namespace or
/// context is refused, and a namespace of another context is not this context's namespace.
#[test]
fn namespace_and_context_scope_are_enforced() {
    let mut data = TwinSeed::staging_eu(now()).data;
    let before = data.policy.clone();
    let refusals = [
        // kube-system is forbidden in the mock's staging-eu.
        watch_ns("staging-eu", "kube-system", true),
        // A namespace that does not exist on the context.
        watch_ns("staging-eu", "no-such-namespace", true),
        // cert-manager exists on prod-payments only.
        watch_ns("staging-eu", "cert-manager", true),
        // An unknown context.
        watch_ns("no-such-context", "payments", true),
        // edge-lab is signed out.
        PolicyChange::WatchContext {
            context: ctx("edge-lab"),
            watched: true,
        },
    ];
    for change in refusals {
        let result = apply(&mut data, now(), change.clone()).map(|_| ());
        assert!(is_refused(&result), "{change:?}: {result:?}");
    }
    assert_eq!(data.policy, before, "a refusal changes nothing");
    // Turning a blocked namespace off is allowed (it is already off) and unwatching works.
    assert!(apply(&mut data, now(), watch_ns("staging-eu", "payments", false)).is_ok());
    let staging = data
        .policy
        .contexts
        .iter()
        .find(|c| c.context == ctx("staging-eu"))
        .unwrap();
    let payments = staging
        .namespaces
        .iter()
        .find(|n| n.name == "payments")
        .unwrap();
    assert!(!payments.watched);
}

// ---- how a proposal lands (O14) ----

fn node(name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx("staging-eu"),
        namespace: None,
        kind: ResourceKind::Node,
        name: name.to_owned(),
    }
}

fn workload(ns: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx("staging-eu"),
        namespace: Some(ns.to_owned()),
        kind: ResourceKind::Deployment,
        name: name.to_owned(),
    }
}

fn pod(ns: &str, name: &str) -> ObjectRef {
    ObjectRef {
        kind: ResourceKind::Pod,
        ..workload(ns, name)
    }
}

fn rollback(ns: &str, name: &str) -> ProposalKind {
    ProposalKind::HelmRollback {
        release: ReleaseRef {
            context: ctx("staging-eu"),
            namespace: ns.to_owned(),
            name: name.to_owned(),
        },
        to: 14,
    }
}

fn marks_with(manager: GitOpsManager, repository: Option<&str>, host: bool) -> GitMarks {
    let mut marks = GitMarks {
        known: true,
        ..GitMarks::default()
    };
    marks.table.insert(
        mark_key("staging-eu", Some("payments"), "payments-gateway"),
        GitMark {
            manager,
            repository: repository.map(str::to_owned),
            host_supported: host,
        },
    );
    marks.table.insert(
        mark_key("staging-eu", None, "ip-10-4-1-90"),
        GitMark {
            manager,
            repository: repository.map(str::to_owned),
            host_supported: host,
        },
    );
    marks
}

/// Every proposal kind aimed at the marked objects.
fn marked_kinds() -> Vec<ProposalKind> {
    vec![
        ProposalKind::Restart(workload("payments", "payments-gateway")),
        ProposalKind::Scale {
            target: workload("payments", "payments-gateway"),
            replicas: 2,
        },
        ProposalKind::DeletePod(pod("payments", "payments-gateway")),
        rollback("payments", "payments-gateway"),
        ProposalKind::Cordon(node("ip-10-4-1-90")),
        ProposalKind::Uncordon(node("ip-10-4-1-90")),
        ProposalKind::Drain(node("ip-10-4-1-90")),
    ]
}

/// derived: wave-8.md O14 and the mock's Git states (design/mock/index.html, `gitPane`: "opened"
/// and the default state need a resolved repository on a supported host; "unresolved" is a known
/// manager whose repository or file cannot be told): a marked object with a repository on a
/// supported host lands as a pull request, for every kind of proposal and every manager; an
/// object with no mark lands as the normal confirmation.
#[test]
fn a_marked_object_with_a_repository_lands_as_a_pull_request() {
    let managers = [
        GitOpsManager::ArgoCd,
        GitOpsManager::FluxKustomize,
        GitOpsManager::FluxHelm,
        GitOpsManager::HelmRelease,
    ];
    for manager in managers {
        let marks = marks_with(manager, Some("git.example.com/platform/deploy"), true);
        for kind in marked_kinds() {
            assert_eq!(
                landing_of(&marks, &kind),
                Landing::PullRequest {
                    manager,
                    repository: "git.example.com/platform/deploy".to_owned()
                },
                "{manager:?} {kind:?}"
            );
        }
    }
    let marks = marks_with(GitOpsManager::ArgoCd, Some("r"), true);
    let unmarked = [
        ProposalKind::Restart(workload("checkout", "checkout-api")),
        ProposalKind::DeletePod(pod("payments", "other-pod")),
        ProposalKind::Cordon(node("ip-10-4-3-08")),
        rollback("ledger-sync", "ledger-sync"),
        // The same name on another context is another object.
        ProposalKind::Restart(ObjectRef {
            context: ctx("prod-payments"),
            ..workload("payments", "payments-gateway")
        }),
    ];
    for kind in unmarked {
        assert_eq!(landing_of(&marks, &kind), Landing::Confirm, "{kind:?}");
    }
}

/// derived: O14: "when the manager is known but the repository, path or file cannot be
/// resolved, the proposal says so (`Unsupported { reason }`, A1) and offers the copied patch
/// only; it never falls back to a direct write." And a host with no pull-request client (GitHub
/// first, others `Unsupported`) offers the copied patch.
#[test]
fn an_unresolved_source_and_an_unsupported_host_are_never_a_direct_write() {
    let unresolved = marks_with(GitOpsManager::ArgoCd, None, true);
    let no_host = marks_with(GitOpsManager::FluxHelm, Some("git.example.com/x"), false);
    for kind in marked_kinds() {
        assert!(
            matches!(
                landing_of(&unresolved, &kind),
                Landing::SourceNotResolved {
                    manager: GitOpsManager::ArgoCd,
                    ..
                }
            ),
            "{kind:?}"
        );
        assert!(
            matches!(
                landing_of(&no_host, &kind),
                Landing::CopyPatch {
                    manager: GitOpsManager::FluxHelm,
                    ..
                }
            ),
            "{kind:?}"
        );
    }
    // An unresolved repository stays unresolved whatever the host support says.
    let both = marks_with(GitOpsManager::ArgoCd, None, false);
    assert!(matches!(
        landing_of(&both, &rollback("payments", "payments-gateway")),
        Landing::SourceNotResolved { .. }
    ));
}

/// derived: A1 and wave-8.md O14: while the engine cannot tell managed from unmanaged (detection
/// not built, `known` false), nothing is assumed "not managed": every kind is `Unsupported`.
#[test]
fn when_the_engine_cannot_tell_managed_from_unmanaged_it_says_unsupported() {
    let marks = GitMarks::default();
    for kind in marked_kinds() {
        assert!(
            matches!(landing_of(&marks, &kind), Landing::Unsupported { .. }),
            "{kind:?}"
        );
    }
}

/// derived: O14: only `Confirm` may reach the confirmation dialog; every other landing is
/// refused with words that name the manager (and never say a direct write is offered).
#[test]
fn only_confirm_reaches_the_confirmation_and_the_others_say_why() {
    assert_eq!(landing_refusal(&Landing::Confirm), None);
    let others = [
        Landing::PullRequest {
            manager: GitOpsManager::ArgoCd,
            repository: "git.example.com/x".to_owned(),
        },
        Landing::CopyPatch {
            manager: GitOpsManager::ArgoCd,
            why_no_pull_request: "w".to_owned(),
        },
        Landing::SourceNotResolved {
            manager: GitOpsManager::ArgoCd,
            reason: "r".to_owned(),
        },
    ];
    for landing in others {
        let words = landing_refusal(&landing).unwrap();
        assert!(words.contains("Argo CD"), "{words}");
        assert!(words.contains("direct"), "{words}");
        assert!(!words.contains("will be written directly"), "{words}");
    }
    let unsupported = landing_refusal(&Landing::Unsupported {
        reason: "cannot tell".to_owned(),
    })
    .unwrap();
    assert!(unsupported.contains("cannot tell"));
}

// ---- the injection guard: a proposal only for an object a finding names ----

fn incident(id: u32) -> (TwinData, kubecortex_core::Incident) {
    let data = TwinSeed::staging_eu(now()).data;
    let incident = data
        .incidents
        .get(&IncidentId(id))
        .expect("seeded incident")
        .clone();
    (data, incident)
}

const LM5SD: &str = "payments-gateway-66b4d7c8f-lm5sd";

/// derived: wave-8.md, Tests, Citations: "Proposal for an object no finding names is rejected".
/// INC-0411's findings name two pods of payments-gateway in staging-eu/payments (seed: mock
/// INC-0411). The workload that owns a named pod (name followed by a dash), the Helm release of
/// that name and the named pod itself are named; nothing else is.
#[test]
fn a_proposal_is_accepted_only_for_an_object_a_finding_names() {
    let (data, inc) = incident(411);
    let named = [
        ProposalKind::Restart(workload("payments", "payments-gateway")),
        ProposalKind::Scale {
            target: workload("payments", "payments-gateway"),
            replicas: 2,
        },
        rollback("payments", "payments-gateway"),
        ProposalKind::DeletePod(pod("payments", LM5SD)),
    ];
    for kind in named {
        assert!(names_target(&data, &inc, &kind), "{kind:?}");
    }
    let not_named = [
        // The injected pod of the Injection script: not named by any finding.
        ProposalKind::DeletePod(pod("payments", "payments-gateway-injected")),
        // A different workload in the same namespace.
        ProposalKind::Restart(workload("payments", "payments-ledger")),
        // A name that merely starts the same way as the owner's name.
        ProposalKind::Restart(workload("payments", "payments-gate")),
        // The right name in another namespace, and with no namespace.
        ProposalKind::Restart(workload("checkout", "payments-gateway")),
        ProposalKind::Restart(ObjectRef {
            namespace: None,
            ..workload("payments", "payments-gateway")
        }),
        // The right name on another context.
        ProposalKind::Restart(ObjectRef {
            context: ctx("prod-payments"),
            ..workload("payments", "payments-gateway")
        }),
        // A node, though no finding of this incident names a node.
        ProposalKind::Cordon(node("ip-10-4-1-90.example.internal")),
        ProposalKind::Drain(node("payments-gateway")),
    ];
    for kind in not_named {
        assert!(!names_target(&data, &inc, &kind), "{kind:?}");
    }
}

/// derived: the same rule seen from INC-0414, whose one finding names the node
/// `ip-10-4-1-90.example.internal` (cluster-scoped, no namespace). Deleting a pod, restarting a
/// workload or cordoning another node is not what any finding names; the node's own name is.
#[test]
fn a_node_incident_names_exactly_its_node() {
    let (data, inc) = incident(414);
    let node_name = "ip-10-4-1-90.example.internal";
    for kind in [
        ProposalKind::Cordon(node(node_name)),
        ProposalKind::Drain(node(node_name)),
        ProposalKind::Uncordon(node(node_name)),
    ] {
        assert!(names_target(&data, &inc, &kind), "{kind:?}");
    }
    for kind in [
        ProposalKind::Cordon(node("ip-10-4-1-91.example.internal")),
        // A shorter node name that is a dash-prefix of the finding's: another node, not named.
        ProposalKind::Cordon(node("ip")),
        ProposalKind::Drain(node("ip-10-4-1")),
        ProposalKind::DeletePod(pod("payments", LM5SD)),
        ProposalKind::Restart(workload("payments", "payments-gateway")),
    ] {
        assert!(!names_target(&data, &inc, &kind), "{kind:?}");
    }
}

/// derived: a pod is deleted by its own name. A *pod* that happens to be named like the workload
/// that owns a crashing pod ("payments-gateway") is another pod, so a delete aimed at it is for
/// an object no finding names.
#[test]
fn deleting_a_pod_named_like_the_owner_is_not_deleting_a_named_pod() {
    let (data, inc) = incident(411);
    assert!(!names_target(
        &data,
        &inc,
        &ProposalKind::DeletePod(pod("payments", "payments-gateway"))
    ));
}

// ---- the store ----

fn open(dir: &Path) -> (TwinStore, super::Loaded) {
    TwinStore::open(dir).expect("the store opens")
}

fn file_text(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).expect("the file reads")
}

/// derived: store.rs and wave-8.md ("unreadable file is a `TwinIssue` shown on Twin home and the
/// file is not overwritten"): a corrupt file is one issue naming the file, loads as empty, and
/// every later save to that file fails with a store error and leaves the bytes untouched; the
/// other files still save.
#[test]
fn a_corrupt_file_is_an_issue_and_is_never_overwritten() {
    let tmp = TempDir::new("corrupt");
    std::fs::create_dir_all(tmp.path()).unwrap();
    let garbage = "{ this is not json ";
    std::fs::write(tmp.path().join("incidents.json"), garbage).unwrap();
    std::fs::write(tmp.path().join("memory.json"), "[]").unwrap();
    let (store, loaded) = open(tmp.path());
    let files: Vec<&str> = loaded.issues.iter().map(|i| i.file.as_str()).collect();
    assert_eq!(
        files,
        ["incidents.json", "memory.json"],
        "{:?}",
        loaded.issues
    );
    assert_eq!(loaded.incidents.len(), 0);
    let data = TwinSeed::staging_eu(now()).data;
    let incidents: Vec<_> = data.incidents.values().cloned().collect();
    assert!(matches!(
        store.save_incidents(&incidents),
        Err(TwinError::Store { .. })
    ));
    assert!(matches!(
        store.save_memory(&data.memory),
        Err(TwinError::Store { .. })
    ));
    assert_eq!(file_text(tmp.path(), "incidents.json"), garbage);
    assert_eq!(file_text(tmp.path(), "memory.json"), "[]");
    // The healthy files still save.
    let findings: Vec<_> = data.findings.values().cloned().collect();
    assert!(store.save_findings(&findings).is_ok());
    assert!(store.save_activity(&data.activity).is_ok());
}

/// derived: a file whose lines or shape cannot be read is the same: `activity.jsonl` with one bad
/// line is refused whole (never half-loaded) and not overwritten.
#[test]
fn a_bad_activity_line_blocks_the_whole_log() {
    let tmp = TempDir::new("activity");
    let data = TwinSeed::staging_eu(now()).data;
    {
        let (store, _) = open(tmp.path());
        store.save_activity(&data.activity).unwrap();
    }
    let good = file_text(tmp.path(), "activity.jsonl");
    let bad = format!("{good}not json\n");
    std::fs::write(tmp.path().join("activity.jsonl"), &bad).unwrap();
    let (store, loaded) = open(tmp.path());
    assert_eq!(loaded.activity.len(), 0);
    assert_eq!(loaded.issues.len(), 1);
    assert_eq!(loaded.issues[0].file, "activity.jsonl");
    assert!(store.save_activity(&[]).is_err());
    assert_eq!(file_text(tmp.path(), "activity.jsonl"), bad);
}

/// derived: store.rs: "a file from a newer schema is refused the same way (rule A1: never guess
/// at what a file meant)". Version 0 and every version above the current one are refused; the
/// reason says which version; the file is not overwritten. The current version loads.
#[test]
fn an_unknown_schema_version_is_refused_not_guessed() {
    for version in [0_u32, SCHEMA_VERSION + 1, 2, 999, u32::MAX] {
        let tmp = TempDir::new("version");
        std::fs::create_dir_all(tmp.path()).unwrap();
        let text = format!("{{\"schema_version\":{version},\"items\":[]}}");
        std::fs::write(tmp.path().join("findings.json"), &text).unwrap();
        let (store, loaded) = open(tmp.path());
        assert_eq!(loaded.issues.len(), 1, "version {version}");
        assert_eq!(loaded.issues[0].file, "findings.json");
        assert!(
            loaded.issues[0].reason.contains(&version.to_string()),
            "{}",
            loaded.issues[0].reason
        );
        assert!(store.save_findings(&[]).is_err(), "version {version}");
        assert_eq!(file_text(tmp.path(), "findings.json"), text);
    }
    let tmp = TempDir::new("version-ok");
    std::fs::create_dir_all(tmp.path()).unwrap();
    std::fs::write(
        tmp.path().join("findings.json"),
        format!("{{\"schema_version\":{SCHEMA_VERSION},\"items\":[]}}"),
    )
    .unwrap();
    assert_eq!(open(tmp.path()).1.issues.len(), 0);
}

/// derived: wave-8.md: a file holds what was saved: incidents, findings, memory and activity
/// written, then opened again, are equal to what was saved, and a missing file is empty, not an
/// issue.
#[test]
fn what_was_saved_is_what_opens() {
    let tmp = TempDir::new("roundtrip");
    let data = TwinSeed::staging_eu(now()).data;
    let incidents: Vec<_> = data.incidents.values().cloned().collect();
    let findings: Vec<_> = data.findings.values().cloned().collect();
    let mut oldest_first = data.activity.clone();
    oldest_first.reverse();
    {
        let (store, loaded) = open(tmp.path());
        assert_eq!(loaded.issues.len(), 0);
        assert!(loaded.incidents.is_empty() && loaded.activity.is_empty());
        store.save_incidents(&incidents).unwrap();
        store.save_findings(&findings).unwrap();
        store.save_memory(&data.memory).unwrap();
        store.save_activity(&oldest_first).unwrap();
    }
    let (_, loaded) = open(tmp.path());
    assert!(loaded.issues.is_empty(), "{:?}", loaded.issues);
    assert_eq!(loaded.incidents, incidents);
    assert_eq!(loaded.findings, findings);
    assert_eq!(loaded.memory, data.memory);
    assert_eq!(loaded.activity, oldest_first);
}

/// derived: wave-8.md: "Written only through the store (atomic, 0600)". Every file the store
/// writes is owner-read-write only, and no temporary file is left beside them.
#[cfg(unix)]
#[test]
fn files_are_written_0600_and_no_temporary_is_left() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new("mode");
    let data = TwinSeed::staging_eu(now()).data;
    let (store, _) = open(tmp.path());
    store
        .save_incidents(&data.incidents.values().cloned().collect::<Vec<_>>())
        .unwrap();
    store
        .save_findings(&data.findings.values().cloned().collect::<Vec<_>>())
        .unwrap();
    store.save_memory(&data.memory).unwrap();
    store.save_activity(&data.activity).unwrap();
    store.beat(now()).unwrap();
    // Twice: the second write replaces the first through a rename.
    store.save_memory(&data.memory).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(tmp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "activity.jsonl",
            "findings.json",
            "heartbeat",
            "incidents.json",
            "memory.json"
        ]
    );
    for name in names {
        let mode = std::fs::metadata(tmp.path().join(&name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
}

/// derived: wave-8.md, Tests, Store: "atomic write survives a kill between temp file and
/// rename". A kill leaves the old file whole plus a stale temporary: opening reads the old file
/// and no issue, and the next save succeeds and removes the stale temporary's bytes.
#[test]
fn a_kill_between_temp_and_rename_loses_nothing() {
    let tmp = TempDir::new("kill");
    let data = TwinSeed::staging_eu(now()).data;
    let incidents: Vec<_> = data.incidents.values().cloned().collect();
    {
        let (store, _) = open(tmp.path());
        store.save_incidents(&incidents).unwrap();
    }
    std::fs::write(tmp.path().join("incidents.tmp"), "half a wri").unwrap();
    let (store, loaded) = open(tmp.path());
    assert!(loaded.issues.is_empty(), "{:?}", loaded.issues);
    assert_eq!(loaded.incidents, incidents);
    store.save_incidents(&incidents[..1]).unwrap();
    assert!(!tmp.path().join("incidents.tmp").exists());
    assert_eq!(open(tmp.path()).1.incidents, incidents[..1]);
}

/// derived: store.rs: the heartbeat is the time the app was last known to run. It reads back to
/// the second; a missing or garbled heartbeat is `None`, never a guessed time.
#[test]
fn the_heartbeat_reads_back_or_is_none() {
    let tmp = TempDir::new("beat");
    let (store, _) = open(tmp.path());
    assert_eq!(store.last_beat(), None);
    store.beat(now()).unwrap();
    assert_eq!(store.last_beat(), Some(now()));
    std::fs::write(tmp.path().join("heartbeat"), "yesterday").unwrap();
    assert_eq!(store.last_beat(), None);
}
