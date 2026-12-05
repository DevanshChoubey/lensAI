//! A scripted model over the real reads (H7, after A7): the provider plays whatever tool calls
//! a test chooses, records every request it is sent, and the assistant reads through
//! `AssistantParts::from_backend` over the counting [`Spy`](super::Spy). Also the capture
//! subscriber for tracing output.

use super::{Cluster, Fixed, Spy, local_assistant, spy, staging};
use async_trait::async_trait;
use kubecortex_api::{
    Api, AssistantInput, AssistantParts, ClusterBackend, KeyVault, ReadTool, SettingsStore,
    TurnTicket,
};
use kubecortex_core::Settings;
use kubecortex_llm::{
    LlmError, ModelInfo, Provider, StopReason, StreamItem, ToolCall, ToolDef, ToolOutcome, Turn,
};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// What the model plays in a round: the round number since the user's message, and the turns it
/// was sent.
pub(crate) type Play = Box<dyn Fn(usize, &[Turn]) -> Vec<StreamItem> + Send + Sync>;

/// A provider that plays [`Play`] and records what it was sent.
pub(crate) struct Scripted {
    play: Play,
    /// Every request: the turns the model was sent.
    pub(crate) requests: Mutex<Vec<Vec<Turn>>>,
    /// The tool names offered in each request.
    pub(crate) offered: Mutex<Vec<Vec<String>>>,
    /// `stream_turn` calls.
    pub(crate) calls: AtomicUsize,
}

impl Scripted {
    pub(crate) fn new(play: Play) -> Self {
        Self {
            play,
            requests: Mutex::new(Vec::new()),
            offered: Mutex::new(Vec::new()),
            calls: AtomicUsize::new(0),
        }
    }

    /// How many times the model was asked.
    pub(crate) fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// Every request as text (the `Debug` of its turns).
    pub(crate) fn request_texts(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|turns| format!("{turns:?}"))
            .collect()
    }

    /// The tool results the model was sent in its latest request, in order.
    pub(crate) fn tool_results(&self) -> Vec<ToolOutcome> {
        let requests = self.requests.lock().unwrap_or_else(PoisonError::into_inner);
        requests.last().map_or_else(Vec::new, |turns| {
            turns
                .iter()
                .filter_map(|t| match t {
                    Turn::ToolResults(results) => Some(results.clone()),
                    Turn::User(_) | Turn::Assistant { .. } => None,
                })
                .flatten()
                .collect()
        })
    }

    /// The turns of the latest request.
    pub(crate) fn last_turns(&self) -> Vec<Turn> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last()
            .cloned()
            .unwrap_or_default()
    }
}

fn round_of(turns: &[Turn]) -> usize {
    let since_user = turns
        .iter()
        .rposition(|t| matches!(t, Turn::User(_)))
        .map_or(turns, |at| turns.get(at..).unwrap_or_default());
    since_user
        .iter()
        .filter(|t| matches!(t, Turn::Assistant { .. }))
        .count()
}

#[async_trait]
impl Provider for Scripted {
    async fn stream_turn(
        &self,
        turns: &[Turn],
        tools: &[ToolDef],
        on_item: &mut (dyn FnMut(StreamItem) + Send),
    ) -> Result<(), LlmError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(turns.to_vec());
        self.offered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(tools.iter().map(|t| t.name.clone()).collect());
        for item in (self.play)(round_of(turns), turns) {
            on_item(item);
        }
        Ok(())
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, LlmError> {
        Ok(Vec::new())
    }
}

/// A model call to the tool called `name` with these JSON arguments.
pub(crate) fn call_named(id: &str, name: &str, arguments: Value) -> StreamItem {
    StreamItem::ToolCall(ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments,
        thought_signature: None,
    })
}

/// A model call to `tool` with the given arguments (either may be left out).
pub(crate) fn call_read(
    id: &str,
    tool: ReadTool,
    ns: Option<&str>,
    name: Option<&str>,
) -> StreamItem {
    let mut args = serde_json::Map::new();
    if let Some(ns) = ns {
        args.insert("namespace".to_owned(), json!(ns));
    }
    if let Some(name) = name {
        args.insert("name".to_owned(), json!(name));
    }
    call_named(id, tool.name(), Value::Object(args))
}

pub(crate) const TOOL_USE: StreamItem = StreamItem::Done(StopReason::ToolUse);
pub(crate) const END_TURN: StreamItem = StreamItem::Done(StopReason::EndTurn);

pub(crate) fn text(reply: &str) -> StreamItem {
    StreamItem::Text(reply.to_owned())
}

