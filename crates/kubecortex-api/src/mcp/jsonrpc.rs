//! JSON-RPC 2.0 framing for the MCP server (<https://www.jsonrpc.org/specification>, the 2010
//! specification as revised 2013-01-04): one message per line, requests, notifications, batches
//! and the standard error codes. No transport here and no MCP method: only the envelope.

use serde_json::{Map, Value, json};

/// Invalid JSON was received (spec section 5.1).
pub(crate) const PARSE_ERROR: i64 = -32700;
/// The JSON sent is not a valid Request object (5.1).
pub(crate) const INVALID_REQUEST: i64 = -32600;
/// The method does not exist (5.1).
pub(crate) const METHOD_NOT_FOUND: i64 = -32601;
/// Invalid method parameters (5.1).
pub(crate) const INVALID_PARAMS: i64 = -32602;
/// Internal JSON-RPC error (5.1): a call's task panicked.
pub(crate) const INTERNAL_ERROR: i64 = -32603;
/// Server error, implementation defined (5.1 reserves -32000 to -32099): over the call budget.
pub(crate) const RATE_LIMITED: i64 = -32000;
/// Server error: a request other than `initialize` or `ping` before `initialize`.
pub(crate) const NOT_INITIALIZED: i64 = -32002;
/// Server error: the user ended the connection with a reason (a revoked token), sent with a
/// null id just before it closes.
pub(crate) const DISCONNECTED: i64 = -32003;

/// One valid call.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Call {
    /// A request: it has an `id` and gets exactly one response.
    Request {
        /// The id, echoed in the response (a string, a number or null; spec section 4).
        id: Value,
        /// The method.
        method: String,
        /// The params, when given (an object or an array; 4.2).
        params: Option<Value>,
    },
    /// A notification: no `id`, never answered, not even with an error (4.1).
    Notification {
        /// The method.
        method: String,
        /// The params, when given.
        params: Option<Value>,
    },
}

/// One element of a message: a valid call, or the error response for an invalid one.
pub(crate) type Element = Result<Call, Value>;

/// A message as received.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Message {
    /// One call.
    Single(Element),
    /// A batch: an array of calls, answered with an array (spec section 6).
    Batch(Vec<Element>),
    /// The whole message is answered with one error: not JSON, or an empty array.
    Invalid(Value),
}

/// A success response (spec section 5).
pub(crate) fn ok(id: &Value, result: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// An error response (spec section 5.1). `id` is null when it could not be read.
pub(crate) fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Reads one line.
pub(crate) fn parse(line: &str) -> Message {
    let value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => return Message::Invalid(error(&Value::Null, PARSE_ERROR, "Parse error")),
    };
    match value {
        Value::Array(items) if items.is_empty() => {
            Message::Invalid(error(&Value::Null, INVALID_REQUEST, "Invalid Request"))
        }
        Value::Array(items) => Message::Batch(items.into_iter().map(element).collect()),
        other @ (Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::String(_)
        | Value::Object(_)) => Message::Single(element(other)),
    }
}

/// Whether `id` is a value the spec allows for an id: a string, a number or null (4).
fn valid_id(id: &Value) -> bool {
    match id {
        Value::String(_) | Value::Number(_) | Value::Null => true,
        Value::Bool(_) | Value::Array(_) | Value::Object(_) => false,
    }
}

fn element(value: Value) -> Element {
    let Value::Object(map) = value else {
        return Err(error(&Value::Null, INVALID_REQUEST, "Invalid Request"));
    };
    call_of(map)
}

