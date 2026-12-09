//! One client connection: the hello with the bearer token, then MCP over newline-delimited
//! JSON-RPC 2.0 (MCP 2025-03-26, "Transports", stdio framing: one message per line, no embedded
//! newlines). Generic over the stream so tests run it over an in-memory pipe.
//!
//! The token is read from the hello and compared; it is never logged, put in a span, an error or
//! a response (rule D7). Tool calls are checked in this order: the app lock, the client's call
//! budget, the tool's name, the call's context is exposed; only then does anything run.

use super::channel::{self, PushJob};
use super::dispatch::{self, named_context, target_of};
use super::issues;
use super::jsonrpc::{
    self, Call, DISCONNECTED, Element, INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST,
    METHOD_NOT_FOUND, Message, NOT_INITIALIZED, PARSE_ERROR, RATE_LIMITED,
};
use super::limits::{HELLO_TIMEOUT, MAX_LINE};
use super::reply::Reply;
use super::state::{Connection, Deps, locked};
use super::tools::McpTool;
use kubecortex_core::sre::ChannelPush;
use kubecortex_core::{McpCallResult, McpClientId};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Notify, mpsc};
use tokio::task::{AbortHandle, JoinSet};
use tracing::Instrument;

/// The protocol versions this server speaks, newest last. pending: recalled from the MCP
/// specification (2024-11-05 and 2025-03-26 revisions) and cross-checked against kubecortex-capability-mcp's
/// stdio server; not re-read online (no network in this wave).
pub(crate) const PROTOCOL_VERSIONS: [&str; 2] = ["2024-11-05", "2025-03-26"];
/// The version offered when the client asks for one this server does not speak (MCP
/// "Lifecycle", version negotiation).
pub(crate) const PREFERRED_VERSION: &str = "2025-03-26";

/// How many pushes may wait for one session's write.
const PUSH_QUEUE: usize = 8;

/// What the hello line carries.
const HELLO_KEY: &str = "lens_mcp_hello";

/// A line from the client, or why reading stopped.
#[derive(Debug)]
enum Line {
    Text(String),
    TooLong,
    NotText,
}

/// Runs one connection until the client closes it, the user disconnects it or the server stops.
pub(crate) async fn serve<S>(deps: Arc<Deps>, stream: S)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (read, mut write) = tokio::io::split(stream);
    let (tx, mut lines) = mpsc::channel::<Line>(8);
    let reader = tokio::spawn(read_lines(read, tx));
    let Some(client) = hello(&deps, &mut lines, &mut write).await else {
        reader.abort();
        return;
    };
    let stop = Arc::new(Notify::new());
    let farewell = Arc::new(OnceLock::new());
    let conn = deps.core.next_connection();
    let (push_tx, mut pushes) = mpsc::channel::<PushJob>(PUSH_QUEUE);
    let declared = Arc::new(AtomicBool::new(false));
    locked(&deps.core.connections).insert(
        conn,
        Connection {
            client,
            stop: Arc::clone(&stop),
            farewell: Arc::clone(&farewell),
            since: deps.clock.now(),
            push: push_tx,
            declared: Arc::clone(&declared),
        },
    );
    (deps.repaint)();
    let mut session = Session {
        deps: Arc::clone(&deps),
        client,
        initialized: false,
        declared,
        close_after: false,
        calls: JoinSet::new(),
        in_flight: BTreeMap::new(),
    };
    let span = tracing::info_span!("mcp_session", client = client.0);
    session
        .run(&mut lines, &mut write, &mut pushes, &stop)
        .instrument(span)
        .await;
    // Ended by the user with a reason (a revoked token): one error tied to no request says why,
    // in the hello refusal's shape (JSON-RPC 2.0 section 5, id null), then the connection closes.
    if let Some(why) = farewell.get() {
        let _sent = send(&mut write, &jsonrpc::error(&Value::Null, DISCONNECTED, why)).await;
    }
    // Jobs still queued will never be written: close the queue (a later hand-over then fails
    // at once) and say so, so no issue stays "queued" for good.
    pushes.close();
    while let Ok(job) = pushes.try_recv() {
        let outcome = ChannelPush::Failed {
            reason: "the session ended before the line was written".to_owned(),
        };
        channel::record(&deps, client, &job.id, &outcome);
    }
    reader.abort();
    locked(&deps.core.connections).remove(&conn);
    (deps.repaint)();
}

