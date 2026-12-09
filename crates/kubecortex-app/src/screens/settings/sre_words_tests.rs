//! Settings > SRE agent words.
//!
//! provenance: `derived: mock NOTES SRE agent section` (`srePane`: "Turning it on also starts the
//! MCP server, so Send to AI has an outbox.", the vendor wording per preset, "Gemini CLI is not
//! offered: gemini is not on PATH", the Test card's "Nothing from your clusters was sent"),
//! `derived: docs/plans/wave-34.md` ("each stops after 60 s" is `timeout_secs`; no collector) and
//! `derived: owner decision 2026-12-09 recorded in the design doc` (runs with the home folder).

use super::*;
use kubecortex_api::sre::triage::command::{BASE_ENV, CommandError};
use kubecortex_core::ContextId;
use kubecortex_core::sre::{DetectorKind, TriageVerdict};
use std::time::Duration;

fn at(secs: u64) -> SystemTime {
    // 08:00:00 UTC is the fixture epoch; any fixed time will do for the words.
    kubecortex_api::fixture_epoch() + Duration::from_secs(secs)
}

#[test]
fn the_mcp_line_is_said_only_when_it_is_true() {
    let off = McpLook {
        listening: false,
        can_run: true,
        by_agent: None,
    };
    assert_eq!(
        mcp_line(SreRun::Off, off, ClockZone::Utc).as_deref(),
        Some("Turning it on also starts the MCP server, so Send to AI has an outbox.")
    );
    let cannot = McpLook {
        can_run: false,
        ..off
    };
    assert_eq!(
        mcp_line(SreRun::Off, cannot, ClockZone::Utc),
        None,
        "turning it on starts nothing"
    );
    let started = McpLook {
        listening: true,
        can_run: true,
        by_agent: Some(at(12)),
    };
    assert_eq!(
        mcp_line(SreRun::On, started, ClockZone::Utc).as_deref(),
        Some(
            "The MCP server started with the SRE agent at 08:00:12. Turning the agent off does \
             not stop it; it keeps running until you stop it or quit."
        )
    );
    let by_user = McpLook {
        by_agent: None,
        ..started
    };
    assert_eq!(
        mcp_line(SreRun::Off, by_user, ClockZone::Utc).as_deref(),
        Some("The MCP server is running, so Send to AI has an outbox.")
    );
}

#[test]
fn each_preset_line_is_the_engines_program_and_arguments() {
    // derived: kubecortex_api::sre::triage::command::PRESETS is the one place the flags are
    // written; the line is its program then its arguments, an empty one shown as "".
    let spec = |p: TriagePreset| PRESETS.iter().find(|s| s.preset == p).unwrap();
    let claude = spec(TriagePreset::ClaudeCode);
    let mut expected = vec![claude.program.to_owned()];
    expected.extend(claude.args.iter().map(|a| {
        if a.is_empty() {
            "\"\"".to_owned()
        } else {
            (*a).to_owned()
        }
    }));
    assert_eq!(
        preset_line(TriagePreset::ClaudeCode, None),
        Some(expected.join(" "))
    );
    assert_eq!(
        preset_line(TriagePreset::Ollama, None).as_deref(),
        Some("ollama run <model>")
    );
    assert_eq!(
        preset_line(TriagePreset::Ollama, Some(" small-model ")).as_deref(),
        Some("ollama run small-model")
    );
    assert_eq!(preset_line(TriagePreset::Custom, None), None);
}

#[test]
fn the_not_offered_line_is_computed_from_what_was_found() {
    assert_eq!(
        not_offered(&[
            TriagePreset::ClaudeCode,
            TriagePreset::Codex,
            TriagePreset::Custom
        ])
        .as_deref(),
        Some(
            "Gemini CLI is not offered: gemini is not on PATH. Local model via ollama is not \
             offered: ollama is not on PATH."
        )
    );
    let all: Vec<TriagePreset> = TriagePreset::ALL.to_vec();
    assert_eq!(not_offered(&all), None);
}

#[test]
fn triage_automatically_says_what_is_sent_and_to_whom() {
    assert_eq!(
        auto_words(false, Some(TriagePreset::ClaudeCode)),
        "Off. Nothing is sent until you press Triage now or Ask on an issue. New issues stay Not \
         triaged."
    );
    assert_eq!(
        auto_words(true, Some(TriagePreset::Codex)),
        "On. For each new or worsened issue, KubeCortex AI sends its masked brief to Codex \
         without asking, and the brief goes to the service behind Codex, under your own plan."
    );
    assert!(
        auto_words(true, Some(TriagePreset::Ollama))
            .ends_with("stays on this machine (a local model).")
    );
    assert!(
        auto_words(true, Some(TriagePreset::Custom))
            .ends_with("goes wherever your custom command sends it.")
    );
    assert!(auto_words(true, None).contains("nothing is sent until you choose one"));
}

