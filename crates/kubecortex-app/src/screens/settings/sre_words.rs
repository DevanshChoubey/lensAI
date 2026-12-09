//! Settings > SRE agent in words (Wave 34, slice C): the state chip, the MCP line, the presets'
//! command lines and which were not found, what Triage automatically sends and to whom, the Test
//! result, the runs-per-hour check and the mute rules' places. Each says what the engine reported
//! and nothing more (rule A1).
//!
//! provenance: derived: `design/mock/index.html` `srePane` and the actions `sreonoff`, `sretest`
//! (2026-12-09) for the words; `docs/plans/wave-34.md` for where the engine differs (no live
//! collector, `timeout_secs` not "60 s", no "Send log lines"); owner decision 2026-12-09 recorded
//! in the design doc (commands run with the user's home folder).

use crate::shell::{ClockZone, format_hms};
use kubecortex_api::SreRun;
use kubecortex_api::sre::TriageError;
use kubecortex_api::sre::triage::command::PRESETS;
use kubecortex_api::sre::triage::service::{TestOutcome, TestReport};
use kubecortex_core::sre::{MuteRule, MuteScope, TriageResult};
use kubecortex_core::{SettingValue, SreTriageSettings, TriagePreset};
use std::time::SystemTime;

/// The plain line under Watched contexts: nothing reads them in the background in this build.
///
/// provenance: derived: `docs/plans/wave-34.md` "What I found reading the code" item 1 ("There is
/// no live collector").
pub(crate) const NO_COLLECTOR: &str = "Reading these contexts in the background is not built yet; the issues list shows what has been recorded.";

/// How a run is contained, in the engine's terms: the empty folder, the environment allowlist
/// (`command::BASE_ENV`, which leaves out `KUBECONFIG`, every `KUBE*` and anything with `MCP`), the
/// masked brief on stdin, and the user's home folder (owner decision 2026-12-09).
pub(crate) const CONTAINMENT: &str = "Each run starts in an empty temporary folder with a cleared environment: only names such as PATH, HOME, your locale and proxy settings are passed, never KUBECONFIG, any other KUBE variable or MCP settings. It gets the masked brief on stdin and runs with your home folder, so the command's own sign-in works. KubeCortex AI reads only what it prints, and the cluster's text in the brief is marked as data, not instructions.";

/// What a brief holds and never holds (the same sentence the issue's "What the AI tool gets" uses,
/// without log lines: no collector sends any).
pub(crate) const BRIEF_HOLDS: &str = "A brief holds object names, status, conditions, events, readings and what changed (kinds, names, revisions, times). Never Secret values, ConfigMap values, env var values, Helm values or tokens.";

/// The state chip beside On and Off: the slice A status line's lead ("Running" only after a
/// recorded pass, else "On", "Paused" or "Off"), and whether it is the running tone.
pub(crate) fn chip(lead: &str) -> (&str, bool) {
    (lead, lead == "Running")
}

/// What the app knows of the MCP server for the SRE agent row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct McpLook {
    /// Whether it is listening.
    pub(crate) listening: bool,
    /// Whether this platform can run it at all.
    pub(crate) can_run: bool,
    /// When turning the agent on (or Send to AI) started it, if it did.
    pub(crate) by_agent: Option<SystemTime>,
}

/// The line under On and Off about the MCP server: said only when it is true.
pub(crate) fn mcp_line(run: SreRun, mcp: McpLook, zone: ClockZone) -> Option<String> {
    match (run, mcp.listening, mcp.by_agent) {
        (_, true, Some(at)) => Some(format!(
            "The MCP server started with the SRE agent at {}. Turning the agent off does not stop it; it keeps running until you stop it or quit.",
            format_hms(at, zone)
        )),
        (SreRun::Off, false, _) if mcp.can_run => Some(
            "Turning it on also starts the MCP server, so Send to AI has an outbox.".to_owned(),
        ),
        (SreRun::On | SreRun::Paused { .. }, false, _) if mcp.can_run => Some(
            "The MCP server is not running. Send to AI starts it when you send an issue."
                .to_owned(),
        ),
        (_, true, None) => {
            Some("The MCP server is running, so Send to AI has an outbox.".to_owned())
        }
        (SreRun::Off | SreRun::On | SreRun::Paused { .. }, false, _) => None,
    }
}

/// The program and arguments a preset runs, as one line (`claude -p --tools "" ...`), from the
/// engine's table; for ollama with the model name, or `<model>` until one is typed. Custom has no
/// line of its own: the user types it.
pub(crate) fn preset_line(preset: TriagePreset, model: Option<&str>) -> Option<String> {
    let spec = PRESETS.iter().find(|p| p.preset == preset)?;
    let mut words = vec![spec.program.to_owned()];
    words.extend(spec.args.iter().map(|a| shown_arg(a)));
    if preset == TriagePreset::Ollama {
        let model = model.map(str::trim).filter(|m| !m.is_empty());
        words.push(model.map_or_else(|| "<model>".to_owned(), shown_arg));
    }
    Some(words.join(" "))
}

/// An argument as it would be typed: quoted when it is empty or has a space.
fn shown_arg(arg: &str) -> String {
    if arg.is_empty() || arg.contains(' ') {
        format!("\"{arg}\"")
    } else {
        arg.to_owned()
    }
}

/// Which presets were not offered, and why: "Gemini CLI is not offered: gemini is not on PATH."
/// Computed from the offered list and the engine's table, so no name is written here.
pub(crate) fn not_offered(offered: &[TriagePreset]) -> Option<String> {
    let missing: Vec<String> = PRESETS
        .iter()
        .filter(|p| !offered.contains(&p.preset))
        .map(|p| {
            format!(
                "{} is not offered: {} is not on PATH.",
                p.preset.label(),
                p.program
            )
        })
        .collect();
    (!missing.is_empty()).then(|| missing.join(" "))
}

