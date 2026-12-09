//! The triage calls through `Api` and its tickets, against a fake command (a `/bin/sh` script
//! written by the test; no real AI CLI, no cluster). Expected values are `derived` from design
//! sections 3 and 6: Triage now keeps a labelled verdict, "Triage automatically" is off until
//! the user turns it on, the chosen command comes from settings.toml, presets are offered by
//! PATH check with Custom always.
#![cfg(feature = "fixtures")]

use super::test_support::api_over_fixture;
use super::test_support_free::wait_ticket;
use crate::sre::TriageError;
use crate::sre::book::IssueBook;
use crate::sre::triage::service::{TriageReport, TriageStatus};
use crate::sre::triage::tests_brief::issue;
use crate::{FixtureBackend, SettingsStore};
use kubecortex_core::sre::{TriageResult, TriageVerdict};
use kubecortex_core::{Settings, TriagePreset};
use std::sync::Arc;

#[test]
fn triage_now_reads_the_command_from_settings_and_keeps_the_verdict() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("fake.sh");
    std::fs::write(
        &script,
        "cat > /dev/null\necho 'VERDICT: CAN_WAIT'\necho 'REASON: one replica of three'\n",
    )
    .unwrap();
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let store = Arc::new(SettingsStore::in_memory(Settings::default()));
    let api = api.with_settings(Arc::clone(&store));
    let mut i = issue();
    i.triage = None;
    i.explain.clear();
    let id = i.id.clone();
    api.with_sre_issues(|b| *b = IssueBook::from_parts(vec![i], vec![]));

    // Nothing chosen: a typed error, and the status says so.
    let r = wait_ticket(api.sre_triage_now(&id));
    assert!(matches!(r, Err(TriageError::Command(_))), "{r:?}");
    assert_eq!(api.sre_triage_status().status, TriageStatus::NotSet);

    store
        .update(|s| {
            s.sre_triage.preset = Some(TriagePreset::Custom);
            s.sre_triage.custom_command =
                vec!["/bin/sh".to_owned(), script.to_string_lossy().into_owned()];
        })
        .unwrap();
    assert_eq!(api.sre_triage_status().status, TriageStatus::Off);
    assert_eq!(
        wait_ticket(api.sre_triage_due()),
        Err(TriageError::AutomaticOff)
    );
    let TriageReport::Done(t) = wait_ticket(api.sre_triage_now(&id)).unwrap() else {
        panic!()
    };
    assert_eq!(
        t.result,
        TriageResult::Verdict {
            verdict: TriageVerdict::CanWait,
            reason: "one replica of three".to_owned()
        }
    );
    let brief = api.sre_triage_brief(&id).unwrap();
    assert!(brief.text.contains("--- BEGIN DATA ---"));
    assert!(api.sre_triage_presets().contains(&TriagePreset::Custom));
    api.sre_set_triage_automatic(true);
    assert_eq!(api.sre_triage_status().status, TriageStatus::On);
}

/// derived (design section 4: a verdict and the Explain more answers are kept on the issue; the
/// agent's store keeps the issues across a restart, `docs/plans/wave-34.md` "status transitions
/// and persistence"): a triage verdict and an Explain answer written by a ticket are saved, so a
/// fresh `Api` over the same folder reads them. Before the fix they were only in memory.
#[test]
fn triage_now_and_explain_are_saved_to_the_agents_folder() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("fake.sh");
    std::fs::write(
        &script,
        "cat > /dev/null\necho 'VERDICT: NEEDS_ATTENTION'\necho 'REASON: the only replica crashes'\n",
    )
    .unwrap();
    let store_dir = dir.path().join("sre");
    let mut settings = Settings::default();
    settings.sre_triage.preset = Some(TriagePreset::Custom);
    settings.sre_triage.custom_command =
        vec!["/bin/sh".to_owned(), script.to_string_lossy().into_owned()];
    let store = Arc::new(SettingsStore::in_memory(settings));
    // Its own run folder base: services made by `from_process` share the system temp folder and
    // number their run folders from 1 each, so two in one process can collide.
    let scratch = dir.path().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let service = crate::sre::TriageService::new(Vec::new(), None, scratch);
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let api = api
        .with_settings(Arc::clone(&store))
        .with_sre_triage(Arc::new(service))
        .with_sre_dir(&store_dir);
    let mut i = issue();
    i.triage = None;
    i.explain.clear();
    let id = i.id.clone();
    api.with_sre_issues(|b| *b = IssueBook::from_parts(vec![i], vec![]));

    let TriageReport::Done(_) = wait_ticket(api.sre_triage_now(&id)).unwrap() else {
        panic!("not run")
    };
    let (again, _spy) = api_over_fixture(FixtureBackend::demo());
    let again = again.with_sre_dir(&store_dir);
    let kept = again.sre_issue(&id).expect("the issue was saved");
    assert_eq!(
        kept.triage.map(|t| t.result),
        Some(TriageResult::Verdict {
            verdict: TriageVerdict::NeedsAttention,
            reason: "the only replica crashes".to_owned()
        })
    );
    drop(again);

    wait_ticket(api.sre_explain(&id, "Is the probe too strict?")).unwrap();
    let (third, _spy) = api_over_fixture(FixtureBackend::demo());
    let third = third.with_sre_dir(&store_dir);
    let kept = third.sre_issue(&id).unwrap();
    assert_eq!(
        kept.explain
            .iter()
            .map(|a| a.question.as_str())
            .collect::<Vec<_>>(),
        vec!["Is the probe too strict?"]
    );
}
