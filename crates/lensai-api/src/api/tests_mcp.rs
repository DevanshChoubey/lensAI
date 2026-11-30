//! The MCP server through `Api` over the fixture backend, over an in-memory pipe in place of the
//! socket. Expected values are derived from the JSON-RPC 2.0 specification, from this design's
//! rules (A4, A10, D7) and from the owner decisions of 2026-11-30 (P6, P7 built; production is
//! changed only through a pull request). The MCP-specific shapes (`initialize`, `tools/list`,
//! the `content` envelope) are recalled from MCP 2025-03-26 without network and are `pending` a
//! re-read. Fictional data only (the demo fixture's contexts).
#![cfg(feature = "fixtures")]

use super::Api;
use super::mcp::McpReview;
use super::test_support::{Spy, api_over_fixture};
use super::test_support_free::{api_over, wait_ticket};
use crate::{AI_CLI_NOT_ON_PRODUCTION, AiCliError, AiCliRequest, Confirmation, FixtureBackend};
use lensai_core::{
    AiCliTool, ContextId, McpCallResult, McpIndicator, McpOutcome, McpProposalState,
    PRODUCTION_IS_PR_ONLY, ProposalId, TermSize,
};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::sync::Arc;
#[cfg(unix)]
use std::sync::Mutex;
#[cfg(unix)]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

const TOKEN: &str = "mcp-test-token-5e1f0a";
const POD: &str = "payments-gateway-66b4d7c8f-lm5sd";

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

/// A client on the other end of the pipe, driven from its own runtime.
struct Pipe {
    rt: tokio::runtime::Runtime,
    read: BufReader<ReadHalf<DuplexStream>>,
    write: WriteHalf<DuplexStream>,
}

impl Pipe {
    fn open(api: &Api, token: &str) -> Self {
        let (ours, theirs) = tokio::io::duplex(1 << 20);
        api.mcp_session_over(theirs);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (read, write) = tokio::io::split(ours);
        let mut pipe = Self {
            rt,
            read: BufReader::new(read),
            write,
        };
        pipe.line(&json!({"lens_mcp_hello": 1, "token": token}).to_string());
        pipe
    }

    fn line(&mut self, text: &str) {
        let mut t = text.to_owned();
        t.push('\n');
        self.rt
            .block_on(self.write.write_all(t.as_bytes()))
            .unwrap();
    }

    /// The next message, or `None` at end of stream or after 3 seconds.
    fn recv(&mut self) -> Option<Value> {
        let read = &mut self.read;
        self.rt.block_on(async {
            let mut buf = String::new();
            match tokio::time::timeout(Duration::from_secs(3), read.read_line(&mut buf)).await {
                Ok(Ok(n)) if n > 0 => Some(serde_json::from_str(&buf).unwrap()),
                Ok(Ok(_) | Err(_)) | Err(_) => None,
            }
        })
    }

    fn request(&mut self, id: u64, method: &str, params: &Value) -> Value {
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.line(&msg.to_string());
        self.recv().expect("a response")
    }

    fn initialized(api: &Api) -> Self {
        let mut pipe = Self::open(api, TOKEN);
        let init = pipe.request(1, "initialize", &json!({"protocolVersion": "2025-03-26"}));
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26", "{init}");
        pipe.line(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());
        pipe
    }

    /// Calls a tool; the envelope inside its text content, and `isError`.
    fn tool(&mut self, id: u64, name: &str, arguments: &Value) -> (Value, bool) {
        let r = self.request(
            id,
            "tools/call",
            &json!({"name": name, "arguments": arguments}),
        );
        let result = &r["result"];
        let text = result["content"][0]["text"].as_str().expect("text content");
        (
            serde_json::from_str(text).unwrap(),
            result["isError"].as_bool().unwrap(),
        )
    }
}

fn api_with_client() -> (Api, Arc<Spy>) {
    let (api, spy) = api_over_fixture(FixtureBackend::demo_dropping_after(Duration::from_secs(
        3600,
    )));
    let _client = api.mcp_add_client_with("editor", TOKEN);
    (api, spy)
}

fn delete_pod(pipe: &mut Pipe, id: u64) -> Value {
    let (made, is_error) = pipe.tool(
        id,
        "propose_delete_pod",
        &json!({"context": "staging-eu", "namespace": "payments", "name": POD, "why": "stuck"}),
    );
    assert!(!is_error, "{made}");
    made
}