async fn read_lines<R: AsyncRead + Unpin + Send + 'static>(read: R, tx: mpsc::Sender<Line>) {
    let mut reader = BufReader::new(read);
    let limit = u64::try_from(MAX_LINE)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    loop {
        let mut buf = Vec::new();
        let got = (&mut reader).take(limit).read_until(b'\n', &mut buf).await;
        let line = match got {
            Ok(0) | Err(_) => return,
            Ok(_) if buf.len() > MAX_LINE => Line::TooLong,
            Ok(_) => String::from_utf8(buf).map_or(Line::NotText, Line::Text),
        };
        let last = matches!(line, Line::TooLong);
        if tx.send(line).await.is_err() || last {
            return;
        }
    }
}

async fn send<W: AsyncWrite + Unpin>(write: &mut W, message: &Value) -> bool {
    let mut text = message.to_string();
    text.push('\n');
    write.write_all(text.as_bytes()).await.is_ok() && write.flush().await.is_ok()
}

/// Reads the hello and finds the client by its token. A wrong or missing token gets one error
/// with a null id and the connection closes. The token is never logged.
async fn hello<W: AsyncWrite + Unpin>(
    deps: &Deps,
    lines: &mut mpsc::Receiver<Line>,
    write: &mut W,
) -> Option<McpClientId> {
    let refuse = jsonrpc::error(&Value::Null, INVALID_REQUEST, "not authorized");
    let Ok(Some(Line::Text(text))) = tokio::time::timeout(HELLO_TIMEOUT, lines.recv()).await else {
        let _sent = send(write, &refuse).await;
        return None;
    };
    let parsed: Option<Value> = serde_json::from_str(&text).ok();
    let token = parsed
        .as_ref()
        .filter(|v| v.get(HELLO_KEY).and_then(Value::as_u64) == Some(1))
        .and_then(|v| v.get("token"))
        .and_then(Value::as_str);
    let client = token.and_then(|t| deps.core.authenticate(t.as_bytes()));
    if client.is_none() {
        tracing::info!("mcp connection refused: no valid token");
        let _sent = send(write, &refuse).await;
    }
    client
}

/// The `initialize` result (MCP 2025-03-26, "Lifecycle"): the requested version when this server
/// speaks it, else the preferred one; the tools capability; the server's name and version.
pub(crate) fn initialize_result(params: Option<&Value>, channel: bool) -> Value {
    let asked = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(Value::as_str);
    let version = asked
        .filter(|v| PROTOCOL_VERSIONS.contains(v))
        .unwrap_or(PREFERRED_VERSION);
    let mut capabilities = json!({
        "tools": {"listChanged": false},
        "prompts": {"listChanged": false},
        "resources": {"subscribe": false, "listChanged": false},
    });
    let mut instructions = "Reads return the app's own values with freshness and scope; \
        'unsupported' means the cluster or app cannot tell. Proposal tools change nothing: \
        the user reviews and confirms each one in the app."
        .to_owned();
    if channel {
        // The Claude Code channel capability (channels reference, read 2026-12-09): only for a
        // client the user turned push on for.
        if let Some(map) = capabilities.as_object_mut() {
            map.insert(
                "experimental".to_owned(),
                json!({ channel::CAPABILITY: {} }),
            );
        }
        instructions.push_str(channel::INSTRUCTIONS);
    }
    json!({
        "protocolVersion": version,
        "capabilities": capabilities,
        "serverInfo": {"name": "KubeCortex AI", "version": env!("CARGO_PKG_VERSION")},
        "instructions": instructions,
    })
}

