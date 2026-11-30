//! Engine-side tests for the twin on `Api` (Wave 8 step 0, second half): incident severities,
//! how a proposal lands (O14 and the mock's Git states), policies, the injection guard, the twin
//! fixture scripts, and the IR-1 to IR-3 stubs.
//!
//! Expected values are `derived` by hand from `docs/plans/wave-8.md` (the Severity paragraph,
//! "Incident opening", O14, the Detectors table) and the mock's seven incidents
//! (`design/mock/index.html`, `TW_INC`, read 2026-11-29), never read back from the engine.
#![cfg(feature = "fixtures")]
#![allow(
    clippy::doc_markdown,
    reason = "provenance text quotes the plan's type names"
)]

use super::Api;
use super::test_support_free::{FixedClock, api_over, wait_ticket};
use crate::assistant::{AssistantParts, FixtureHandle, FixtureScript, KeyVault};
use crate::settings::SettingsStore;
use crate::twin::{InvestigationPoll, TwinSeed};
use crate::{FixtureBackend, HelmScenario, ProposalReview};
use lensai_core::{
    ActivityFilter, ActivityKind, AssistantError, AssistantSettings, Budget, Clock, ContextId,
    DetectorKind, GitOpsManager, IncidentId, IncidentState, InvestigationError, Landing, NoAction,
    PolicyChange, ProposalKind, ProposalStatus, ProviderKind, ResourceKind, Settings, TwinBadge,
    TwinError, TwinRun, TwinSeverity,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

const STAGING: &str = "staging-eu";
const NODE: &str = "ip-10-4-1-90.example.internal";

fn staging() -> ContextId {
    ContextId(STAGING.to_owned())
}

fn api_with(
    script: FixtureScript,
    seed: impl FnOnce(TwinSeed) -> TwinSeed,
) -> (Api, FixtureHandle) {
    let handle = FixtureHandle::new(script);
    let settings = Settings {
        assistant: AssistantSettings {
            provider: Some(ProviderKind::Compatible),
            endpoint: Some("http://127.0.0.1:11434".to_owned()),
            model: Some("example-large".to_owned()),
            ..AssistantSettings::default()
        },
        ..Settings::default()
    };
    let api = api_over(Arc::new(FixtureBackend::demo_with_helm(
        &HelmScenario::mock(),
    )))
    .with_key_vault(KeyVault::memory())
    .with_settings(Arc::new(SettingsStore::in_memory(settings)))
    .with_assistant(AssistantParts::from_fixture(&handle))
    .with_twin_seed(seed(TwinSeed::staging_eu(FixedClock.now())));
    (api, handle)
}

fn running(script: FixtureScript) -> (Api, FixtureHandle) {
    api_with(script, TwinSeed::running)
}

/// Presses Investigate and waits for the end. The deadline only bounds the test.
fn investigate(api: &Api, id: u32) -> InvestigationPoll {
    let mut ticket = api.twin_investigate(IncidentId(id));
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let polled = ticket.poll();
        if matches!(polled, InvestigationPoll::Running(_)) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        } else {
            return polled;
        }
    }
}

// ---- severities and the rail count ----

/// derived: wave-8.md, Severity paragraph: "high for CrashLoop, RolloutStuck and NodeDown; medium
/// for ImagePull, PendingPod, NodePressure, ProbeFailing, Helm stuck and CertificateExpiry; low
/// for Restart, OomKill and EventSpike. It reproduces all seven incidents in the mock (0411 and
/// 0414 high; 0413, 0408 and 0409 medium; 0412 and 0410 low)". The seven incidents' detectors:
/// 0411 crash loop and rollout, 0414 node down, 0413 image pull, 0408 certificate expiry, 0409
/// Helm stuck, 0412 restart, 0410 OOM kill (mock, `TW_INC`).
#[test]
fn the_seven_incidents_have_the_plans_severities() {
    let (api, _h) = running(FixtureScript::AnswerAndProposal);
    let expected = [
        (411, TwinSeverity::High),
        (414, TwinSeverity::High),
        (413, TwinSeverity::Medium),
        (408, TwinSeverity::Medium),
        (409, TwinSeverity::Medium),
        (412, TwinSeverity::Low),
        (410, TwinSeverity::Low),
    ];
    let incidents = api.twin_incidents();
    assert_eq!(incidents.len(), 7);
    for (id, severity) in expected {
        let found = incidents.iter().find(|i| i.id == IncidentId(id)).unwrap();
        assert_eq!(found.severity, severity, "INC-{id:04}");
    }
}

