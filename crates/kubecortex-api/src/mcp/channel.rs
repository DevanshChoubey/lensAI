//! The Claude Code channel push (Wave 35, design section 5): a sent issue becomes one
//! `notifications/claude/channel` event on the connection of a client the user turned push on for.
//!
//! Source: `https://code.claude.com/docs/en/channels-reference`, read 2026-12-09. The server
//! declares `capabilities.experimental['claude/channel'] = {}`; an event has `params.content` (the
//! body of the `<channel>` tag) and optional `params.meta` (string values; keys of letters,
//! digits and underscores only). Claude Code does not acknowledge events and drops them silently
//! when the session did not load the server as a channel, so nothing here says "delivered": the
//! outcome is what the app saw, a line written to the bridge's connection (rule A1).
//!
//! Only the masked handoff leaves (`sre::handoff::handoff_text`, Wave 32), only for an issue in
//! the outbox on an exposed context, only while the app is unlocked.

use super::state::{Deps, locked};
use crate::sre::handoff::handoff_text;
use kubecortex_core::sre::{ChannelPush, Issue, IssueId};
use kubecortex_core::{McpCallResult, McpClientId};
use serde_json::{Value, json};

/// The capability key under `experimental`.
pub(crate) const CAPABILITY: &str = "claude/channel";
/// The notification's method.
pub(crate) const METHOD: &str = "notifications/claude/channel";

/// What `initialize` adds to `instructions` when the channel capability is declared.
pub(crate) const INSTRUCTIONS: &str = " Events from this server arrive as <channel> tags: each is \
    one KubeCortex issue the user chose to send to you, with its id on the last line. They are \
    one way; there is no reply tool. Read the issue with kubecortex_issue and the cluster through \
    the other kubecortex tools; propose changes for the user to confirm.";

/// One push for a session to write.
#[derive(Debug, Clone)]
pub(crate) struct PushJob {
    pub(crate) id: IssueId,
}

/// The event for `issue`: the masked handoff and its id. The one meta entry is a fixed severity
/// word under an identifier key; ids and other names stay out of `meta`, which is not masked and
/// whose attribute escaping in Claude Code is not documented (pending).
pub(crate) fn notification(issue: &Issue) -> Value {
    let mut lines: Vec<String> = handoff_text(issue).lines().map(str::to_owned).collect();
    lines.push(String::new());
    lines.push(format!("Issue id: {}", issue.id.as_str()));
    let masked = crate::reads::mask_lines(&lines);
    json!({
        "jsonrpc": "2.0",
        "method": METHOD,
        "params": {
            "content": masked.lines.join("\n"),
            "meta": {"severity": issue.severity.label()},
        },
    })
}

/// The line to write for `job`, or the outcome that says why none is written. Checked again here,
/// at emit time: the user may have changed anything since the hand-over.
pub(crate) fn prepare(
    deps: &Deps,
    client: McpClientId,
    declared: bool,
    initialized: bool,
    id: &IssueId,
) -> Result<Value, ChannelPush> {
    if !initialized {
        return Err(ChannelPush::Failed {
            reason: "the session had not finished its handshake".to_owned(),
        });
    }
    if !deps.core.channel_push(client) || !declared {
        return Err(ChannelPush::Off {
            reason: "push is off for this client, or was turned on after the session started"
                .to_owned(),
        });
    }
    if deps.gate.is_locked() {
        return Err(ChannelPush::Withheld {
            reason: "the app is locked".to_owned(),
        });
    }
    let book = locked(&deps.core.issues);
    let Some(issue) = book.get(id) else {
        return Err(ChannelPush::Withheld {
            reason: "there is no such issue".to_owned(),
        });
    };
    if issue.sent.is_none() {
        return Err(ChannelPush::Withheld {
            reason: "the issue is not in the outbox".to_owned(),
        });
    }
    if !deps.core.is_exposed(&issue.context) {
        return Err(ChannelPush::Withheld {
            reason: "the issue's context is not exposed to MCP clients".to_owned(),
        });
    }
    Ok(notification(issue))
}

/// Records `outcome` on the issue and in the activity log.
pub(crate) fn record(deps: &Deps, client: McpClientId, id: &IssueId, outcome: &ChannelPush) {
    let _recorded = locked(&deps.core.issues).record_push(id, outcome.clone());
    let result = match outcome {
        ChannelPush::Written { .. } => McpCallResult::Answered,
        ChannelPush::Failed { .. } => McpCallResult::Failed,
        ChannelPush::Unsupported { reason }
        | ChannelPush::Withheld { reason }
        | ChannelPush::Off { reason } => McpCallResult::Refused {
            reason: reason.clone(),
        },
        ChannelPush::NoSession | ChannelPush::Queued => McpCallResult::Refused {
            reason: "nothing was written".to_owned(),
        },
    };
    deps.core.note(
        deps.clock.now(),
        client,
        METHOD,
        id.as_str().to_owned(),
        result,
    );
    (deps.repaint)();
}
