//! The panel's words: freshness text, the answer's byline, a proposal's label and the notice for
//! each way a turn can fail. Wording is from the mock; every fact in it (a host, a status, a wait,
//! a time) is a field of what `kubecortex-api` returned, never worked out here (rule C5).

use crate::shell::{ClockZone, format_hms};
use kubecortex_core::{
    Answer, AssistantError, Freshness, ProposalKind, ReadState, ReadStep, Source, SourceKind,
};
use std::time::Duration;

/// A freshness as the chips and the byline say it (the mock's `frTxt`).
pub(super) fn fresh(freshness: Freshness, zone: ClockZone) -> String {
    match freshness {
        Freshness::Live => "live".to_owned(),
        Freshness::Stale { since } => format!("stale since {}", format_hms(since, zone)),
        Freshness::Snapshot { at } => format!("snapshot {}", format_hms(at, zone)),
    }
}

/// Bytes as kilobytes with one decimal, rounded half up, in integers (the mock's "1.2 KB").
pub(super) fn kilobytes(bytes: u64) -> String {
    let tenths = bytes.saturating_mul(10).saturating_add(512) / 1024;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// The line over an answer (the mock's `asstWho`). The engine's own count of cited sources and its
/// `oldest` freshness; with nothing cited there is no freshness to claim (rule A2).
pub(super) fn byline(answer: &Answer, zone: ClockZone) -> String {
    let n = answer.cited().len();
    let sources = if n == 1 { "source" } else { "sources" };
    let oldest = answer
        .oldest
        .map_or_else(String::new, |f| format!(" Oldest: {}.", fresh(f, zone)));
    format!(
        "Assistant, from {n} {sources}.{oldest} Sent {} KB to {}.",
        kilobytes(answer.sent_bytes),
        answer.host
    )
}

/// One row of "What I read": the engine's label and the read's freshness.
pub(super) fn read_row(source: &Source, zone: ClockZone) -> String {
    format!("{}, {}", source.label, fresh(source.freshness, zone))
}

/// What a read step says: the verb for where it stands, then the engine's words for what it reads.
pub(super) fn step_words(step: &ReadStep) -> (&'static str, String) {
    match &step.state {
        ReadState::Running => ("Reading", step.what.clone()),
        ReadState::Done(_) => ("Read", step.what.clone()),
        ReadState::Failed { reason } => ("Could not read", format!("{}: {reason}", step.what)),
    }
}

/// A proposal's kind in words, for its card ("Helm rollback").
pub(super) fn kind_label(kind: &ProposalKind) -> &'static str {
    match kind {
        ProposalKind::DeletePod(_) => "Pod delete",
        ProposalKind::Scale { .. } => "Scale",
        ProposalKind::Restart(_) => "Restart",
        ProposalKind::Cordon(_) => "Cordon",
        ProposalKind::Uncordon(_) => "Uncordon",
        ProposalKind::Drain(_) => "Drain",
        ProposalKind::HelmRollback { .. } => "Helm rollback",
    }
}

/// Whether a source kind is a Secret's key names, which get the "values were not sent" line.
pub(super) fn is_secret_keys(kind: SourceKind) -> bool {
    match kind {
        SourceKind::SecretKeys => true,
        SourceKind::Pods
        | SourceKind::Workload
        | SourceKind::Node
        | SourceKind::Events
        | SourceKind::Logs
        | SourceKind::HelmRelease
        | SourceKind::HelmChanges
        | SourceKind::NetworkPolicies
        | SourceKind::Topology
        | SourceKind::Problems
        | SourceKind::ConfigKeys => false,
    }
}

/// How a failure notice is tinted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    /// Something failed (`.notice.bad`).
    Bad,
    /// Something is limited (`.notice.warn`).
    Warn,
}

/// What a button under a failure notice does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Remedy {
    /// "Open assistant settings".
    Settings,
    /// "Send again": the last question again.
    Again,
}

