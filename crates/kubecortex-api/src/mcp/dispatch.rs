//! One `tools/call`, after the session has checked the lock, the budget, the tool's name and
//! that its context is exposed. Reads go through the assistant's reads or the backend reads a
//! screen makes; a proposal is only recorded (rules A4, A10).

use super::args::Args;
use super::propose;
use super::registry::{Entry, OPEN_PER_CLIENT};
use super::reply::{Reply, freshness_json};
use super::state::{Deps, locked};
use super::tools::{McpTool, ProposeTool};
use crate::reads::{ReadArgs, ReadOutput, ReadResult, ReadTool, UNSUPPORTED};
use kubecortex_core::{
    ContextId, LogsToModel, McpCallResult, McpClientId, McpProposal, McpProposalState,
    PRODUCTION_IS_PR_ONLY, ProposalId, PullRequestDraft,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Runs `tool` for `client`.
pub(crate) async fn call(
    deps: Arc<Deps>,
    client: McpClientId,
    tool: McpTool,
    arguments: Option<Value>,
) -> Reply {
    match tool {
        McpTool::Contexts => contexts(&deps, arguments.as_ref()),
        McpTool::Read(read) => assistant_read(&deps, read, arguments.as_ref()).await,
        McpTool::More(more) => crate::api::read_more(deps, more, arguments).await,
        McpTool::Propose(p) => record(&deps, client, p, arguments.as_ref()),
        McpTool::Status => status(&deps, client, arguments.as_ref()),
        McpTool::Issues => super::issues::list(&deps, arguments.as_ref()),
        McpTool::Issue => super::issues::one(&deps, client, arguments.as_ref()),
    }
}

fn contexts(deps: &Deps, arguments: Option<&Value>) -> Reply {
    if let Err(reason) = Args::new(arguments, &[]) {
        return Reply::refused(&reason);
    }
    let names: Vec<String> = locked(&deps.core.exposed)
        .iter()
        .map(|c| c.as_str().to_owned())
        .collect();
    Reply::plain(
        json!({"result": "value", "value": names}),
        McpCallResult::Answered,
    )
}

async fn assistant_read(deps: &Deps, tool: ReadTool, arguments: Option<&Value>) -> Reply {
    let args = match Args::new(arguments, &["context", "namespace", "name"]) {
        Ok(a) => a,
        Err(reason) => return Reply::refused(&reason),
    };
    let (context, namespace, name) = match (args.context(), args.namespace(), args.opt_str("name"))
    {
        (Ok(c), Ok(ns), Ok(n)) => (c, ns, n.map(str::to_owned)),
        (Err(r), _, _) | (_, Err(r), _) | (_, _, Err(r)) => return Reply::refused(&r),
    };
    if tool == ReadTool::PodLogs
        && deps.settings.settings().logs_for(context.as_str()) == LogsToModel::Off
    {
        // The same setting that keeps logs from the assistant keeps them from MCP clients.
        return Reply::refused("logs are not sent from this context (Settings, Assistant, Logs)");
    }
    let read = crate::reads::ReadSource::read(
        deps.reads.as_ref(),
        tool,
        ReadArgs { namespace, name },
        context,
    )
    .await;
    match read {
        Ok(output) => from_output(&output),
        Err(reason) => match reason.strip_prefix(UNSUPPORTED) {
            Some(rest) => Reply::unsupported(rest),
            None => Reply::failed(&reason),
        },
    }
}

/// A read's output as the envelope. Rows are the engine's lines; logs are masked lines; key
/// lists are names and sizes. There is no field a value could be in (rule D7).
fn from_output(out: &ReadOutput) -> Reply {
    let value = match &out.result {
        ReadResult::Rows { subject, lines } => json!({"subject": subject, "lines": lines}),
        ReadResult::Logs { subject, tail } => json!({
            "subject": subject,
            "container": tail.container,
            "lines": tail.lines().collect::<Vec<_>>(),
            "withheld": tail.withheld,
        }),
        ReadResult::SecretKeys(keys) | ReadResult::ConfigKeys(keys) => json!({
            "object": keys.object,
            "keys": keys
                .keys
                .iter()
                .map(|(name, bytes)| json!({"name": name, "bytes": bytes}))
                .collect::<Vec<_>>(),
        }),
    };
    let mut reply = Reply::shaped(value, out.freshness, out.scope.clone());
    if let Some(map) = reply.body.as_object_mut() {
        map.insert("label".to_owned(), json!(out.label));
        if let Some(revision) = out.revision {
            map.insert("revision".to_owned(), json!(revision));
        }
    }
    reply
}

/// Records a proposal and answers at once with its id. Nothing is prepared or run here: the
/// plan is made when the user opens it in the app, and it runs only when they confirm.
fn record(deps: &Deps, client: McpClientId, tool: ProposeTool, arguments: Option<&Value>) -> Reply {
    let draft = match propose::parse(tool, arguments) {
        Ok(d) => d,
        Err(reason) => return Reply::refused(&reason),
    };
    let client_name = deps.core.client_name(client).unwrap_or_default();
    let now = deps.clock.now();
    let epoch = deps.gate.epoch(draft.change.context());
    let title = draft.change.title();
    // A11, the same verdict the app's controls use: a kind not offered on production (a pod
    // delete has no Git source) or not draftable is refused now, with the same reason, so the
    // client never gets a draft the app cannot make.
    let protected = deps.gate.is_protected(draft.change.context());
    let kind = crate::production::ChangeKind::of_change(&draft.change);
    if let crate::production::ProductionVerdict::Unsupported { reason } =
        crate::production::verdict(protected, draft.change.context(), kind)
    {
        return Reply::refused(&reason);
    }
    // Production is changed only through a pull request (owner decision 2026-11-30): the
    // proposal is kept as a draft and never reaches review, confirm or the cluster.
    let state = if protected {
        McpProposalState::PullRequestDraft {
            draft: PullRequestDraft::of(draft.change.clone(), draft.why.clone()),
        }
    } else {
        McpProposalState::Pending
    };
    let drafted = !state.is_open();
    let id = {
        let mut registry = locked(&deps.core.registry);
        registry.refresh(now, |c| deps.gate.epoch(c));
        if registry.open_of(client) >= OPEN_PER_CLIENT {
            return Reply::refused(&format!(
                "you have {OPEN_PER_CLIENT} proposals waiting; wait for the user to answer them"
            ));
        }
        let id = ProposalId(deps.proposal_ids.fetch_add(1, Ordering::SeqCst));
        registry.insert(Entry {
            proposal: McpProposal {
                id,
                client,
                client_name,
                change: draft.change,
                title: title.clone(),
                why: draft.why,
                proposed_at: now,
                state,
            },
            epoch,
            seen_revision: draft.seen_revision,
        });
        id
    };
    (deps.repaint)();
    if drafted {
        return Reply::plain(
            json!({
                "result": "pull_request_draft",
                "proposal": id.0,
                "status": "pull_request_draft",
                "title": title,
                "note": PRODUCTION_IS_PR_ONLY,
            }),
            McpCallResult::Proposed { proposal: id },
        );
    }
    Reply::plain(
        json!({
            "result": "proposed",
            "proposal": id.0,
            "status": "pending",
            "title": title,
            "note": "Nothing has run. The user reviews this in the app; poll proposal_status.",
        }),
        McpCallResult::Proposed { proposal: id },
    )
}

fn status(deps: &Deps, client: McpClientId, arguments: Option<&Value>) -> Reply {
    let id = match Args::new(arguments, &["proposal"]).and_then(|a| a.u64("proposal")) {
        Ok(id) => ProposalId(id),
        Err(reason) => return Reply::refused(&reason),
    };
    let now = deps.clock.now();
    let mut registry = locked(&deps.core.registry);
    registry.refresh(now, |c| deps.gate.epoch(c));
    let Some(proposal) = registry.of_client(id, client) else {
        return Reply::refused("you made no proposal with that id");
    };
    let mut body = json!({
        "result": "status",
        "proposal": id.0,
        "status": proposal.state.label(),
        "title": proposal.title,
        "checked": freshness_json(kubecortex_core::Freshness::Snapshot { at: now }),
    });
    if let Some(map) = body.as_object_mut() {
        match &proposal.state {
            McpProposalState::Pending | McpProposalState::InReview => {}
            McpProposalState::Confirmed { outcome } => {
                map.insert("outcome".to_owned(), json!(outcome));
            }
            McpProposalState::Declined { reason } | McpProposalState::Expired { reason } => {
                map.insert("reason".to_owned(), json!(reason));
            }
            McpProposalState::PullRequestDraft { draft } => {
                map.insert("reason".to_owned(), json!(PRODUCTION_IS_PR_ONLY));
                map.insert("target".to_owned(), json!(draft.target));
            }
        }
    }
    Reply::plain(body, McpCallResult::Polled)
}

/// The context a call names, if its arguments hold one as text.
pub(crate) fn named_context(arguments: Option<&Value>) -> Option<ContextId> {
    arguments
        .and_then(|a| a.get("context"))
        .and_then(Value::as_str)
        .map(|c| ContextId(c.to_owned()))
}

/// What the activity log names as the target: context, namespace and name, each cut to the
/// characters a Kubernetes name may hold, so an argument cannot write free text into the log.
pub(crate) fn target_of(arguments: Option<&Value>) -> String {
    let part = |key: &str| {
        arguments
            .and_then(|a| a.get(key))
            .and_then(Value::as_str)
            .map(|s| {
                s.chars()
                    .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
                    .take(253)
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty())
    };
    [part("context"), part("namespace"), part("name")]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("/")
}