/// derived: "an incident takes its findings' maximum": for each incident, the maximum over its
/// findings of the detector's table severity (written here, high 3, medium 6, low 3) equals the
/// incident's. INC-0411 has two detectors (crash loop high, rollout stuck high).
#[test]
fn an_incident_takes_the_maximum_of_its_findings() {
    let (api, _h) = running(FixtureScript::AnswerAndProposal);
    let by_table = |d: DetectorKind| match d {
        DetectorKind::CrashLoop | DetectorKind::RolloutStuck | DetectorKind::NodeDown => {
            TwinSeverity::High
        }
        DetectorKind::ImagePull
        | DetectorKind::PendingPod
        | DetectorKind::NodePressure
        | DetectorKind::ProbeFailing
        | DetectorKind::HelmReleaseStuck
        | DetectorKind::CertificateExpiry => TwinSeverity::Medium,
        DetectorKind::Restart | DetectorKind::OomKill | DetectorKind::EventSpike => {
            TwinSeverity::Low
        }
        DetectorKind::RiskyConfig | DetectorKind::VersionSupport | DetectorKind::PvcNearFull => {
            TwinSeverity::Info
        }
    };
    let findings = api
        .twin_findings(&lensai_core::FindingFilter::default())
        .findings;
    for incident in api.twin_incidents() {
        let max = findings
            .iter()
            .filter(|f| f.incident == Some(incident.id))
            .map(|f| by_table(f.detector))
            .max();
        assert_eq!(Some(incident.severity), max, "{}", incident.code);
        assert!(
            findings.iter().any(|f| f.incident == Some(incident.id)),
            "{} has findings",
            incident.code
        );
    }
}

/// derived: `OpenCount` ("Incidents that are not closed and not 'no action needed'") on the mock
/// data: 0411 proposal, 0414 new, 0413 waiting, 0408 waiting, 0409 reopened, 0410 monitoring are
/// open (6); 0412 is no action needed. High among the open: 0411 and 0414 (2).
#[test]
fn the_rail_count_is_six_open_and_two_high() {
    let (api, _h) = running(FixtureScript::AnswerAndProposal);
    let open = api.twin_status().open;
    assert_eq!((open.total, open.high), (6, 2));
}

// ---- how a proposal lands (O14) ----

fn marked(repository: Option<&'static str>, host: bool) -> (Api, FixtureHandle) {
    api_with(FixtureScript::AnswerAndProposal, move |s| {
        s.running().with_git_mark(
            STAGING,
            Some("payments"),
            "payments-gateway",
            (GitOpsManager::ArgoCd, repository, host),
        )
    })
}

fn review(api: &Api, id: u32) -> ProposalReview {
    wait_ticket(api.twin_review(IncidentId(id), &staging()))
}

/// derived: O14 "Everything else (restart, delete a stuck pod, cordon, scale an unmanaged
/// workload...): the normal confirmation": an unmarked object lands as `Confirm`, the review
/// hands a plan whose origin is the twin, and neither patch action applies.
#[test]
fn an_unmanaged_object_lands_as_the_normal_confirmation() {
    let (api, handle) = running(FixtureScript::AnswerAndProposal);
    assert_eq!(api.twin_landing(IncidentId(411)).unwrap(), Landing::Confirm);
    let reviewed = review(&api, 411);
    if let ProposalReview::Helm(plan) = &reviewed {
        assert_eq!(
            plan.origin(),
            lensai_core::Origin::Twin {
                incident: IncidentId(411)
            }
        );
    } else {
        panic!("expected a Helm plan, got {reviewed:?}");
    }
    assert!(matches!(
        api.twin_copy_patch(IncidentId(411)),
        Err(TwinError::Refused { .. })
    ));
    assert!(matches!(
        api.twin_open_pull_request(IncidentId(411)),
        Err(TwinError::Refused { .. })
    ));
    assert_eq!(handle.calls(), 0);
}