struct Session {
    deps: Arc<Deps>,
    client: McpClientId,
    initialized: bool,
    /// Whether this session's `initialize` answer declared the channel capability.
    declared: Arc<AtomicBool>,
    /// Set when the connection must close after the reply now being sent.
    close_after: bool,
    calls: JoinSet<Value>,
    /// Calls running in the background, by their JSON-RPC id written as text.
    in_flight: BTreeMap<String, AbortHandle>,
}

impl Session {
    async fn run<W: AsyncWrite + Unpin>(
        &mut self,
        lines: &mut mpsc::Receiver<Line>,
        write: &mut W,
        pushes: &mut mpsc::Receiver<PushJob>,
        stop: &Notify,
    ) {
        loop {
            tokio::select! {
                () = stop.notified() => return,
                job = pushes.recv() => {
                    // The sender lives in the connection's entry: gone means the user ended it.
                    let Some(job) = job else { return };
                    if !self.push(&job, write).await {
                        return;
                    }
                }
                done = self.calls.join_next(), if !self.calls.is_empty() => {
                    let response = match done {
                        Some(Ok(response)) => {
                            if let Some(id) = response.get("id") {
                                self.in_flight.remove(&id.to_string());
                            }
                            Some(response)
                        }
                        // A cancelled call gets no answer; a panicked one gets -32603.
                        Some(Err(e)) if e.is_panic() => self.panicked(e.id()),
                        Some(Err(_)) | None => None,
                    };
                    if let Some(response) = response
                        && !send(write, &response).await
                    {
                        return;
                    }
                }
                line = lines.recv() => {
                    let Some(line) = line else { return };
                    if let Some(reply) = self.line(line).await
                        && !send(write, &reply).await
                    {
                        return;
                    }
                    if self.close_after {
                        return;
                    }
                }
            }
        }
    }

    /// Writes one channel event, or records why not. `false` when the connection is gone. The
    /// outcome is `Written` only from the write's own result, and says so in the words of the
    /// protocol: Claude Code does not acknowledge it (rule A1).
    async fn push<W: AsyncWrite + Unpin>(&mut self, job: &PushJob, write: &mut W) -> bool {
        let declared = self.declared.load(Ordering::SeqCst);
        let prepared =
            channel::prepare(&self.deps, self.client, declared, self.initialized, &job.id);
        let (outcome, open) = match prepared {
            Err(outcome) => (outcome, true),
            Ok(line) if send(write, &line).await => (
                ChannelPush::Written {
                    client: self.deps.core.client_name(self.client).unwrap_or_default(),
                    at: self.deps.clock.now(),
                },
                true,
            ),
            Ok(_) => (
                ChannelPush::Failed {
                    reason: "the connection closed before the line was written".to_owned(),
                },
                false,
            ),
        };
        channel::record(&self.deps, self.client, &job.id, &outcome);
        open
    }

    /// Answers one line; `None` when nothing is sent now (a notification, or a call running in
    /// the background).
    async fn line(&mut self, line: Line) -> Option<Value> {
        let text = match line {
            Line::Text(text) => text,
            Line::TooLong => {
                // The rest of the line cannot be told from the next message: close after this.
                self.close_after = true;
                return Some(jsonrpc::error(
                    &Value::Null,
                    INVALID_REQUEST,
                    "the message is longer than the server reads",
                ));
            }
            Line::NotText => {
                return Some(jsonrpc::error(&Value::Null, PARSE_ERROR, "Parse error"));
            }
        };
        if text.trim().is_empty() {
            return None;
        }
        match jsonrpc::parse(&text) {
            Message::Invalid(response) => Some(response),
            Message::Single(element) => self.element(element, false).await,
            Message::Batch(elements) => {
                let mut out = Vec::new();
                for element in elements {
                    if let Some(response) = self.element(element, true).await {
                        out.push(response);
                    }
                }
                // A batch of notifications only gets no answer at all (JSON-RPC 2.0, 6).
                (!out.is_empty()).then_some(Value::Array(out))
            }
        }
    }