/// A script: round 0 makes `calls` then waits for their results, round 1 answers `reply`.
pub(crate) fn calls_then(calls: Vec<StreamItem>, reply: &str) -> Play {
    let slot = Mutex::new(Some(calls));
    let reply = reply.to_owned();
    Box::new(move |round, _| {
        if round == 0 {
            let mut items = slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
                .unwrap_or_default();
            items.push(TOOL_USE);
            items
        } else {
            vec![StreamItem::Text(reply.clone()), END_TURN]
        }
    })
}

/// The same as [`real_rig_with`] with the default local assistant settings.
pub(crate) fn real_rig(cluster: &Cluster, play: Play) -> (Api, Arc<Scripted>, Arc<Spy>) {
    real_rig_with(cluster, local_assistant(), play)
}

/// An `Api` over a [`Spy`], whose assistant reads through the real reads over that same Spy and
/// whose model is `play`.
pub(crate) fn real_rig_with(
    cluster: &Cluster,
    settings: Settings,
    play: Play,
) -> (Api, Arc<Scripted>, Arc<Spy>) {
    let spy = spy(cluster);
    let provider = Arc::new(Scripted::new(play));
    let backend: Arc<dyn ClusterBackend> = Arc::clone(&spy) as Arc<dyn ClusterBackend>;
    let clock = Arc::new(Fixed);
    let parts = AssistantParts::from_backend(
        Arc::clone(&backend),
        Arc::clone(&clock) as Arc<dyn kubecortex_core::Clock>,
        Arc::clone(&provider) as Arc<dyn Provider>,
    );
    let api = Api::new(backend, clock, Arc::new(|| {}))
        .expect("runtime")
        .with_key_vault(KeyVault::memory())
        .with_settings(Arc::new(SettingsStore::in_memory(settings)))
        .with_assistant(parts);
    (api, provider, spy)
}

/// A cluster whose scenario answers every read, optionally with canaries.
pub(crate) fn real_cluster(canaries: bool) -> Cluster {
    Cluster {
        canaries,
        reads: true,
        ..Cluster::default()
    }
}

/// Sends `message` on `staging-eu`.
pub(crate) fn ask(api: &Api, message: &str) -> TurnTicket {
    api.assistant_send(
        None,
        &staging(),
        AssistantInput::Message(message.to_owned()),
    )
}

/// Everything `tracing` reported, one line per span or event, from any thread.
static TRACE: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture(AtomicU64);

struct Fields(String);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, " {}={value:?}", field.name());
    }
}

fn push(line: String) {
    TRACE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(line);
}

impl Subscriber for Capture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, attrs: &Attributes<'_>) -> Id {
        let mut fields = Fields(String::new());
        attrs.record(&mut fields);
        push(format!("span {}{}", attrs.metadata().name(), fields.0));
        Id::from_u64(self.0.fetch_add(1, Ordering::SeqCst) + 1)
    }

    fn record(&self, _: &Id, values: &Record<'_>) {
        let mut fields = Fields(String::new());
        values.record(&mut fields);
        push(format!("record{}", fields.0));
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        push(format!("event {}{}", event.metadata().name(), fields.0));
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// Installs the capturing subscriber once for this test binary. The engine works on its own
/// runtime threads, so a thread-local default would miss it.
pub(crate) fn traced() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = tracing::subscriber::set_global_default(Capture(AtomicU64::new(0)));
    });
}

/// Everything captured so far.
pub(crate) fn trace_text() -> String {
    TRACE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .join("\n")
}

/// Waits until `check` holds, up to 5 seconds (the deadline only bounds the test).
pub(crate) fn wait_for(what: &str, check: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !check() {
        assert!(std::time::Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// The calls the next turn's first round makes; a test sets them before each [`ask`].
pub(crate) type Next = Arc<Mutex<Vec<StreamItem>>>;

/// A script whose first round makes whatever calls are in the returned slot at that moment (then
/// waits for the results) and whose second round answers "done".
pub(crate) fn driven() -> (Play, Next) {
    let next: Next = Arc::new(Mutex::new(Vec::new()));
    let slot = Arc::clone(&next);
    let play: Play = Box::new(move |round, _| {
        if round == 0 {
            let mut items = slot.lock().unwrap_or_else(PoisonError::into_inner).clone();
            items.push(TOOL_USE);
            items
        } else {
            vec![StreamItem::Text("done".to_owned()), END_TURN]
        }
    });
    (play, next)
}

/// Sets the calls of the next turn.
pub(crate) fn set_next(next: &Next, calls: Vec<StreamItem>) {
    *next.lock().unwrap_or_else(PoisonError::into_inner) = calls;
}
