//! What a tool call returns, as one JSON envelope inside the MCP text content: the Api's own
//! value with its freshness and scope, `unsupported` with the reason, or an error or refusal
//! (rule A1). A value is never invented to fill an envelope; a result over the size budget is
//! cut by list items and marked partial, never silently.

use super::limits::RESULT_BYTES_CAP;
use crate::assistant::{failure, free_text};
use kubecortex_core::{Clock, Freshness, McpCallResult, QueryResult, ResultScope, Snapshot};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

/// A tool's answer before it is written as MCP content.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Reply {
    pub(crate) body: Value,
    /// MCP `isError`: true for a failure or refusal, false for a value or `unsupported`.
    pub(crate) is_error: bool,
    /// What the activity log records.
    pub(crate) result: McpCallResult,
}

impl Reply {
    /// The read is not supported; the reason is the backend's, masked and cut.
    pub(crate) fn unsupported(reason: &str) -> Self {
        Self {
            body: json!({"result": "unsupported", "reason": free_text(reason)}),
            is_error: false,
            result: McpCallResult::Unsupported,
        }
    }

    /// The read or proposal failed.
    pub(crate) fn failed(reason: &str) -> Self {
        Self {
            body: json!({"result": "error", "reason": reason}),
            is_error: true,
            result: McpCallResult::Failed,
        }
    }

    /// Refused before anything ran.
    pub(crate) fn refused(reason: &str) -> Self {
        Self {
            body: json!({"result": "refused", "reason": reason}),
            is_error: true,
            result: McpCallResult::Refused {
                reason: reason.to_owned(),
            },
        }
    }

    /// A value the engine made (not from a cluster read): proposals, status, contexts.
    pub(crate) fn plain(body: Value, result: McpCallResult) -> Self {
        Self {
            body,
            is_error: false,
            result,
        }
    }

    /// A snapshot as the envelope, cut to the size budget.
    pub(crate) fn value<T: Serialize>(snapshot: &Snapshot<T>) -> Self {
        let Ok(value) = serde_json::to_value(&snapshot.value) else {
            return Self::failed("the result could not be written as JSON");
        };
        Self::shaped(value, snapshot.freshness, snapshot.scope.clone())
    }

    /// A value with its freshness and scope, cut to the size budget.
    pub(crate) fn shaped(value: Value, freshness: Freshness, scope: ResultScope) -> Self {
        let (value, scope) = cap(value, scope);
        Self {
            body: json!({
                "result": "value",
                "freshness": freshness_json(freshness),
                "scope": scope_json(&scope),
                "value": value,
            }),
            is_error: false,
            result: McpCallResult::Answered,
        }
    }

    /// A one-shot read's result, stamped as a snapshot taken now (rule A2).
    pub(crate) fn from_query<T: Serialize>(result: QueryResult<T>, clock: &dyn Clock) -> Self {
        match result {
            QueryResult::Value(mut snapshot) => {
                snapshot.freshness = Freshness::Snapshot { at: clock.now() };
                Self::value(&snapshot)
            }
            QueryResult::Unsupported { reason } => Self::unsupported(&reason),
            QueryResult::Error(error) => Self::failed(&failure(&error)),
        }
    }

    /// A watch's first list: live becomes a snapshot taken now (the watch is dropped), stale
    /// stays stale.
    pub(crate) fn from_list<T: Serialize>(
        result: Result<QueryResult<Vec<T>>, String>,
        clock: &dyn Clock,
    ) -> Self {
        match result {
            Ok(QueryResult::Value(mut snapshot)) => {
                if snapshot.freshness == Freshness::Live {
                    snapshot.freshness = Freshness::Snapshot { at: clock.now() };
                }
                Self::value(&snapshot)
            }
            Ok(QueryResult::Unsupported { reason }) => Self::unsupported(&reason),
            Ok(QueryResult::Error(error)) => Self::failed(&failure(&error)),
            Err(reason) => Self::failed(&reason),
        }
    }