    /// The error for a call whose task panicked, by the task's id.
    fn panicked(&mut self, task: tokio::task::Id) -> Option<Value> {
        let key = self
            .in_flight
            .iter()
            .find(|(_, handle)| handle.id() == task)
            .map(|(key, _)| key.clone())?;
        self.in_flight.remove(&key);
        let id = serde_json::from_str::<Value>(&key).unwrap_or(Value::Null);
        Some(jsonrpc::error(&id, INTERNAL_ERROR, "Internal error"))
    }

    async fn element(&mut self, element: Element, in_batch: bool) -> Option<Value> {
        match element {
            Err(response) => Some(response),
            Ok(Call::Notification { method, params }) => {
                self.notification(&method, params.as_ref());
                None
            }
            Ok(Call::Request { id, method, params }) => {
                self.request(id, &method, params, in_batch).await
            }
        }
    }

    /// `notifications/cancelled` stops the call it names, which then gets no response (MCP
    /// 2025-03-26, "Cancellation"). Every other notification, `notifications/initialized`
    /// among them, needs nothing.
    fn notification(&mut self, method: &str, params: Option<&Value>) {
        if method != "notifications/cancelled" {
            return;
        }
        let key = params
            .and_then(|p| p.get("requestId"))
            .map(Value::to_string);
        if let Some(handle) = key.and_then(|k| self.in_flight.remove(&k)) {
            handle.abort();
        }
    }

    async fn request(
        &mut self,
        id: Value,
        method: &str,
        params: Option<Value>,
        in_batch: bool,
    ) -> Option<Value> {
        match method {
            "ping" => Some(jsonrpc::ok(&id, &json!({}))),
            "initialize" => {
                self.initialized = true;
                let channel = self.deps.core.channel_push(self.client);
                self.declared.store(channel, Ordering::SeqCst);
                Some(jsonrpc::ok(
                    &id,
                    &initialize_result(params.as_ref(), channel),
                ))
            }
            _ if !self.initialized => Some(jsonrpc::error(
                &id,
                NOT_INITIALIZED,
                "the session is not initialized",
            )),
            "tools/list" => {
                let tools: Vec<Value> = McpTool::all().into_iter().map(McpTool::listing).collect();
                Some(jsonrpc::ok(&id, &json!({"tools": tools})))
            }
            "tools/call" => self.tools_call(id, params, in_batch).await,
            "prompts/list"
            | "prompts/get"
            | "resources/list"
            | "resources/read"
            | "resources/templates/list" => Some(self.sre_surface(&id, method, params.as_ref())),
            _ => Some(jsonrpc::error(&id, METHOD_NOT_FOUND, "Method not found")),
        }
    }

    /// The SRE agent's prompts and resources. Same checks as a tool call: the app lock, then
    /// the client's call budget, and each is noted in the activity log.
    fn sre_surface(&self, id: &Value, method: &str, params: Option<&Value>) -> Value {
        let now = self.deps.clock.now();
        let note = |result: McpCallResult| {
            self.deps
                .core
                .note(now, self.client, method, String::new(), result);
        };
        if self.deps.gate.is_locked() {
            note(McpCallResult::Refused {
                reason: "the app is locked".to_owned(),
            });
            return jsonrpc::error(
                id,
                INVALID_REQUEST,
                "the app is locked; nothing is read while it is",
            );
        }
        if !self.deps.core.admit(self.client, now) {
            note(McpCallResult::RateLimited);
            return jsonrpc::error(
                id,
                RATE_LIMITED,
                &format!(
                    "over the call budget of {} calls in {} seconds",
                    super::limits::RATE_CALLS,
                    super::limits::RATE_WINDOW.as_secs()
                ),
            );
        }
        let result = match method {
            "prompts/list" => Ok(issues::prompts_list()),
            "prompts/get" => issues::prompt_get(&self.deps, self.client, params),
            "resources/list" => Ok(issues::resources_list(&self.deps)),
            "resources/templates/list" => Ok(issues::resource_templates()),
            "resources/read" => issues::resource_read(&self.deps, self.client, params),
            _ => Err((METHOD_NOT_FOUND, "Method not found".to_owned())),
        };
        match result {
            Ok(value) => {
                note(McpCallResult::Answered);
                jsonrpc::ok(id, &value)
            }
            Err((code, message)) => {
                note(McpCallResult::Refused {
                    reason: message.clone(),
                });
                jsonrpc::error(id, code, &message)
            }
        }
    }