#[test]
fn a_wrong_token_gets_one_error_and_the_connection_closes() {
    // derived: JSON-RPC 2.0 section 5.1 (an error answering no readable id has id null) and
    // this design's hello (docs/plans/ai-tools.md).
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::open(&api, "not-the-token");
    let refused = pipe.recv().unwrap();
    assert_eq!(refused["id"], Value::Null);
    assert_eq!(refused["error"]["code"], -32600);
    assert!(pipe.recv().is_none(), "the connection must close");
}

#[test]
fn initialize_negotiates_the_version_and_calls_wait_for_it() {
    // pending (MCP 2025-03-26 "Lifecycle", recalled): the server answers the requested version
    // when it speaks it, else its own; only ping is answered before initialize.
    // derived: JSON-RPC 2.0 sections 4.1 (no response to a notification), 5.1 (-32601), 6
    // (a batch is answered with an array, notifications left out).
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::open(&api, TOKEN);
    assert_eq!(pipe.request(1, "ping", &json!({}))["result"], json!({}));
    assert_eq!(
        pipe.request(2, "tools/list", &json!({}))["error"]["code"],
        -32002
    );
    let old = pipe.request(3, "initialize", &json!({"protocolVersion": "2024-11-05"}));
    assert_eq!(old["result"]["protocolVersion"], "2024-11-05");
    let other = pipe.request(4, "initialize", &json!({"protocolVersion": "1999-01-01"}));
    assert_eq!(other["result"]["protocolVersion"], "2025-03-26");
    pipe.line(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());
    assert_eq!(
        pipe.request(5, "no/such", &json!({}))["error"]["code"],
        -32601
    );
    let unknown = pipe.request(6, "tools/call", &json!({"name": "exec_in_pod"}));
    assert_eq!(unknown["error"]["code"], -32602);
    let batch = json!([
        {"jsonrpc": "2.0", "id": 7, "method": "ping"},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
    ]);
    pipe.line(&batch.to_string());
    let answer = pipe.recv().unwrap();
    assert_eq!(answer.as_array().map(Vec::len), Some(1), "{answer}");
    assert_eq!(answer[0]["id"], 7);
    let list = pipe.request(8, "tools/list", &json!({}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"read_pods") && names.contains(&"propose_scale"));
    assert!(
        !names
            .iter()
            .any(|n| n.contains("reveal") || n.contains("exec"))
    );
}

#[test]
fn a_context_the_user_did_not_expose_is_refused() {
    // derived: decision P6 as built: no context is exposed by default, and a call for one that
    // is not is refused before anything is read.
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::initialized(&api);
    let (body, is_error) = pipe.tool(2, "read_pods", &json!({"context": "staging-eu"}));
    assert!(is_error);
    assert_eq!(body["result"], "refused");
    api.mcp_set_exposed(&staging(), true);
    let (other, other_error) = pipe.tool(3, "read_pods", &json!({"context": "prod-payments"}));
    assert!(other_error);
    assert_eq!(other["result"], "refused");
    let args = json!({"context": "staging-eu", "namespace": "payments"});
    let (ok, ok_error) = pipe.tool(4, "read_pods", &args);
    assert!(!ok_error, "{ok}");
    assert_eq!(ok["result"], "value");
    let log = api.mcp_activity();
    assert!(
        log.iter()
            .any(|l| matches!(l.result, McpCallResult::Refused { .. }))
    );
    assert!(
        log.iter()
            .any(|l| matches!(l.result, McpCallResult::Answered))
    );
}

