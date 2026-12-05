//! One assistant turn: the loop between the model and the reads, and the ticket the UI polls.
//!
//! This is a small loop of our own over KubeCortex's `Provider` trait, kept instead of
//! `agent_loop::run` (A7 decision). `run` ends a turn with the model's text only, while this loop
//! must also hand back what each read returned (its freshness, scope and source, for the answer's
//! citations, rule A2) and the proposals the model made (rules A4, A10); it also enforces the
//! turn's own limits (12 tool calls, 3 proposals) and masks what a tool result may carry. Every
//! model round goes through `Provider::stream_turn`, so a provider that was never asked cannot
//! have been called (rule D6).
//!
//! Limits: 24 rounds, 12 tool calls and 3 proposals per turn; a read adds at most 16 KiB.

use super::cite::{ReadLog, build_answer};
use super::tools::{PROPOSE_TOOL, ProposalDraft, ReadArgs, ReadTool, all_defs};
use super::view::{ReadResult, render};
use crate::backend::{BoxFuture, Repaint};
use kubecortex_core::{
    Answer, AssistantError, Clock, ContextId, ConversationId, Freshness, ObjectRef, Proposal,
    ProposalId, ReadState, ReadStep, ReleaseRef, ResultScope, SourceTarget,
};
use kubecortex_llm::{LlmError, Provider, StopReason, StreamItem, ToolOutcome, Turn};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tokio::task::AbortHandle;

/// Most model rounds in one turn.
pub(crate) const MAX_ROUNDS: usize = 24;
/// Most tool calls in one turn.
pub(crate) const MAX_TOOL_CALLS: usize = 12;
/// Most proposals in one turn.
pub(crate) const MAX_PROPOSALS: usize = 3;
/// The longest name of a read shown in "What I read".
const WHAT_CAP: usize = 120;

/// Where a provider leaves the typed reason for a failure, since `LlmError` carries text only. The
/// provider wrapper writes it, the loop reads it once and clears it.
pub(crate) type ErrorSlot = Arc<Mutex<Option<AssistantError>>>;

/// What the user asked, as the UI hands it over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssistantInput {
    /// A typed question.
    Message(String),
    /// "Ask why" on an object that is failing: the engine writes the question.
    AskWhy(ObjectRef),
}

impl AssistantInput {
    /// The context the question is about, when the input names one.
    pub fn context(&self) -> Option<&ContextId> {
        match self {
            Self::Message(_) => None,
            Self::AskWhy(object) => Some(&object.context),
        }
    }

    /// The question the model receives.
    pub(crate) fn into_prompt(self) -> String {
        match self {
            Self::Message(text) => text,
            Self::AskWhy(o) => {
                let o = &o;
                let place = o
                    .namespace
                    .as_ref()
                    .map_or_else(|| o.name.clone(), |ns| format!("{ns}/{}", o.name));
                format!(
                    "Why is the {} {place} not healthy? Read what you need, cite each claim, and \
                     say what you could not establish.",
                    o.kind
                )
            }
        }
    }
}

/// One read's result with what the citation needs.
pub(crate) struct ReadOutput {
    pub result: ReadResult,
    pub target: SourceTarget,
    pub label: String,
    pub freshness: Freshness,
    pub scope: ResultScope,
    /// For a Helm release: the revision it was at, so a rollback can be bound to it.
    pub revision: Option<i64>,
}

/// Runs a read through the code a screen uses (rule C5). The real source is `reads::LiveReads`.
pub(crate) trait ReadSource: Send + Sync {
    /// Gives the source what it reads through. Called once by `Api::with_assistant`; sources that
    /// do not read the backend (the fixture's) ignore it.
    fn bind(&self, _deps: super::reads::ReadDeps) {}

    fn read(
        &self,
        tool: ReadTool,
        args: ReadArgs,
        context: ContextId,
    ) -> BoxFuture<Result<ReadOutput, String>>;
}

type Finished = Result<Done, AssistantError>;

/// A finished turn.
pub(crate) struct Done {
    pub answer: Answer,
    /// The proposals, each with the Helm revision the assistant had read, when it is a rollback.
    pub proposals: Vec<(Proposal, Option<i64>)>,
    /// The turns to keep as the conversation's history.
    pub new_turns: Vec<Turn>,
}

#[derive(Default)]
struct Inner {
    steps: Vec<ReadStep>,
    result: Option<Result<(Answer, Vec<Proposal>), AssistantError>>,
    taken: bool,
}

