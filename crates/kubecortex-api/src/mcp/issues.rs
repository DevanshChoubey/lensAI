//! The SRE agent's MCP surface (design section 5): tools `kubecortex_issues` and
//! `kubecortex_issue`, prompts `issue` and `issues`, and resources. Read only: nothing here
//! changes a cluster, and the only write is the pickup mark on a sent issue (so the app can say
//! "picked up by `client` at `time`"). Only issues on contexts the user exposed are visible, and
//! an issue on another context answers exactly like one that does not exist. Everything an issue
//! holds was masked where it entered (`sre::detect`) and is masked again at `sre::handoff`.

use super::args::Args;
use super::reply::Reply;
use super::state::{Deps, locked};
use crate::sre::handoff::{handoff_text, issue_json, summary_json, visible_issues};
use kubecortex_core::sre::IssueId;
use kubecortex_core::{McpCallResult, McpClientId};
use serde_json::{Value, json};
use std::fmt::Write as _;

/// What an empty or short list does not mean (rule A1).
const COVERAGE_NOTE: &str = "These are the issues the SRE agent found while it ran on the \
contexts the user chose; an empty list does not mean a cluster is healthy.";

/// The URI of the list resource.
pub(crate) const LIST_URI: &str = "kubecortex://issues";
const ISSUE_URI: &str = "kubecortex://issue/";

const NOT_FOUND: &str = "there is no such issue";

pub(crate) fn encode(id: &str) -> String {
    let mut out = String::new();
    for b in id.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _written = write!(out, "%{b:02X}");
        }
    }
    out
}

pub(crate) fn decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hi = char::from(bytes.next()?).to_digit(16)?;
            let lo = char::from(bytes.next()?).to_digit(16)?;
            out.push(u8::try_from(hi * 16 + lo).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

fn pick_up(deps: &Deps, client: McpClientId, id: &IssueId) {
    let name = deps.core.client_name(client).unwrap_or_default();
    let recorded = locked(&deps.core.issues)
        .picked_up(id, &name, deps.clock.now())
        .is_ok();
    if recorded {
        (deps.repaint)();
    }
}

/// The issue `id` if it exists and its context is exposed; the same `None` otherwise.
fn visible(deps: &Deps, id: &str) -> Option<kubecortex_core::sre::Issue> {
    let book = locked(&deps.core.issues);
    let exposed = |c: &kubecortex_core::ContextId| deps.core.is_exposed(c);
    visible_issues(&book, &exposed)
        .into_iter()
        .find(|i| i.id.as_str() == id)
        .cloned()
        .or_else(|| {
            // Open-or-sent only is the list; a read by id also serves other states of an
            // exposed context (a snoozed or cleared issue the user asks about).
            book.get(&IssueId(id.to_owned()))
                .filter(|i| exposed(&i.context))
                .cloned()
        })
}

/// `kubecortex_issues`.
pub(crate) fn list(deps: &Deps, arguments: Option<&Value>) -> Reply {
    if let Err(reason) = Args::new(arguments, &[]) {
        return Reply::refused(&reason);
    }
    Reply::plain(list_body(deps), McpCallResult::Answered)
}

fn list_body(deps: &Deps) -> Value {
    let book = locked(&deps.core.issues);
    let exposed = |c: &kubecortex_core::ContextId| deps.core.is_exposed(c);
    let items: Vec<Value> = visible_issues(&book, &exposed)
        .into_iter()
        .map(summary_json)
        .collect();
    json!({"result": "value", "value": items, "coverage": COVERAGE_NOTE})
}

/// `kubecortex_issue(id)`.
pub(crate) fn one(deps: &Deps, client: McpClientId, arguments: Option<&Value>) -> Reply {
    let args = match Args::new(arguments, &["id"]) {
        Ok(a) => a,
        Err(reason) => return Reply::refused(&reason),
    };
    let id = match args.str("id") {
        Ok(id) => id.to_owned(),
        Err(reason) => return Reply::refused(&reason),
    };
    let Some(issue) = visible(deps, &id) else {
        return Reply::refused(NOT_FOUND);
    };
    pick_up(deps, client, &issue.id);
    let fresh = locked(&deps.core.issues)
        .get(&issue.id)
        .cloned()
        .unwrap_or(issue);
    Reply::plain(
        json!({"result": "value", "value": issue_json(&fresh)}),
        McpCallResult::Answered,
    )
}

fn text_of<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// `prompts/list`.
pub(crate) fn prompts_list() -> Value {
    json!({"prompts": [
        {
            "name": "issue",
            "description": "One KubeCortex issue, written for you to work on. The cluster is read \
                            through the kubecortex tools; changes are proposed for the user to confirm.",
            "arguments": [{"name": "id", "description": "The issue id from kubecortex_issues", "required": true}],
        },
        {
            "name": "issues",
            "description": "The KubeCortex issues waiting for you, then the open ones.",
            "arguments": [],
        },
    ]})
}

/// `prompts/get`: the result, or a JSON-RPC (code, message).
pub(crate) fn prompt_get(
    deps: &Deps,
    client: McpClientId,
    params: Option<&Value>,
) -> Result<Value, (i64, String)> {
    let name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let bad = |m: &str| (super::jsonrpc::INVALID_PARAMS, m.to_owned());
    let message = |text: String, description: &str| {
        json!({
            "description": description,
            "messages": [{"role": "user", "content": {"type": "text", "text": text}}],
        })
    };
    match name {
        "issue" => {
            let id = params
                .and_then(|p| p.get("arguments"))
                .and_then(|a| a.get("id"))
                .and_then(Value::as_str)
                .ok_or_else(|| bad("id is required"))?;
            let issue = visible(deps, id).ok_or_else(|| bad(NOT_FOUND))?;
            pick_up(deps, client, &issue.id);
            let fresh = locked(&deps.core.issues)
                .get(&issue.id)
                .cloned()
                .unwrap_or(issue);
            Ok(message(handoff_text(&fresh), &fresh.title))
        }
        "issues" => {
            let body = list_body(deps);
            let mut lines = vec!["KubeCortex issues:".to_owned()];
            for item in body
                .get("value")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                lines.push(format!(
                    "- [{}] {} ({}, {}) id: {}",
                    text_of(item, "state"),
                    text_of(item, "title"),
                    text_of(item, "severity"),
                    text_of(item, "context"),
                    text_of(item, "id"),
                ));
            }
            lines.push(COVERAGE_NOTE.to_owned());
            Ok(message(lines.join("\n"), "KubeCortex issues"))
        }
        _ => Err(bad("there is no prompt with that name")),
    }
}