    /// The MCP `tools/call` result (MCP 2025-03-26, "Tool Result": `content` of `text` items
    /// and `isError`).
    pub(crate) fn to_call_result(&self) -> Value {
        json!({
            "content": [{"type": "text", "text": self.body.to_string()}],
            "isError": self.is_error,
        })
    }
}

fn millis(at: SystemTime) -> u128 {
    at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// Freshness as `{"live"}`, `{"stale", "since_ms"}` or `{"snapshot", "at_ms"}`.
pub(crate) fn freshness_json(freshness: Freshness) -> Value {
    match freshness {
        Freshness::Live => json!({"kind": "live"}),
        Freshness::Stale { since } => json!({"kind": "stale", "since_ms": millis(since)}),
        Freshness::Snapshot { at } => json!({"kind": "snapshot", "at_ms": millis(at)}),
    }
}

fn scope_json(scope: &ResultScope) -> Value {
    match scope {
        ResultScope::Complete => json!({"kind": "complete"}),
        ResultScope::Partial { missing } => json!({"kind": "partial", "missing": missing}),
        // Several namespaces are never asked for over MCP; said like any other partial list.
        ResultScope::Namespaces { .. } => match scope.missing() {
            Some(missing) => json!({"kind": "partial", "missing": missing}),
            None => json!({"kind": "complete"}),
        },
    }
}

fn size(value: &Value) -> usize {
    value.to_string().len()
}

/// Cuts a value over [`RESULT_BYTES_CAP`]: a list keeps its first items, another value is
/// replaced by a note. Either way the scope becomes partial and says what was left out.
fn cap(value: Value, scope: ResultScope) -> (Value, ResultScope) {
    if size(&value) <= RESULT_BYTES_CAP {
        return (value, scope);
    }
    let mut missing = scope.missing().unwrap_or_default();
    let Value::Array(items) = value else {
        missing.push(format!(
            "the whole value: it is over the {RESULT_BYTES_CAP}-byte budget of one call"
        ));
        missing.sort();
        return (Value::Null, ResultScope::Partial { missing });
    };
    let total = items.len();
    let mut kept = Vec::new();
    let mut used = 2usize;
    for item in items {
        let next = size(&item).saturating_add(1);
        if used.saturating_add(next) > RESULT_BYTES_CAP {
            break;
        }
        used = used.saturating_add(next);
        kept.push(item);
    }
    missing.push(format!(
        "{} of {total} items: over the {RESULT_BYTES_CAP}-byte budget of one call",
        total.saturating_sub(kept.len())
    ));
    missing.sort();
    (Value::Array(kept), ResultScope::Partial { missing })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unsupported_read_stays_unsupported_and_is_not_an_error() {
        // derived: rule A1 (Unsupported is never turned into a value or an empty list) and MCP
        // 2025-03-26 "Error Handling" (a tool's own failure is a result with isError, not a
        // JSON-RPC error). pending: the MCP wording is recalled, cross-checked with kubecortex-capability-mcp.
        let r = Reply::from_query::<Vec<u8>>(
            QueryResult::Unsupported {
                reason: "metrics-server is not installed".to_owned(),
            },
            &kubecortex_core::SystemClock,
        );
        assert_eq!(r.body["result"], "unsupported");
        assert!(!r.is_error);
        assert_eq!(r.result, McpCallResult::Unsupported);
        let call = r.to_call_result();
        assert_eq!(call["isError"], false);
        assert_eq!(call["content"][0]["type"], "text");
    }

    #[test]
    fn a_list_over_budget_is_cut_and_marked_partial() {
        // derived: rule A1 (a cut list says it is partial) and RESULT_BYTES_CAP of this design.
        let big: Vec<Value> = (0..2000)
            .map(|i| json!({"name": format!("pod-{i:0>60}")}))
            .collect();
        let (kept, scope) = cap(Value::Array(big), ResultScope::Complete);
        assert!(size(&kept) <= RESULT_BYTES_CAP);
        let ResultScope::Partial { missing } = scope else {
            panic!("a cut list must be partial");
        };
        assert!(missing.iter().any(|m| m.contains("of 2000 items")));
    }
}