#[test]
fn runs_per_hour_takes_the_settings_range_and_says_why_not() {
    // derived: SreTriageSettings::RUNS_PER_HOUR is 1..=600.
    assert_eq!(parse_runs("20"), Ok(20));
    assert_eq!(parse_runs(" 600 "), Ok(600));
    let why = "Not saved: enter a whole number from 1 to 600.";
    for bad in ["0", "601", "ten", "", "2.5", "-3"] {
        assert_eq!(parse_runs(bad), Err(why.to_owned()), "{bad:?}");
    }
    assert_eq!(
        runs_hint(120),
        "One runs at a time; each stops after 120 s."
    );
}

#[test]
fn the_containment_sentence_says_only_what_the_environment_list_guarantees() {
    // derived: command::BASE_ENV leaves out KUBECONFIG, every KUBE* name and anything with MCP;
    // HOME is on it (owner decision 2026-12-09).
    assert!(
        BASE_ENV
            .iter()
            .all(|n| !n.starts_with("KUBE") && !n.contains("MCP"))
    );
    assert!(BASE_ENV.contains(&"HOME"));
    assert!(CONTAINMENT.contains("never KUBECONFIG, any other KUBE variable or MCP settings"));
    assert!(CONTAINMENT.contains("runs with your home folder"));
    assert!(CONTAINMENT.contains("masked brief on stdin"));
    assert_eq!(
        custom_words("  /bin/sh  my-script.sh "),
        vec!["/bin/sh", "my-script.sh"]
    );
}

#[test]
fn the_test_card_uses_the_outcome_fields() {
    let ok = Ok(TestReport {
        by: "Custom command".to_owned(),
        outcome: TestOutcome::Replied {
            printed: "VERDICT: NOISE\nREASON: a fictional sample".to_owned(),
            understood: TriageResult::Verdict {
                verdict: TriageVerdict::Noise,
                reason: "a fictional sample".to_owned(),
            },
        },
    });
    let card = test_card(&ok, at(7), ClockZone::Utc).unwrap();
    assert_eq!(card.tone, CardTone::Ok);
    assert_eq!(card.chip, "Worked");
    assert_eq!(card.title, "Custom command answered");
    assert_eq!(
        card.lines,
        vec![
            "It read the fixed sample brief and printed: VERDICT: NOISE\nREASON: a fictional sample".to_owned(),
            format!("KubeCortex AI reads it as the verdict {}, reason \"a fictional sample\".", TriageVerdict::Noise.label()),
            "Nothing from your clusters was sent. Checked 08:00:07.".to_owned(),
        ]
    );
    let failed = Ok(TestReport {
        by: "Codex".to_owned(),
        outcome: TestOutcome::Failed {
            reason: "codex exited with code 1".to_owned(),
        },
    });
    let card = test_card(&failed, at(7), ClockZone::Utc).unwrap();
    assert_eq!(card.tone, CardTone::Bad);
    assert_eq!(card.title, "Codex did not run to the end");
    assert_eq!(card.lines[0], "codex exited with code 1.");
    assert_eq!(
        test_card(
            &Err(TriageError::Command(CommandError::NotSet)),
            at(7),
            ClockZone::Utc
        ),
        Err("Choose a triage command first, then Test runs it on a sample brief.".to_owned())
    );
    assert_eq!(
        test_card(
            &Err(TriageError::Command(CommandError::EmptyCustom)),
            at(7),
            ClockZone::Utc
        ),
        Err("Test did not run: the Custom command is empty.".to_owned())
    );
}

#[test]
fn a_mute_rules_place_names_its_context_and_scope() {
    let rule = MuteRule {
        context: ContextId("staging-eu".to_owned()),
        detector: DetectorKind::CrashLoop,
        scope: MuteScope::Namespace("shop".to_owned()),
    };
    assert_eq!(mute_place(&rule), "staging-eu / namespace shop");
    let owner = MuteRule {
        scope: MuteScope::Owner("alpha".to_owned()),
        ..rule
    };
    assert_eq!(mute_place(&owner), "staging-eu / owner alpha");
    assert_eq!(chip("Running"), ("Running", true));
    assert_eq!(chip("On"), ("On", false));
}