#[test]
fn a_proposal_writes_nothing_until_the_user_confirms_in_the_app() {
    // derived: rules A4 and A10: the call returns a proposal id at once; review prepares; only
    // the user's confirm runs it, once.
    let (api, spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    let mut pipe = Pipe::initialized(&api);
    let made = delete_pod(&mut pipe, 2);
    assert_eq!(made["status"], "pending");
    let id = ProposalId(made["proposal"].as_u64().unwrap());
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
    let (status, _) = pipe.tool(3, "proposal_status", &json!({"proposal": id.0}));
    assert_eq!(status["status"], "pending");
    let McpReview::Ready(plan) = wait_ticket(api.review_mcp_proposal(id, &staging())) else {
        panic!("the proposal should open for review");
    };
    assert_eq!(
        spy.executes.load(Ordering::SeqCst),
        0,
        "review must not run anything"
    );
    assert!(matches!(plan.origin(), lensai_core::Origin::Mcp { proposal, .. } if proposal == id));
    let (in_review, _) = pipe.tool(4, "proposal_status", &json!({"proposal": id.0}));
    assert_eq!(in_review["status"], "in_review");
    let outcome = wait_ticket(api.confirm_mcp(*plan, Confirmation { typed_name: None }));
    assert!(matches!(outcome, McpOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 1);
    let (done, _) = pipe.tool(5, "proposal_status", &json!({"proposal": id.0}));
    assert_eq!(done["status"], "confirmed");
}

#[test]
fn a_production_pod_delete_is_refused_over_mcp_with_the_ui_reason() {
    // derived: rule A11 ("Not offered: ... pod and node shell"; a pod delete has no Git source,
    // so no pull request can honestly carry it). The app's Delete selected on production says
    // "a pod delete is not offered there" (UXW12-2); MCP refuses the same delete with the same
    // A11 reason and keeps no proposal, so the two surfaces agree.
    let (api, spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    api.set_protected(&staging(), true).unwrap();
    let mut pipe = Pipe::initialized(&api);
    let (refused, is_error) = pipe.tool(
        2,
        "propose_delete_pod",
        &json!({"context": "staging-eu", "namespace": "payments", "name": POD, "why": "stuck"}),
    );
    assert!(is_error, "{refused}");
    let reason = refused["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("(A11)"), "{refused}");
    assert!(
        reason.contains("a pod delete is not offered there"),
        "{refused}"
    );
    assert!(api.mcp_proposals().is_empty(), "no draft is kept");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
    assert_eq!(spy.wave5.pod_deletes.load(Ordering::SeqCst), 0);
}

#[test]
fn a_production_scale_proposal_is_a_pull_request_draft_and_never_runs() {
    // derived: A11 "every write ... ends in a pull request draft against the object's Git
    // source" (a scale is a manifest change, so it has a draft form, unlike a pod delete); the
    // proposal reaches the cluster through no path.
    let (api, spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    api.set_protected(&staging(), true).unwrap();
    let mut pipe = Pipe::initialized(&api);
    let (made, is_error) = pipe.tool(
        2,
        "propose_scale",
        &json!({"context": "staging-eu", "namespace": "payments", "name": "api",
               "replicas": 3, "why": "load"}),
    );
    assert!(!is_error, "{made}");
    assert_eq!(made["result"], "pull_request_draft", "{made}");
    assert_eq!(made["note"], PRODUCTION_IS_PR_ONLY);
    let id = ProposalId(made["proposal"].as_u64().unwrap());
    let review = wait_ticket(api.review_mcp_proposal(id, &staging()));
    assert!(matches!(review, McpReview::Refused { .. }), "{review:?}");
    let listed = api.mcp_proposals();
    assert!(
        matches!(
            listed.first().map(|p| &p.state),
            Some(McpProposalState::PullRequestDraft { .. })
        ),
        "{listed:?}"
    );
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
}

#[test]
fn a_context_marked_production_after_review_cannot_be_confirmed() {
    // derived: owner decision 2026-11-30: the confirm path checks the live production flag, so
    // a plan made before the context was marked production still never runs.
    let (api, spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    let mut pipe = Pipe::initialized(&api);
    let id = ProposalId(delete_pod(&mut pipe, 2)["proposal"].as_u64().unwrap());
    let McpReview::Ready(plan) = wait_ticket(api.review_mcp_proposal(id, &staging())) else {
        panic!("should open");
    };
    api.set_protected(&staging(), true).unwrap();
    let typed = Confirmation {
        typed_name: Some(POD.to_owned()),
    };
    let outcome = wait_ticket(api.confirm_mcp(*plan, typed));
    assert_eq!(
        outcome,
        McpOutcome::Cancelled {
            reason: PRODUCTION_IS_PR_ONLY.to_owned()
        }
    );
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
    let (status, _) = pipe.tool(3, "proposal_status", &json!({"proposal": id.0}));
    assert_eq!(status["status"], "pull_request_draft");
}

#[test]
fn a_declined_or_wrong_context_proposal_never_runs() {
    // derived: rules A4, A5 and A10.
    let (api, spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    let mut pipe = Pipe::initialized(&api);
    let id = ProposalId(delete_pod(&mut pipe, 2)["proposal"].as_u64().unwrap());
    let other = ContextId("prod-payments".to_owned());
    assert!(matches!(
        wait_ticket(api.review_mcp_proposal(id, &other)),
        McpReview::WrongContext { .. }
    ));
    assert!(api.decline_mcp_proposal(id, "not now"));
    assert!(matches!(
        wait_ticket(api.review_mcp_proposal(id, &staging())),
        McpReview::Refused { .. }
    ));
    let (status, _) = pipe.tool(3, "proposal_status", &json!({"proposal": id.0}));
    assert_eq!(status["status"], "declined");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
}

#[test]
fn a_delivery_proposal_patches_nothing_before_confirmation() {
    // derived: rules A4 and A10, over the Wave 10 gated patch path.
    let backend = Arc::new(FixtureBackend::demo_dropping_after(Duration::from_secs(
        3600,
    )));
    let api = api_over(backend.clone());
    let _client = api.mcp_add_client_with("editor", TOKEN);
    api.mcp_set_exposed(&staging(), true);
    let mut pipe = Pipe::initialized(&api);
    let (made, is_error) = pipe.tool(
        2,
        "propose_argo_refresh",
        &json!({"context": "staging-eu", "namespace": "argocd", "name": "catalog", "hard": true,
               "why": "stale cache"}),
    );
    assert!(!is_error, "{made}");
    let id = ProposalId(made["proposal"].as_u64().unwrap());
    let McpReview::Ready(plan) = wait_ticket(api.review_mcp_proposal(id, &staging())) else {
        panic!("should open");
    };
    assert_eq!(backend.applied_patches().len(), 0);
    let outcome = wait_ticket(api.confirm_mcp(*plan, Confirmation { typed_name: None }));
    assert!(matches!(outcome, McpOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(backend.applied_patches().len(), 1);
}

#[test]
fn no_tool_returns_a_secret_value() {
    // derived: rule D7: Secrets give key names only; the fixture's revealed value is
    // "FICTIONAL-<key>-NOT-A-REAL-SECRET" and must be in no response.
    let (api, spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    let mut pipe = Pipe::initialized(&api);
    let secret =
        json!({"context": "staging-eu", "namespace": "payments", "name": "payments-gateway-db"});
    let mut kind_secret = secret.clone();
    kind_secret["kind"] = json!("Secret");
    let calls = [
        ("read_secret_keys", secret),
        ("read_kind_detail", kind_secret.clone()),
        ("read_yaml", kind_secret),
        (
            "list_kind",
            json!({"context": "staging-eu", "kind": "Secret"}),
        ),
    ];
    let mut seen = String::new();
    for (id, (tool, args)) in (10..).zip(calls) {
        let (body, _) = pipe.tool(id, tool, &args);
        let _ = write!(seen, "{body}");
    }
    assert!(seen.contains("password"), "key names are listed: {seen}");
    assert!(!seen.contains("FICTIONAL-"), "{seen}");
    assert_eq!(spy.reveals.load(Ordering::SeqCst), 0);
}

#[test]
fn a_client_over_its_budget_is_rate_limited() {
    // derived: RATE_CALLS (120 calls a minute, this design) and the tests' fixed clock.
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::initialized(&api);
    for id in 0..120 {
        let r = pipe.request(10 + id, "tools/call", &json!({"name": "list_contexts"}));
        assert!(r.get("result").is_some(), "{r}");
    }
    let over = pipe.request(500, "tools/call", &json!({"name": "list_contexts"}));
    assert_eq!(over["error"]["code"], -32000);
    assert!(
        api.mcp_activity()
            .iter()
            .any(|l| matches!(l.result, McpCallResult::RateLimited))
    );
}

#[cfg(unix)]
#[test]
fn the_server_is_off_until_the_user_starts_it() {
    // derived: decision P6 as built: off by default, started only by a user action; stopping
    // removes the socket.
    let (api, _spy) = api_with_client();
    assert_eq!(api.mcp_indicator(), McpIndicator::Off);
    assert_eq!(api.mcp_exposed(), Vec::<ContextId>::new());
    let dir = std::env::temp_dir().join(format!("lens-mcp-ind-{}", std::process::id()));
    let socket = Api::mcp_default_socket(&dir);
    api.mcp_start(&socket).unwrap();
    assert!(matches!(
        api.mcp_indicator(),
        McpIndicator::Listening { .. }
    ));
    assert!(api.mcp_stop());
    assert_eq!(api.mcp_indicator(), McpIndicator::Off);
    assert!(!socket.exists());
    let _gone = std::fs::remove_dir_all(&dir);
}

#[cfg(not(unix))]
#[test]
fn without_unix_sockets_the_server_is_off_and_starting_it_is_a_typed_unsupported_error() {
    // derived: rule A1 and decision P6 as built: the server listens only on a Unix socket,
    // never on TCP (rule D6), so on a platform without one starting it is refused with
    // `McpError::Unsupported`, and the indicator shows that reason instead of `Off` or a
    // listening state. A new client's token needs the Unix random source: also `Unsupported`.
    let (api, _spy) = api_with_client();
    assert_eq!(api.mcp_indicator(), McpIndicator::Off);
    let dir = std::env::temp_dir().join(format!("lens-mcp-ind-{}", std::process::id()));
    let socket = Api::mcp_default_socket(&dir);
    let refused = api.mcp_start(&socket);
    assert!(matches!(refused, Err(crate::mcp::McpError::Unsupported)));
    let reason = crate::mcp::McpError::Unsupported.to_string();
    assert_eq!(api.mcp_indicator(), McpIndicator::Failed { reason });
    assert!(!socket.exists());
    assert!(!api.mcp_stop(), "nothing was running");
    assert!(matches!(
        api.mcp_add_client("second"),
        Err(crate::mcp::McpError::Token(
            crate::mcp::TokenError::Unsupported
        ))
    ));
}

#[test]
fn the_ai_cli_is_not_offered_on_production() {
    // derived: owner decision 2026-11-30: the handed-off CLI runs with the user's own rights,
    // outside the app's gate, so it is not offered on a production context at all.
    let (api, _spy) = api_with_client();
    api.set_protected(&staging(), true).unwrap();
    let request = AiCliRequest {
        tool: AiCliTool {
            name: "Example CLI".to_owned(),
            command: vec!["example-ai".to_owned()],
        },
        context: staging(),
        prompt: String::new(),
        mcp: None,
    };
    let size = TermSize { cols: 80, rows: 24 };
    assert_eq!(
        api.open_ai_cli(&request, size).err(),
        Some(AiCliError::Unsupported {
            reason: AI_CLI_NOT_ON_PRODUCTION.to_owned()
        })
    );
}

/// A subscriber that writes every span and event field into one string.
#[cfg(unix)]
struct Capture {
    text: Arc<Mutex<String>>,
    next: AtomicU64,
}

#[cfg(unix)]
struct Fields<'a>(&'a mut String);

#[cfg(unix)]
impl tracing::field::Visit for Fields<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, "{}={value:?} ", field.name());
    }
}

#[cfg(unix)]
impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        let mut text = self.text.lock().unwrap();
        let _ = write!(text, "[{}] ", span.metadata().name());
        span.record(&mut Fields(&mut text));
        tracing::span::Id::from_u64(self.next.fetch_add(1, Ordering::SeqCst))
    }
    fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
        values.record(&mut Fields(&mut self.text.lock().unwrap()));
    }
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut text = self.text.lock().unwrap();
        let _ = write!(text, "[{}] ", event.metadata().target());
        event.record(&mut Fields(&mut text));
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// One session over a pipe: the hello with `presented`, `initialize`, one read.
#[cfg(unix)]
async fn one_session(deps: Arc<crate::mcp::state::Deps>, presented: String) {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let server = crate::mcp::session::serve(deps, theirs);
    let client = async move {
        let (r, mut w) = tokio::io::split(ours);
        let mut r = BufReader::new(r);
        let lines = [
            json!({"lens_mcp_hello": 1, "token": presented}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                   "params": {"name": "read_pods", "arguments": {"context": "staging-eu"}}}),
        ];
        let mut buf = String::new();
        for line in lines {
            let _sent = w.write_all(format!("{line}\n").as_bytes()).await;
            buf.clear();
            let _read = tokio::time::timeout(Duration::from_secs(3), r.read_line(&mut buf)).await;
        }
        drop(w);
    };
    let _both = tokio::join!(server, client);
}

#[cfg(unix)]
#[test]
fn the_token_never_reaches_a_log_or_debug() {
    // derived: rule D7 (tokens never reach logs) and the brief: the token's Debug is redacted.
    let (api, _spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    let (id, token) = api.mcp_add_client("second").unwrap();
    let secret = token.expose().to_owned();
    let text = Arc::new(Mutex::new(String::new()));
    let capture = Capture {
        text: Arc::clone(&text),
        next: AtomicU64::new(1),
    };
    let deps = Arc::new(api.mcp_deps());
    tracing::subscriber::with_default(capture, || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for presented in [secret.as_str(), "wrong-token", TOKEN] {
            rt.block_on(one_session(Arc::clone(&deps), presented.to_owned()));
        }
    });
    let logged = text.lock().unwrap().clone();
    assert!(
        logged.contains("mcp_session"),
        "the capture saw the sessions: {logged}"
    );
    assert!(!logged.contains(&secret), "{logged}");
    assert!(!logged.contains(TOKEN), "{logged}");
    assert_eq!(format!("{token:?}"), "McpToken(redacted)");
    assert!(!format!("{:?}", api.mcp_clients()).contains(&secret));
    assert!(api.mcp_clients().iter().any(|c| c.id == id));
}