/// What a turn's task and its ticket share.
#[derive(Default)]
pub(crate) struct TurnShared {
    inner: Mutex<Inner>,
    abort: Mutex<Option<AbortHandle>>,
}

impl TurnShared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_abort(&self, handle: AbortHandle) {
        *self.abort.lock().unwrap_or_else(PoisonError::into_inner) = Some(handle);
    }

    fn step(&self, change: impl FnOnce(&mut Vec<ReadStep>)) {
        change(&mut self.lock().steps);
    }

    /// Whether the turn already ended (stopped, failed or answered) or was taken.
    pub(crate) fn ended(&self) -> bool {
        let inner = self.lock();
        inner.result.is_some() || inner.taken
    }

    /// Ends the turn with `result` unless it already ended or was taken.
    pub(crate) fn finish(&self, result: Result<(Answer, Vec<Proposal>), AssistantError>) {
        let mut inner = self.lock();
        if inner.result.is_none() && !inner.taken {
            inner.result = Some(result);
        }
    }

    /// Stops the turn: aborts its task, which stops the reads and drops the request to the
    /// provider, and ends it with `why`.
    pub(crate) fn cancel(&self, why: AssistantError) {
        if let Some(handle) = self
            .abort
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            handle.abort();
        }
        self.finish(Err(why));
    }
}

/// What polling a turn found.
#[derive(Debug, PartialEq, Eq)]
pub enum TurnPoll {
    /// Still running: the reads so far, finished or not.
    Reading(Vec<ReadStep>),
    /// Finished with an answer and the changes it proposed. Returned once.
    Done(Answer, Vec<Proposal>),
    /// Ended without an answer. Returned once.
    Failed(AssistantError),
    /// Already taken.
    Taken,
}

/// A running turn, polled each frame (rule D1). Dropping it stops the turn.
pub struct TurnTicket {
    conversation: ConversationId,
    shared: Arc<TurnShared>,
}

impl std::fmt::Debug for TurnTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TurnTicket")
            .field("conversation", &self.conversation)
            .finish_non_exhaustive()
    }
}

impl TurnTicket {
    pub(crate) fn new(conversation: ConversationId, shared: Arc<TurnShared>) -> Self {
        Self {
            conversation,
            shared,
        }
    }

    /// A ticket that has already failed: nothing was started.
    pub(crate) fn failed(conversation: ConversationId, why: AssistantError) -> Self {
        let shared = Arc::new(TurnShared::default());
        shared.finish(Err(why));
        Self::new(conversation, shared)
    }

    /// The conversation this turn belongs to (new when the caller gave none).
    pub fn conversation(&self) -> ConversationId {
        self.conversation
    }

    /// Checks the turn without waiting.
    pub fn poll(&mut self) -> TurnPoll {
        let mut inner = self.shared.lock();
        if inner.taken {
            return TurnPoll::Taken;
        }
        match inner.result.take() {
            Some(result) => {
                inner.taken = true;
                match result {
                    Ok((answer, proposals)) => TurnPoll::Done(answer, proposals),
                    Err(error) => TurnPoll::Failed(error),
                }
            }
            None => TurnPoll::Reading(inner.steps.clone()),
        }
    }

    /// Stops the turn (the Stop button). The next poll is `Failed(Cancelled)`.
    pub fn cancel(&self) {
        self.shared.cancel(AssistantError::Cancelled);
    }
}

impl Drop for TurnTicket {
    fn drop(&mut self) {
        self.shared.cancel(AssistantError::Cancelled);
    }
}

/// Everything one turn needs.
pub(crate) struct TurnInput {
    pub provider: Arc<dyn Provider>,
    pub errors: ErrorSlot,
    pub reads: Arc<dyn ReadSource>,
    pub context: ContextId,
    pub conversation: ConversationId,
    pub history: Vec<Turn>,
    pub prompt: String,
    pub logs_allowed: bool,
    pub host: String,
    pub clock: Arc<dyn Clock>,
    pub repaint: Repaint,
    pub proposal_ids: Arc<AtomicU64>,
}

pub(crate) fn provider_error(slot: &ErrorSlot, error: &LlmError) -> AssistantError {
    if let Some(typed) = slot.lock().unwrap_or_else(PoisonError::into_inner).take() {
        return typed;
    }
    match error {
        LlmError::MissingKey => AssistantError::NoProvider,
        LlmError::Http(text) | LlmError::Api(text) | LlmError::Decode(text) => {
            AssistantError::provider_failed(None, text)
        }
        LlmError::ToolNotAllowed { .. } => {
            AssistantError::provider_failed(None, &error.to_string())
        }
    }
}