    async fn tools_call(
        &mut self,
        id: Value,
        params: Option<Value>,
        in_batch: bool,
    ) -> Option<Value> {
        let (tool, arguments, target) = match check(&self.deps, self.client, &id, params.as_ref()) {
            Ok(checked) => checked,
            Err(response) => return Some(response),
        };
        let deps = Arc::clone(&self.deps);
        let client = self.client;
        let key = id.to_string();
        let run = async move {
            let reply = dispatch::call(Arc::clone(&deps), client, tool, arguments).await;
            deps.core.note(
                deps.clock.now(),
                client,
                tool.name(),
                target,
                reply.result.clone(),
            );
            jsonrpc::ok(&id, &reply.to_call_result())
        };
        if in_batch {
            return Some(run.await);
        }
        let handle = self.calls.spawn(run);
        self.in_flight.insert(key, handle);
        None
    }
}

/// The checks before a call runs. `Err` is the response to send at once.
fn check(
    deps: &Deps,
    client: McpClientId,
    id: &Value,
    params: Option<&Value>,
) -> Result<(McpTool, Option<Value>, String), Value> {
    let now = deps.clock.now();
    let name = params
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let arguments = params.and_then(|p| p.get("arguments")).cloned();
    let target = target_of(arguments.as_ref());
    let logged = name.as_deref().map_or_default(short);
    let answer = |reply: Reply| {
        deps.core
            .note(now, client, &logged, target.clone(), reply.result.clone());
        Err(jsonrpc::ok(id, &reply.to_call_result()))
    };
    if deps.gate.is_locked() {
        return answer(Reply::refused(
            "the app is locked; nothing is read while it is",
        ));
    }
    if !deps.core.admit(client, now) {
        deps.core
            .note(now, client, &logged, target, McpCallResult::RateLimited);
        return Err(jsonrpc::error(
            id,
            RATE_LIMITED,
            &format!(
                "over the call budget of {} calls in {} seconds",
                super::limits::RATE_CALLS,
                super::limits::RATE_WINDOW.as_secs()
            ),
        ));
    }
    let Some(tool) = name.as_deref().and_then(McpTool::from_name) else {
        deps.core.note(
            now,
            client,
            &logged,
            target,
            McpCallResult::Refused {
                reason: "unknown tool".to_owned(),
            },
        );
        return Err(jsonrpc::error(id, INVALID_PARAMS, "Unknown tool"));
    };
    let needs_context = match tool {
        McpTool::Contexts | McpTool::Status | McpTool::Issues | McpTool::Issue => false,
        McpTool::Read(_) | McpTool::More(_) | McpTool::Propose(_) => true,
    };
    if needs_context {
        match named_context(arguments.as_ref()) {
            None => return answer(Reply::refused("context is required")),
            Some(context) if !deps.core.is_exposed(&context) => {
                return answer(Reply::refused(
                    "that context is not exposed to MCP clients; the user exposes contexts \
                     one by one in the app",
                ));
            }
            Some(_) => {}
        }
    }
    Ok((tool, arguments, target))
}

/// A tool name as the log keeps it: the characters a tool name may hold, cut short.
fn short(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(64)
        .collect()
}