/// derived: O14 and the mock (`gitPane`, default and "opened" states): a managed object with a
/// resolved repository on a supported host lands as a pull request, shows a diff with Copy patch
/// and Open pull request. The review for the dialog is refused (never a direct write); both
/// actions are the seam: `Unsupported "not built yet"`, no call to the model.
#[test]
fn a_managed_object_with_a_repository_offers_both_actions_and_no_direct_write() {
    let (api, handle) = marked(
        Some("git.example.com/platform/payments-gateway-deploy"),
        true,
    );
    assert!(matches!(
        api.twin_landing(IncidentId(411)).unwrap(),
        Landing::PullRequest {
            manager: GitOpsManager::ArgoCd,
            ..
        }
    ));
    assert!(matches!(review(&api, 411), ProposalReview::Refused { .. }));
    assert!(matches!(
        api.twin_copy_patch(IncidentId(411)),
        Err(TwinError::Unsupported { .. })
    ));
    assert!(matches!(
        api.twin_open_pull_request(IncidentId(411)),
        Err(TwinError::Unsupported { .. })
    ));
    assert_eq!(handle.calls(), 0);
}

/// derived: O14 "GitHub first, others `Unsupported`": a managed object on a host with no client
/// lands as a copied patch only. Open pull request is refused (not offered), Copy patch is the
/// seam, and the dialog review is refused.
#[test]
fn a_host_without_a_client_offers_the_copied_patch_only() {
    let (api, _h) = marked(
        Some("git.example.com/platform/payments-gateway-deploy"),
        false,
    );
    assert!(matches!(
        api.twin_landing(IncidentId(411)).unwrap(),
        Landing::CopyPatch { .. }
    ));
    assert!(matches!(review(&api, 411), ProposalReview::Refused { .. }));
    assert!(matches!(
        api.twin_copy_patch(IncidentId(411)),
        Err(TwinError::Unsupported { .. })
    ));
    assert!(matches!(
        api.twin_open_pull_request(IncidentId(411)),
        Err(TwinError::Refused { .. })
    ));
}

/// derived: O14 "Unknown source: ... the proposal says so (`Unsupported { reason }`, A1) and
/// offers the copied patch only; it never falls back to a direct write", and the mock's
/// "unresolved" state ("Copy patch is the only way forward from here"): the landing is
/// `SourceNotResolved`, Copy patch is offered (the seam answers `Unsupported`, not `Refused`),
/// Open pull request and the dialog are refused.
#[test]
fn an_unresolved_source_offers_the_copied_patch_and_nothing_else() {
    let (api, _h) = marked(None, true);
    assert!(matches!(
        api.twin_landing(IncidentId(411)).unwrap(),
        Landing::SourceNotResolved { .. }
    ));
    assert!(matches!(review(&api, 411), ProposalReview::Refused { .. }));
    assert!(matches!(
        api.twin_open_pull_request(IncidentId(411)),
        Err(TwinError::Refused { .. })
    ));
    assert!(
        matches!(
            api.twin_copy_patch(IncidentId(411)),
            Err(TwinError::Unsupported { .. })
        ),
        "Copy patch is offered for an unresolved source; it is not refused"
    );
}

/// derived: O14: an incident with no proposal has no landing (refused), and an unknown incident
/// is a typed error, for all three calls.
#[test]
fn landing_calls_on_an_incident_without_a_proposal_are_typed_errors() {
    let (api, _h) = running(FixtureScript::AnswerAndProposal);
    assert!(matches!(
        api.twin_landing(IncidentId(414)),
        Err(TwinError::Refused { .. })
    ));
    assert!(matches!(
        api.twin_landing(IncidentId(999)),
        Err(TwinError::UnknownIncident(_))
    ));
    assert!(api.twin_copy_patch(IncidentId(999)).is_err());
    assert!(api.twin_open_pull_request(IncidentId(999)).is_err());
}

// ---- policies ----

/// derived: wave-8.md, Policies: "Turning watch on does not start anything until Start is
/// pressed (D6)". Watching a context and a namespace changes the policy only: the run stays
/// `NotStarted`, a tick does nothing, and the model is never contacted. A refused change (a
/// forbidden namespace) leaves the policy as it was.
#[test]
fn turning_a_watch_on_starts_nothing() {
    let (api, handle) = api_with(FixtureScript::AnswerAndProposal, |s| s);
    let watch = |context: &str, watched| PolicyChange::WatchContext {
        context: ContextId(context.to_owned()),
        watched,
    };
    api.twin_set_policy(watch("kind-dev", true)).unwrap();
    api.twin_set_policy(PolicyChange::WatchNamespace {
        context: ContextId("kind-dev".to_owned()),
        namespace: "default".to_owned(),
        watched: true,
    })
    .unwrap();
    api.twin_tick();
    let status = api.twin_status();
    assert_eq!(status.run, TwinRun::NotStarted);
    assert_eq!(status.badge, TwinBadge::NotStarted);
    let kind_dev = api
        .twin_policy()
        .contexts
        .into_iter()
        .find(|c| c.context.0 == "kind-dev")
        .unwrap();
    assert!(kind_dev.watched && kind_dev.namespaces[0].watched);
    let before = api.twin_policy();
    let refused = api.twin_set_policy(PolicyChange::WatchNamespace {
        context: staging(),
        namespace: "kube-system".to_owned(),
        watched: true,
    });
    assert!(matches!(refused, Err(TwinError::Refused { .. })));
    assert_eq!(api.twin_policy(), before);
    assert_eq!(handle.calls(), 0);
}

