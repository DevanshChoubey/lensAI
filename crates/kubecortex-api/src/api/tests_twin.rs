//! Tests for the twin on `Api` (Wave 8 step 0): D6 by construction, refusals that make no call,
//! propose-only (A4, A10), the Git landing seam (O14).
//! Expected values are derived by hand from `docs/plans/wave-8.md` ("Twin state machine", "Rules
//! this wave leans on", O14) and the mock's states (`design/mock/index.html`, read 2026-11-29),
//! never copied from the engine's output.
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support_free::{FixedClock, api_over, wait_ticket};
use crate::assistant::{AssistantParts, FixtureHandle, FixtureScript, KeyVault};
use crate::settings::SettingsStore;
use crate::twin::{InvestigationPoll, TwinSeed};
use crate::{FixtureBackend, HelmScenario, ProposalReview};
use kubecortex_core::{
    AssistantSettings, Clock, ContextId, GitOpsManager, IncidentId, InvestigationError, Landing,
    ProviderKind, Settings, TwinError, TwinRun,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

const STAGING: &str = "staging-eu";

fn settings(ready: bool) -> Settings {
    let assistant = if ready {
        AssistantSettings {
            provider: Some(ProviderKind::Compatible),
            endpoint: Some("http://127.0.0.1:11434".to_owned()),
            model: Some("example-large".to_owned()),
            ..AssistantSettings::default()
        }
    } else {
        AssistantSettings::default()
    };
    Settings {
        assistant,
        ..Settings::default()
    }
}

fn twin(seed: impl FnOnce(TwinSeed) -> TwinSeed, ready: bool) -> (Api, FixtureHandle) {
    let handle = FixtureHandle::new(FixtureScript::AnswerAndProposal);
    let now = FixedClock.now();
    let api = api_over(Arc::new(FixtureBackend::demo_with_helm(
        &HelmScenario::mock(),
    )))
    .with_key_vault(KeyVault::memory())
    .with_settings(Arc::new(SettingsStore::in_memory(settings(ready))))
    .with_assistant(AssistantParts::from_fixture(&handle))
    .with_twin_seed(seed(TwinSeed::staging_eu(now)));
    (api, handle)
}

fn staging() -> ContextId {
    ContextId(STAGING.to_owned())
}

/// derived: wave-8.md D6 and the plan's tick rule: start, pause, resume, ticks, a stale context
/// and reads of every view contact no model; only the user's Investigate press does.
#[test]
fn nothing_contacts_the_model_until_investigate() {
    let (api, handle) = twin(|s| s, true);
    let _ = api.twin_status();
    assert!(api.twin_start().is_ok());
    for _ in 0..3 {
        api.twin_tick();
    }
    let _ = (
        api.twin_findings(&kubecortex_core::FindingFilter::default()),
        api.twin_incidents(),
    );
    let _ = (api.twin_coverage(), api.twin_memory(), api.twin_policy());
    assert!(api.twin_pause().is_ok());
    assert!(api.twin_resume().is_ok());
    assert_eq!(
        handle.calls(),
        0,
        "no frame, tick or twin control may call the model"
    );

    let mut ticket = api.twin_investigate(IncidentId(414));
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        match ticket.poll() {
            InvestigationPoll::Running(_) if Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(2));
            }
            InvestigationPoll::Running(_)
            | InvestigationPoll::Done
            | InvestigationPoll::Failed(_)
            | InvestigationPoll::Stopped
            | InvestigationPoll::Taken => break,
        }
    }
    assert!(
        handle.calls() >= 1,
        "Investigate is the one call that reaches the model"
    );
}

/// derived: wave-8.md "Twin state machine": a refused press queues nothing and makes no call.
#[test]
fn refused_presses_make_no_call() {
    // Not started.
    let (api, handle) = twin(|s| s, true);
    assert_not_started(&api, &handle);
    // Paused.
    let (api, handle) = twin(|s| s, true);
    api.twin_start().unwrap();
    api.twin_pause().unwrap();
    assert_refused(&api, &handle, &InvestigationError::Paused);
    // Stale context.
    let (api, handle) = twin(|s| s.running().with_stale(STAGING, 600), true);
    assert!(matches!(
        refusal(&api, 414),
        InvestigationError::Stale { .. }
    ));
    assert_eq!(handle.calls(), 0);
    // No model set up.
    let (api, handle) = twin(TwinSeed::running, false);
    assert_eq!(refusal(&api, 414), InvestigationError::NoModel);
    assert_eq!(handle.calls(), 0);
    // Budget used up (default 6 per hour).
    let (api, handle) = twin(|s| s.running().with_spent(STAGING, 6), true);
    assert!(matches!(
        refusal(&api, 414),
        InvestigationError::BudgetUsed { .. }
    ));
    assert_eq!(handle.calls(), 0);
}