/// `resources/list`.
pub(crate) fn resources_list(deps: &Deps) -> Value {
    let mut items = vec![json!({
        "uri": LIST_URI,
        "name": "KubeCortex issues",
        "description": "The issues the SRE agent found",
        "mimeType": "application/json",
    })];
    let book = locked(&deps.core.issues);
    let exposed = |c: &kubecortex_core::ContextId| deps.core.is_exposed(c);
    for issue in visible_issues(&book, &exposed) {
        items.push(json!({
            "uri": format!("{ISSUE_URI}{}", encode(issue.id.as_str())),
            "name": issue.title,
            "mimeType": "text/plain",
        }));
    }
    json!({"resources": items})
}

/// `resources/templates/list`.
pub(crate) fn resource_templates() -> Value {
    json!({"resourceTemplates": [{
        "uriTemplate": format!("{ISSUE_URI}{{id}}"),
        "name": "KubeCortex issue",
        "description": "One issue's handoff text; the id is percent-encoded",
        "mimeType": "text/plain",
    }]})
}

/// `resources/read`.
pub(crate) fn resource_read(
    deps: &Deps,
    client: McpClientId,
    params: Option<&Value>,
) -> Result<Value, (i64, String)> {
    let bad = |m: &str| (super::jsonrpc::INVALID_PARAMS, m.to_owned());
    let uri = params
        .and_then(|p| p.get("uri"))
        .and_then(Value::as_str)
        .ok_or_else(|| bad("uri is required"))?;
    if uri == LIST_URI {
        let text = list_body(deps).to_string();
        return Ok(
            json!({"contents": [{"uri": uri, "mimeType": "application/json", "text": text}]}),
        );
    }
    let id = uri
        .strip_prefix(ISSUE_URI)
        .and_then(decode)
        .ok_or_else(|| bad("there is no resource with that uri"))?;
    let issue = visible(deps, &id).ok_or_else(|| bad("there is no resource with that uri"))?;
    pick_up(deps, client, &issue.id);
    let fresh = locked(&deps.core.issues)
        .get(&issue.id)
        .cloned()
        .unwrap_or(issue);
    Ok(json!({"contents": [{"uri": uri, "mimeType": "text/plain", "text": handoff_text(&fresh)}]}))
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    /// derived: percent-encoding round trip for ids that hold `|`, spaces, `/` and non-ASCII;
    /// the encoded form holds only unreserved characters and `%`.
    #[test]
    fn ids_round_trip_through_a_uri() {
        for id in [
            "staging-eu|owner|Pod payments/api-1",
            "kind-dev|node|nöde",
            "a",
        ] {
            let enc = encode(id);
            assert!(
                enc.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.~%".contains(c)),
                "{enc}"
            );
            assert_eq!(decode(&enc).as_deref(), Some(id));
        }
        assert_eq!(decode("%zz"), None);
        assert_eq!(decode("%4"), None);
    }
}