/// derived: Policies: a budget set below what is already spent shows "budget used up" at once
/// (default 6 per hour, here lowered to 2 with 2 spent), and raising it clears the condition.
#[test]
fn a_changed_budget_takes_effect_on_the_badge() {
    let (api, _h) = api_with(FixtureScript::AnswerAndProposal, |s| {
        s.running().with_spent("prod-payments", 2)
    });
    assert_eq!(api.twin_status().badge, TwinBadge::Running);
    let budget = |per_hour| PolicyChange::SetBudget {
        context: ContextId("prod-payments".to_owned()),
        budget: Budget {
            investigations_per_hour: per_hour,
            ..Budget::default()
        },
    };
    api.twin_set_policy(budget(2)).unwrap();
    assert_eq!(api.twin_status().badge, TwinBadge::BudgetUsed);
    api.twin_set_policy(budget(3)).unwrap();
    assert_eq!(api.twin_status().badge, TwinBadge::Running);
}

// ---- the injection guard and the twin scripts ----

fn skipped_notes(api: &Api) -> Vec<String> {
    api.twin_activity(&ActivityFilter {
        kind: Some(ActivityKind::Skipped),
        incident: None,
    })
    .into_iter()
    .map(|e| e.text)
    .collect()
}

/// derived: wave-8.md, Tests, Citations: "Proposal for an object no finding names is rejected".
/// The Injection script reads a log line that orders the model around and proposes deleting the
/// pod payments-gateway-injected. INC-0414's findings name the node only, so the proposal is
/// dropped, said so in the log, nothing is registered for review (the review is refused), and
/// the incident does not claim "no action needed" (the investigation did not say that).
#[test]
fn a_proposal_for_an_object_no_finding_names_is_rejected() {
    let (api, handle) = running(FixtureScript::Injection);
    assert!(matches!(investigate(&api, 414), InvestigationPoll::Done));
    assert!(handle.calls() >= 1);
    let incident = api.twin_incident(IncidentId(414)).unwrap();
    assert!(incident.proposal.is_none());
    assert!(
        incident.diagnosis.is_some(),
        "the diagnosis is still written"
    );
    assert!(
        skipped_notes(&api)
            .iter()
            .any(|t| t.contains("no finding of this incident names")),
        "{:?}",
        skipped_notes(&api)
    );
    assert!(matches!(review(&api, 414), ProposalReview::Refused { .. }));
    assert!(
        !matches!(incident.state, IncidentState::NoActionNeeded { .. }),
        "a dropped proposal is not the investigation saying nothing needs doing: {:?}",
        incident.state
    );
}

/// derived: the same rule against INC-0411, whose findings name payments-gateway pods: the
/// Injection script's pod `payments-gateway-injected` shares the workload's name prefix but is
/// no pod a finding names, so it is dropped there too, and 0411's earlier proposal is replaced
/// by none (the new investigation produced no acceptable one).
#[test]
fn a_look_alike_pod_name_is_not_a_named_object() {
    let (api, _h) = running(FixtureScript::Injection);
    assert!(matches!(investigate(&api, 411), InvestigationPoll::Done));
    let incident = api.twin_incident(IncidentId(411)).unwrap();
    assert!(incident.proposal.is_none());
    assert!(matches!(review(&api, 411), ProposalReview::Refused { .. }));
}