fn refusal(api: &Api, n: u32) -> InvestigationError {
    match api.twin_investigate(IncidentId(n)).poll() {
        InvestigationPoll::Failed(why) => why,
        InvestigationPoll::Running(_)
        | InvestigationPoll::Done
        | InvestigationPoll::Stopped
        | InvestigationPoll::Taken => panic!("expected a refusal"),
    }
}

fn assert_refused(api: &Api, handle: &FixtureHandle, why: &InvestigationError) {
    assert_eq!(&refusal(api, 414), why);
    assert_eq!(handle.calls(), 0);
}

fn assert_not_started(api: &Api, handle: &FixtureHandle) {
    assert_refused(api, handle, &InvestigationError::NotStarted);
    assert_eq!(api.twin_status().run, TwinRun::NotStarted);
}

/// derived: wave-8.md O2 and the plan: Pause on a twin that never started is refused, and a
/// real cluster (no detectors yet) answers `Unsupported` rather than inventing a start.
#[test]
fn pause_before_start_is_refused() {
    let (api, _h) = twin(|s| s, true);
    assert!(matches!(api.twin_pause(), Err(TwinError::Refused { .. })));
    let bare = api_over(Arc::new(FixtureBackend::demo()));
    assert!(matches!(
        bare.twin_start(),
        Err(TwinError::Unsupported { .. })
    ));
}

/// derived: wave-8.md O14 (owner): an object managed from Git never gets a direct write; the
/// review is refused, the landing is a pull request, and the PR half is `Unsupported` for now.
#[test]
fn git_managed_object_is_never_written_directly() {
    let mark = (
        GitOpsManager::ArgoCd,
        Some("https://git.example.com/acme/deploy"),
        true,
    );
    let (api, _h) = twin(
        |s| {
            s.running()
                .with_git_mark(STAGING, Some("payments"), "payments-gateway", mark)
        },
        true,
    );
    let landing = api.twin_landing(IncidentId(411)).unwrap();
    assert!(
        matches!(landing, Landing::PullRequest { .. }),
        "{landing:?}"
    );
    let review = wait_ticket(api.twin_review(IncidentId(411), &staging()));
    assert!(
        matches!(review, ProposalReview::Refused { .. }),
        "{review:?}"
    );
    assert!(matches!(
        api.twin_open_pull_request(IncidentId(411)),
        Err(TwinError::Unsupported { .. })
    ));
}

/// derived: wave-8.md A5: a review opened from another context is refused.
#[test]
fn review_on_another_context_is_not_offered() {
    let (api, _h) = twin(TwinSeed::running, true);
    let other = ContextId("kind-dev".to_owned());
    let review = wait_ticket(api.twin_review(IncidentId(411), &other));
    assert!(
        matches!(review, ProposalReview::WrongContext { .. }),
        "{review:?}"
    );
}

/// derived: A10 and the plan's "cannot act": the twin's surface hands out plans only. Neither
/// the API file nor the twin module names a `Confirmation` or a `Provider` outside the one
/// investigate path (D6 by construction).
#[test]
fn twin_code_cannot_confirm_or_reach_a_provider() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![dir.join("api/twin.rs")];
    for entry in std::fs::read_dir(dir.join("twin")).unwrap() {
        files.push(entry.unwrap().path());
    }
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&file).unwrap();
        let code: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let tests_begin = code.find("#[cfg(test)]").unwrap_or(code.len());
        let code = &code[..tests_begin];
        assert!(
            !code.contains("Confirmation"),
            "{name} names a Confirmation"
        );
        if name != "investigate.rs" && name != "twin.rs" {
            assert!(!code.contains("Provider"), "{name} names a Provider");
        }
    }
}

/// derived: assistant/mask.rs rule 3 (`password=<value>` is masked) plus D7: Memory never stores
/// text the masking list would mask; the fact is refused and nothing is kept.
#[test]
fn memory_refuses_a_credential() {
    let (api, _h) = twin(|s| s, true);
    let before = api.twin_memory().facts.len();
    let bad = api.twin_add_fact(&staging(), "the ledger-db password=hunter2-example");
    assert!(matches!(bad, Err(TwinError::Refused { .. })), "{bad:?}");
    assert_eq!(api.twin_memory().facts.len(), before);
}