/// The notice for a turn that ended without an answer (never `Cancelled`: that is "Stopped").
pub(super) struct Failure {
    /// Its tint.
    pub(super) tone: Tone,
    /// Its bold title.
    pub(super) title: String,
    /// Its words.
    pub(super) body: String,
    /// The provider's own message, shown once in code type, when it gave one.
    pub(super) quote: Option<String>,
    /// Its buttons, in order.
    pub(super) remedies: &'static [Remedy],
}

fn seconds(span: Duration) -> String {
    format!("{} s", span.as_secs())
}

fn plain(tone: Tone, title: &str, body: String, remedies: &'static [Remedy]) -> Failure {
    Failure {
        tone,
        title: title.to_owned(),
        body,
        quote: None,
        remedies,
    }
}

fn rate_limited(host: &str, retry_after: Option<Duration>) -> Failure {
    let wait = retry_after.map_or_else(
        || "did not say how long to wait".to_owned(),
        |wait| format!("asked for a wait of {}", seconds(wait)),
    );
    plain(
        Tone::Warn,
        "The provider is rate limiting this key",
        format!(
            "{host} answered 429 and {wait}. Nothing is retried automatically. Send again when \
             you want to."
        ),
        &[Remedy::Again],
    )
}

fn provider_failed(host: &str, status: Option<u16>, message: &str) -> Failure {
    let what = status.map_or_else(
        || "failed without a status".to_owned(),
        |status| format!("answered {status}"),
    );
    let shown = if message.is_empty() {
        ""
    } else {
        "Its message is below, shown once and not logged. "
    };
    Failure {
        quote: (!message.is_empty()).then(|| message.to_owned()),
        ..plain(
            Tone::Bad,
            "The provider failed",
            format!("{host} {what}. {shown}Nothing is retried automatically."),
            &[Remedy::Settings, Remedy::Again],
        )
    }
}

/// The failure notice for `error` on the provider at `host` (the mock's error states).
pub(super) fn failure(error: &AssistantError, host: &str) -> Failure {
    match error {
        AssistantError::NoProvider => plain(
            Tone::Warn,
            "No model is set up",
            "Choose a model in Settings. Nothing was sent.".to_owned(),
            &[Remedy::Settings],
        ),
        AssistantError::KeyRejected { status } => plain(
            Tone::Bad,
            "The provider rejected the key",
            format!(
                "{host} answered {status}. The key is saved in the system keychain and was not \
                 changed. Replace it in Settings, or send again after the provider accepts it."
            ),
            &[Remedy::Settings, Remedy::Again],
        ),
        AssistantError::Unreachable { host, after } => plain(
            Tone::Bad,
            &format!("Could not reach {host}"),
            format!(
                "The connection failed after {}. Check your network and the endpoint in \
                 Settings. Everything else in the app works without the assistant.",
                seconds(*after)
            ),
            &[Remedy::Settings, Remedy::Again],
        ),
        AssistantError::RateLimited { retry_after } => rate_limited(host, *retry_after),
        AssistantError::ProviderFailed { status, message } => {
            provider_failed(host, *status, message)
        }
        AssistantError::CutOff => plain(
            Tone::Warn,
            "Cut off",
            "The reply stopped at the model's output limit and may be incomplete. Nothing after \
             the cut is shown, and nothing was proposed."
                .to_owned(),
            &[Remedy::Again],
        ),
        AssistantError::RoundLimit => plain(
            Tone::Warn,
            "Too many rounds",
            "The question needed more rounds of reading than are allowed, so it was stopped \
             without an answer. Ask a narrower question, for example about one pod."
                .to_owned(),
            &[Remedy::Again],
        ),
        AssistantError::Locked => plain(
            Tone::Warn,
            "The app is locked",
            "Nothing was sent. Unlock the app and ask again.".to_owned(),
            &[],
        ),
        AssistantError::WrongContext => plain(
            Tone::Warn,
            "Not on this context",
            "That conversation belongs to another context, so nothing was sent. Sending here \
             starts a new one."
                .to_owned(),
            &[Remedy::Again],
        ),
        AssistantError::Cancelled => plain(
            Tone::Warn,
            "Stopped",
            "Nothing was answered.".to_owned(),
            &[Remedy::Again],
        ),
    }
}