fn what_of(tool: ReadTool, args: &ReadArgs) -> String {
    let mut what = tool.source_kind().label().to_owned();
    for part in [&args.namespace, &args.name].into_iter().flatten() {
        what.push(' ');
        what.push_str(part);
    }
    what.chars().take(WHAT_CAP).collect()
}

struct Round {
    text: String,
    calls: Vec<kubecortex_llm::ToolCall>,
    stop: Option<StopReason>,
}

async fn one_round(
    input: &TurnInput,
    turns: &[Turn],
    tools: &[kubecortex_llm::ToolDef],
) -> Result<Round, AssistantError> {
    let mut round = Round {
        text: String::new(),
        calls: Vec::new(),
        stop: None,
    };
    let mut stream_error: Option<String> = None;
    let result = input
        .provider
        .stream_turn(turns, tools, &mut |item| match item {
            StreamItem::Text(t) => round.text.push_str(&t),
            StreamItem::ToolCall(c) => round.calls.push(c),
            StreamItem::Done(reason) => round.stop = Some(reason),
            StreamItem::Error(e) => stream_error = Some(e),
            StreamItem::Thinking(_) | StreamItem::Usage(_) => {}
        })
        .await;
    if let Err(e) = result {
        return Err(provider_error(&input.errors, &e));
    }
    if let Some(text) = stream_error {
        let typed = input
            .errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        return Err(typed.unwrap_or_else(|| AssistantError::provider_failed(None, &text)));
    }
    Ok(round)
}

fn outcome(call: &kubecortex_llm::ToolCall, content: String, is_error: bool) -> ToolOutcome {
    ToolOutcome {
        id: call.id.clone(),
        name: call.name.clone(),
        content,
        is_error,
    }
}

struct State {
    log: ReadLog,
    proposals: Vec<(Proposal, Option<i64>)>,
    revisions: BTreeMap<ReleaseRef, i64>,
    calls_made: usize,
    sent: u64,
}

fn failed_step(input: &TurnInput, shared: &TurnShared, what: String, reason: String) {
    shared.step(|s| {
        s.push(ReadStep {
            what,
            state: ReadState::Failed { reason },
        });
    });
    (input.repaint)();
}

async fn run_call(
    input: &TurnInput,
    shared: &TurnShared,
    state: &mut State,
    call: &kubecortex_llm::ToolCall,
) -> ToolOutcome {
    state.calls_made = state.calls_made.saturating_add(1);
    if state.calls_made > MAX_TOOL_CALLS {
        return outcome(
            call,
            "Too many reads in one question. Answer with what you have.".to_owned(),
            true,
        );
    }
    if call.name == PROPOSE_TOOL {
        return propose(input, state, call);
    }
    let Some(tool) = ReadTool::from_name(&call.name) else {
        let what: String = call.name.chars().take(WHAT_CAP).collect();
        failed_step(input, shared, what, "no such read".to_owned());
        return outcome(call, "There is no tool with that name.".to_owned(), true);
    };
    match ReadArgs::parse(&call.arguments) {
        Ok(args) => read_tool(input, shared, state, call, tool, args).await,
        Err(reason) => {
            let what = tool.source_kind().label().to_owned();
            failed_step(input, shared, what, reason.clone());
            outcome(
                call,
                format!("The arguments were not valid: {reason}."),
                true,
            )
        }
    }
}

async fn read_tool(
    input: &TurnInput,
    shared: &TurnShared,
    state: &mut State,
    call: &kubecortex_llm::ToolCall,
    tool: ReadTool,
    args: ReadArgs,
) -> ToolOutcome {
    let what = what_of(tool, &args);
    let mut index = 0;
    shared.step(|s| {
        index = s.len();
        s.push(ReadStep {
            what,
            state: ReadState::Running,
        });
    });
    (input.repaint)();
    let read = if tool == ReadTool::PodLogs && !input.logs_allowed {
        Err(format!(
            "pod logs are not sent from {}: turned off in Settings",
            input.context
        ))
    } else {
        input.reads.read(tool, args, input.context.clone()).await
    };
    let (final_state, out) = match read {
        Ok(read) => {
            let source = state.log.push(
                tool.source_kind(),
                read.target,
                read.label,
                read.freshness,
                read.scope,
                input.clock.now(),
            );
            if let (SourceTarget::Release(release), Some(revision)) =
                (&source.target, read.revision)
            {
                state.revisions.insert(release.clone(), revision);
            }
            let text = render(source.id, source.kind, &read.result);
            state.sent = state.sent.saturating_add(text.len() as u64);
            (ReadState::Done(source), outcome(call, text, false))
        }
        Err(reason) => (
            ReadState::Failed {
                reason: reason.clone(),
            },
            outcome(call, format!("The read failed: {reason}."), true),
        ),
    };
    shared.step(|s| {
        if let Some(step) = s.get_mut(index) {
            step.state = final_state;
        }
    });
    (input.repaint)();
    out
}