fn call_of(mut map: Map<String, Value>) -> Element {
    let id = map.remove("id");
    // The id is echoed when it is one the spec allows; otherwise it could not be read (5).
    let echo = id.clone().filter(valid_id).unwrap_or(Value::Null);
    let invalid = || Err(error(&echo, INVALID_REQUEST, "Invalid Request"));
    if map.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return invalid();
    }
    let Some(Value::String(method)) = map.remove("method") else {
        return invalid();
    };
    let params = map.remove("params");
    if params
        .as_ref()
        .is_some_and(|p| !matches!(p, Value::Object(_) | Value::Array(_)))
    {
        return invalid();
    }
    match id {
        None => Ok(Call::Notification { method, params }),
        Some(id) if valid_id(&id) => Ok(Call::Request { id, method, params }),
        Some(_) => invalid(),
    }
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the JSON-RPC 2.0 specification, sections 4 to 7 and its
    //! examples (jsonrpc.org/specification, recalled without network on 2026-11-30; the examples
    //! below are the spec's own).
    use super::*;

    fn code(v: &Value) -> i64 {
        v["error"]["code"].as_i64().unwrap()
    }

    #[test]
    fn a_request_and_a_notification_are_told_apart_by_the_id_member() {
        // derived: spec 4 and 4.1, examples "rpc call with positional parameters" and "a
        // Notification".
        let request =
            parse(r#"{"jsonrpc": "2.0", "method": "subtract", "params": [42, 23], "id": 1}"#);
        assert_eq!(
            request,
            Message::Single(Ok(Call::Request {
                id: json!(1),
                method: "subtract".into(),
                params: Some(json!([42, 23])),
            }))
        );
        let note = parse(r#"{"jsonrpc": "2.0", "method": "update", "params": [1,2,3,4,5]}"#);
        assert!(matches!(
            note,
            Message::Single(Ok(Call::Notification { .. }))
        ));
        // A null id is a request, not a notification (4: "Null" is allowed, though discouraged).
        let null_id = parse(r#"{"jsonrpc": "2.0", "method": "ping", "id": null}"#);
        assert!(matches!(null_id, Message::Single(Ok(Call::Request { .. }))));
    }

    #[test]
    fn invalid_json_is_a_parse_error_with_a_null_id() {
        // derived: spec 7, example "rpc call with invalid JSON": -32700, id null.
        let Message::Invalid(reply) =
            parse(r#"{"jsonrpc": "2.0", "method": "foobar, "params": "bar", "baz]"#)
        else {
            panic!("not invalid")
        };
        assert_eq!(code(&reply), -32700);
        assert_eq!(reply["id"], Value::Null);
        assert_eq!(reply["jsonrpc"], "2.0");
    }

    #[test]
    fn a_wrong_request_object_is_invalid_request() {
        // derived: spec 7, example "rpc call with invalid Request object" (method is a number,
        // params a string): -32600, id null. Also: jsonrpc must be exactly "2.0" (4).
        let Message::Single(Err(reply)) =
            parse(r#"{"jsonrpc": "2.0", "method": 1, "params": "bar"}"#)
        else {
            panic!("not an invalid element")
        };
        assert_eq!(code(&reply), -32600);
        assert_eq!(reply["id"], Value::Null);
        let Message::Single(Err(old)) = parse(r#"{"jsonrpc": "1.0", "method": "ping", "id": 7}"#)
        else {
            panic!("1.0 accepted")
        };
        assert_eq!(code(&old), -32600);
        assert_eq!(old["id"], json!(7));
        let Message::Single(Err(bad_id)) =
            parse(r#"{"jsonrpc": "2.0", "method": "ping", "id": {}}"#)
        else {
            panic!("an object id accepted")
        };
        assert_eq!(bad_id["id"], Value::Null);
    }

    #[test]
    fn batches_follow_section_six() {
        // derived: spec 7, examples "rpc call with an empty Array" (one -32600 response),
        // "rpc call with an invalid Batch" ([1] gives an array of one -32600) and "rpc call
        // Batch" (mixed valid calls and notifications).
        let Message::Invalid(empty) = parse("[]") else {
            panic!("empty batch accepted")
        };
        assert_eq!(code(&empty), -32600);
        let Message::Batch(one) = parse("[1]") else {
            panic!("not a batch")
        };
        assert_eq!(one.len(), 1);
        assert!(matches!(&one[0], Err(e) if code(e) == -32600));
        let Message::Batch(mixed) = parse(
            r#"[{"jsonrpc": "2.0", "method": "sum", "params": [1,2,4], "id": "1"},
                {"jsonrpc": "2.0", "method": "notify_hello", "params": [7]},
                {"foo": "boo"}]"#,
        ) else {
            panic!("not a batch")
        };
        assert!(matches!(&mixed[0], Ok(Call::Request { id, .. }) if id == "1"));
        assert!(matches!(&mixed[1], Ok(Call::Notification { .. })));
        assert!(mixed[2].is_err());
    }

    #[test]
    fn params_must_be_structured() {
        // derived: spec 4.2: params, when present, is an Array or an Object.
        let Message::Single(Err(reply)) =
            parse(r#"{"jsonrpc": "2.0", "method": "x", "params": 3, "id": 2}"#)
        else {
            panic!("scalar params accepted")
        };
        assert_eq!(code(&reply), -32600);
    }

    #[test]
    fn responses_have_the_spec_shape() {
        // derived: spec 5: jsonrpc, id, and exactly one of result or error {code, message}.
        let good = ok(&json!(1), &json!(19));
        assert_eq!(good, json!({"jsonrpc": "2.0", "result": 19, "id": 1}));
        let bad = error(&json!("1"), METHOD_NOT_FOUND, "Method not found");
        assert_eq!(
            bad,
            json!({"jsonrpc": "2.0", "error": {"code": -32601, "message": "Method not found"}, "id": "1"})
        );
        assert_eq!(INVALID_PARAMS, -32602);
        assert_eq!(INTERNAL_ERROR, -32603);
        // The server errors sit in the range the spec reserves for implementations.
        for c in [RATE_LIMITED, NOT_INITIALIZED, DISCONNECTED] {
            assert!((-32099..=-32000).contains(&c));
        }
    }
}