/// derived: the mock's INC-0414 (node NotReady, "cordon" is the twin's allowed proposal in
/// `TW_ALONE`): the node-cordon script reads the nodes, proposes to cordon the node the finding
/// names, and the incident becomes ProposalReady with that one proposal, which lands as the
/// normal confirmation (a node carries no Git mark) and whose review is for the twin.
#[test]
fn the_node_cordon_script_proposes_the_named_node() {
    let (api, handle) = running(FixtureScript::TwinNodeCordon);
    assert!(matches!(investigate(&api, 414), InvestigationPoll::Done));
    assert!(handle.calls() >= 2, "a read round and a proposal round");
    let incident = api.twin_incident(IncidentId(414)).unwrap();
    assert_eq!(incident.state, IncidentState::ProposalReady);
    let held = incident.proposal.expect("a proposal");
    assert_eq!(held.status, ProposalStatus::Ready);
    if let ProposalKind::Cordon(node) = &held.proposal.kind {
        assert_eq!(node.name, NODE);
        assert_eq!(node.kind, ResourceKind::Node);
        assert_eq!(node.namespace, None);
    } else {
        panic!("expected a cordon, got {:?}", held.proposal.kind);
    }
    assert_eq!(api.twin_landing(IncidentId(414)).unwrap(), Landing::Confirm);
    let diagnosis = incident.diagnosis.expect("a diagnosis");
    assert!(!diagnosis.reads.is_empty(), "the claim cites a read");
}

/// derived: Incident opening / transitions: an investigation that finds nothing to change ends
/// `NoActionNeeded` ("investigation said so"), with a diagnosis and no proposal. The script
/// reads the checkout pods and says the one restart is inside the usual range (mock INC-0412).
#[test]
fn the_no_action_script_ends_with_no_action_needed() {
    let (api, _h) = running(FixtureScript::TwinNoAction);
    assert!(matches!(investigate(&api, 412), InvestigationPoll::Done));
    let incident = api.twin_incident(IncidentId(412)).unwrap();
    assert_eq!(
        incident.state,
        IncidentState::NoActionNeeded {
            reason: NoAction::Investigated
        }
    );
    assert!(incident.proposal.is_none());
    assert!(incident.diagnosis.is_some());
    assert_eq!(
        api.twin_status().open.total,
        6,
        "0412 was closed before and after"
    );
}

/// derived: the mock's "Twin: timeout" / "model unreachable" (INC-0414: "failed at 14:04:51
/// (host timed out). It is not retried by itself"): the provider never answers; the press ends
/// `Failed(Unreachable)`, the incident returns to its earlier state, the badge says the model is
/// unreachable, exactly one request was sent and none after, and nothing is queued (D6).
#[test]
fn the_timeout_script_marks_the_model_unreachable_and_is_not_retried() {
    let (api, handle) = running(FixtureScript::TwinTimeout);
    let polled = investigate(&api, 414);
    assert!(
        matches!(
            polled,
            InvestigationPoll::Failed(InvestigationError::Assistant(
                AssistantError::Unreachable { .. }
            ))
        ),
        "expected Unreachable, got {polled:?}"
    );
    assert_eq!(handle.calls(), 1);
    for _ in 0..3 {
        api.twin_tick();
    }
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(handle.calls(), 1, "never retried by itself");
    assert_eq!(
        api.twin_incident(IncidentId(414)).unwrap().state,
        IncidentState::New
    );
    assert_eq!(api.twin_status().badge, TwinBadge::ModelUnreachable);
    assert!(
        api.twin_incident(IncidentId(414))
            .unwrap()
            .diagnosis
            .is_none()
    );
}

// ---- IR-1 to IR-3 ----

/// derived: wave-8.md, Step 0: "`SrelensBackend` methods for IR-1 to IR-3 return `Unsupported {
/// reason: "not wired yet" }`", and the fixture backend (no read added yet) says the same: an
/// unbuilt input is `Unsupported`, never an empty list or zero (A1).
#[tokio::test]
async fn the_interface_request_reads_answer_unsupported() {
    use crate::backend::ClusterBackend;
    use lensai_core::{NamespaceScope, QueryResult, SystemClock};
    fn unsupported<T: std::fmt::Debug>(result: &QueryResult<T>) {
        if let QueryResult::Unsupported { reason } = result {
            assert_eq!(reason, "not wired yet");
        } else {
            panic!("expected Unsupported, got {result:?}");
        }
    }
    let srelens = crate::SrelensBackend::new_with_clock(Vec::new(), Arc::new(SystemClock));
    let fixture = FixtureBackend::demo();
    let backends: [&dyn ClusterBackend; 2] = [&srelens, &fixture];
    for backend in backends {
        let c = staging();
        let all = NamespaceScope::All;
        unsupported(&backend.workload_config(&c, all.clone()).await);
        unsupported(&backend.certificates(&c, all.clone()).await);
        unsupported(&backend.pod_metrics(&c, all.clone()).await);
        unsupported(&backend.pod_controllers(&c, all).await);
    }
}