/// Where a brief goes with the chosen command, in the mock's words.
fn vendor(preset: TriagePreset) -> String {
    match preset {
        TriagePreset::Ollama => "stays on this machine (a local model)".to_owned(),
        TriagePreset::Custom => "goes wherever your custom command sends it".to_owned(),
        TriagePreset::ClaudeCode | TriagePreset::Codex | TriagePreset::Gemini => format!(
            "goes to the service behind {}, under your own plan",
            preset.label()
        ),
    }
}

/// What Triage automatically does, on or off, with the chosen command's name.
pub(crate) fn auto_words(on: bool, preset: Option<TriagePreset>) -> String {
    match (on, preset) {
        (false, _) => "Off. Nothing is sent until you press Triage now or Ask on an issue. New issues stay Not triaged.".to_owned(),
        (true, None) => "On. No triage command is chosen, so nothing is sent until you choose one above.".to_owned(),
        (true, Some(preset)) => format!(
            "On. For each new or worsened issue, KubeCortex AI sends its masked brief to {} without asking, and the brief {}.",
            preset.label(),
            vendor(preset)
        ),
    }
}

/// The runs-per-hour hint, with the run limit from the settings (not the mock's 60 s).
pub(crate) fn runs_hint(timeout_secs: u32) -> String {
    format!("One runs at a time; each stops after {timeout_secs} s.")
}

/// The typed runs-per-hour figure, or the one line that says why it is not saved.
pub(crate) fn parse_runs(text: &str) -> Result<u32, String> {
    let range = SreTriageSettings::RUNS_PER_HOUR;
    let why = || {
        format!(
            "Not saved: enter a whole number from {} to {}.",
            range.start(),
            range.end()
        )
    };
    let n: u32 = text.trim().parse().map_err(|_| why())?;
    if range.contains(&n) {
        Ok(n)
    } else {
        Err(why())
    }
}

/// A command typed for Custom, as a program and its arguments: split at spaces, run without a
/// shell (no quoting, no variables).
pub(crate) fn custom_words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

/// Where a mute rule applies: "staging-eu / namespace shop" or "staging-eu / owner alpha".
pub(crate) fn mute_place(rule: &MuteRule) -> String {
    match &rule.scope {
        MuteScope::Namespace(ns) => format!("{} / namespace {ns}", rule.context.as_str()),
        MuteScope::Owner(owner) => format!("{} / owner {owner}", rule.context.as_str()),
    }
}

/// The tone of the Test result card's chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardTone {
    /// It answered with a verdict.
    Ok,
    /// It answered, not as a verdict.
    Warn,
    /// It did not run to the end.
    Bad,
}

/// The Test result card (the mock's `.msrc`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Card {
    /// The chip's tone.
    pub(crate) tone: CardTone,
    /// The chip's words.
    pub(crate) chip: &'static str,
    /// The heading.
    pub(crate) title: String,
    /// The lines under it.
    pub(crate) lines: Vec<String>,
}

/// The Test result: a card from what the command did, or one compact line for a typed error.
pub(crate) fn test_card(
    result: &Result<TestReport, TriageError>,
    at: SystemTime,
    zone: ClockZone,
) -> Result<Card, String> {
    let checked = format!("Checked {}.", format_hms(at, zone));
    let report = match result {
        Ok(report) => report,
        Err(TriageError::Command(kubecortex_api::sre::triage::command::CommandError::NotSet)) => {
            return Err(
                "Choose a triage command first, then Test runs it on a sample brief.".to_owned(),
            );
        }
        Err(
            e @ (TriageError::Command(_)
            | TriageError::NotFound { .. }
            | TriageError::NotOpen { .. }
            | TriageError::EmptyQuestion
            | TriageError::QuestionTooLong { .. }
            | TriageError::Cancelled
            | TriageError::AutomaticOff
            | TriageError::NoAnswer
            | TriageError::Run(_)),
        ) => return Err(format!("Test did not run: {e}.")),
    };
    let by = &report.by;
    Ok(match &report.outcome {
        TestOutcome::Replied {
            printed,
            understood,
        } => {
            let printed = if printed.trim().is_empty() {
                "It read the fixed sample brief and printed nothing.".to_owned()
            } else {
                format!(
                    "It read the fixed sample brief and printed: {}",
                    printed.trim()
                )
            };
            let (tone, chip, read) = match understood {
                TriageResult::Verdict { verdict, reason } => (
                    CardTone::Ok,
                    "Worked",
                    format!(
                        "KubeCortex AI reads it as the verdict {}, reason \"{reason}\".",
                        verdict.label()
                    ),
                ),
                TriageResult::NotTriaged { reason } => (
                    CardTone::Warn,
                    "Answered, not as a verdict",
                    format!("KubeCortex AI could not read it as a verdict: {reason}."),
                ),
            };
            Card {
                tone,
                chip,
                title: format!("{by} answered"),
                lines: vec![
                    printed,
                    read,
                    format!("Nothing from your clusters was sent. {checked}"),
                ],
            }
        }
        TestOutcome::Failed { reason } => Card {
            tone: CardTone::Bad,
            chip: "Did not work",
            title: format!("{by} did not run to the end"),
            lines: vec![
                format!("{}.", reason.trim().trim_end_matches('.')),
                format!(
                    "KubeCortex AI did not change anything and nothing from your clusters was sent. {checked}"
                ),
            ],
        },
    })
}

#[cfg(test)]
#[path = "sre_words_tests.rs"]
mod tests;