fn propose(input: &TurnInput, state: &mut State, call: &kubecortex_llm::ToolCall) -> ToolOutcome {
    if state.proposals.len() >= MAX_PROPOSALS {
        return outcome(call, "Too many proposals in one answer.".to_owned(), true);
    }
    let draft = match ProposalDraft::parse(&call.arguments, &input.context) {
        Ok(draft) => draft,
        Err(reason) => return outcome(call, format!("Not recorded: {reason}."), true),
    };
    let seen = match &draft.kind {
        kubecortex_core::ProposalKind::HelmRollback { release, .. } => {
            match state.revisions.get(release) {
                Some(revision) => Some(*revision),
                None => {
                    return outcome(
                        call,
                        "Not recorded: read this release first, so the proposal is bound to a \
                         revision you saw."
                            .to_owned(),
                        true,
                    );
                }
            }
        }
        kubecortex_core::ProposalKind::DeletePod(_)
        | kubecortex_core::ProposalKind::Scale { .. }
        | kubecortex_core::ProposalKind::Restart(_)
        | kubecortex_core::ProposalKind::Cordon(_)
        | kubecortex_core::ProposalKind::Uncordon(_)
        | kubecortex_core::ProposalKind::Drain(_) => None,
    };
    let id = ProposalId(input.proposal_ids.fetch_add(1, Ordering::SeqCst));
    let proposal = draft.into_proposal(id, input.conversation, &input.context, input.clock.now());
    state.proposals.push((proposal, seen));
    outcome(
        call,
        "Recorded. Nothing runs: the user reviews it and decides.".to_owned(),
        false,
    )
}

/// Runs one turn to its end.
pub(crate) async fn drive(input: TurnInput, shared: &TurnShared) -> Finished {
    let mut turns = input.history.clone();
    turns.push(Turn::User(input.prompt.clone()));
    let tools = all_defs();
    let mut state = State {
        log: ReadLog::default(),
        proposals: Vec::new(),
        revisions: BTreeMap::new(),
        calls_made: 0,
        sent: input.prompt.len() as u64,
    };
    for _ in 0..MAX_ROUNDS {
        // Stop aborts the task only at its next `.await`; a task still running when Stop lands
        // must not start another round (D4, D6).
        if shared.ended() {
            return Err(AssistantError::Cancelled);
        }
        let round = one_round(&input, &turns, &tools).await?;
        match round.stop {
            Some(StopReason::EndTurn) => {
                if round.text.trim().is_empty() {
                    return Err(AssistantError::provider_failed(None, "the reply was empty"));
                }
                return Ok(finish(&input, &state, turns, &round.text, false));
            }
            Some(StopReason::MaxTokens) => {
                // A turn cut off inside a tool call is discarded; text alone is shown as cut off
                // with nothing proposed.
                if round.text.trim().is_empty() || !round.calls.is_empty() {
                    return Err(AssistantError::CutOff);
                }
                state.proposals.clear();
                return Ok(finish(&input, &state, turns, &round.text, true));
            }
            Some(StopReason::ToolUse) => {
                if round.calls.is_empty() {
                    return Err(AssistantError::provider_failed(
                        None,
                        "the model asked for tools and named none",
                    ));
                }
                let mut outcomes = Vec::new();
                for call in &round.calls {
                    outcomes.push(run_call(&input, shared, &mut state, call).await);
                }
                turns.push(Turn::Assistant {
                    text: round.text,
                    tool_calls: round.calls,
                });
                turns.push(Turn::ToolResults(outcomes));
            }
            None => {
                return Err(AssistantError::provider_failed(
                    None,
                    "the reply ended without saying why",
                ));
            }
        }
    }
    Err(AssistantError::RoundLimit)
}

fn finish(input: &TurnInput, state: &State, mut turns: Vec<Turn>, text: &str, cut: bool) -> Done {
    let answer = build_answer(text, &state.log, &input.host, state.sent, cut);
    let keep = input.history.len();
    turns.push(Turn::Assistant {
        text: text.to_owned(),
        tool_calls: Vec::new(),
    });
    Done {
        answer,
        proposals: state.proposals.clone(),
        new_turns: turns.split_off(keep),
    }
}
