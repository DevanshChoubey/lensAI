//! Wave 7 on `Api`: the assistant's session, the keychain, settings, proposal review and the
//! lock. The state lives in [`Wave7`] so `Api` itself grows by one field.
//!
//! Rules this file carries: the model is contacted only by `assistant_send`, `assistant_models`
//! and `assistant_test`, each of which the UI calls on a user action and nothing else calls
//! (D6); a proposal is turned into the same plan a click makes and can go no further here (A4,
//! A10); the lock refuses every send and review and cancels running turns.

use super::{Api, Ticket};
use crate::actions::ActionPlan;
use crate::assistant::{
    ApiKey, AssistantInput, AssistantParts, KeyError, KeyVault, TurnInput, TurnShared, TurnTicket,
    drive,
};
use crate::helm::HelmPlan;
use crate::lock::{Authenticator, SignInOutcome, SignInProof, UnavailableAuthenticator};
use crate::settings::SettingsStore;
use kubecortex_core::{
    AppliedSettings, AssistantError, AssistantSettings, AssistantStatus, ContextId, ConversationId,
    KeyState, KeychainState, LockState, LockWhy, LogsToModel, ModelEntry, Origin, Proposal,
    ProposalId, ProposedAction, ProviderKind, ProviderLabel, Settings, SetupStep, SignInAttempt,
};
use kubecortex_llm::Turn;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

struct Conversation {
    context: ContextId,
    history: Vec<Turn>,
}

/// A proposal the engine made, with what the review checks it against.
struct Registered {
    proposal: Proposal,
    epoch: u64,
    seen_revision: Option<i64>,
}

/// Why a proposal could not be opened for confirmation, or the plan to confirm.
#[derive(Debug)]
pub enum ProposalReview {
    /// A cluster action, prepared exactly as a click prepares it. Its `origin()` names the
    /// assistant. Confirm it with `Api::confirm`.
    Action(ActionPlan),
    /// A Helm rollback, prepared as a click prepares it. Confirm with `Api::run_helm_op`.
    Helm(HelmPlan),
    /// The proposal is on another context than the one open: switch first.
    WrongContext {
        /// The context the proposal is on.
        proposal_context: ContextId,
    },
    /// The release is not at the revision the assistant read. Nothing was prepared.
    Moved {
        /// What changed, for the user.
        reason: String,
    },
    /// Not opened, with the reason: the app is locked, the context changed since it was made,
    /// this session did not make it, or the checks a click makes refused it.
    Refused {
        /// Why, for the user.
        reason: String,
    },
}

/// The state Wave 7 adds to `Api`.
pub(crate) struct Wave7 {
    lock: Arc<Mutex<LockState>>,
    authenticator: Arc<dyn Authenticator>,
    settings: Arc<SettingsStore>,
    assistant: AssistantParts,
    vault: Arc<KeyVault>,
    keychain: Arc<Mutex<KeychainState>>,
    conversations: Arc<Mutex<BTreeMap<ConversationId, Conversation>>>,
    next_conversation: AtomicU64,
    proposal_ids: Arc<AtomicU64>,
    proposals: Arc<Mutex<BTreeMap<ProposalId, Registered>>>,
    turns: Mutex<Vec<Weak<TurnShared>>>,
}

impl Wave7 {
    pub(crate) fn new() -> Self {
        Self {
            lock: Arc::new(Mutex::new(LockState::Unavailable)),
            authenticator: Arc::new(UnavailableAuthenticator),
            settings: Arc::new(SettingsStore::in_memory(Settings::default())),
            assistant: AssistantParts::default(),
            vault: Arc::new(KeyVault::Os),
            keychain: Arc::new(Mutex::new(KeychainState::Unchecked)),
            conversations: Arc::default(),
            next_conversation: AtomicU64::new(1),
            proposal_ids: Arc::new(AtomicU64::new(1)),
            proposals: Arc::default(),
            turns: Mutex::default(),
        }
    }
}

pub(super) fn refused(reason: &str) -> ProposalReview {
    ProposalReview::Refused {
        reason: reason.to_owned(),
    }
}

/// A rollback plan is offered only at the revision the assistant read.
pub(crate) fn bind_revision(plan: HelmPlan, seen: Option<i64>) -> ProposalReview {
    match seen {
        Some(seen) if seen != plan.bound_revision() => ProposalReview::Moved {
            reason: format!(
                "the release is at revision {} now; the assistant read revision {seen}. \
                 Nothing was prepared.",
                plan.bound_revision()
            ),
        },
        Some(_) => ProposalReview::Helm(plan),
        None => refused("the assistant had not read this release"),
    }
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The host part of an endpoint address, without scheme, user info or path; `None` when empty.
fn host_of(endpoint: &str) -> Option<String> {
    let rest = endpoint.split_once("://").map_or(endpoint, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or_default();
    (!authority.is_empty()).then(|| authority.to_owned())
}

fn is_local(host: &str) -> bool {
    let name = if host.starts_with('[') {
        host.split_once(']')
            .map_or(host, |(h, _)| h)
            .trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or_default()
    };
    matches!(name, "localhost" | "127.0.0.1" | "::1")
}

/// The provider's address. The three named providers' default hosts are `pending` provenance:
/// they are written from memory of the providers' docs and checked when A7 builds the client.
fn provider_label(a: &AssistantSettings) -> Option<ProviderLabel> {
    let kind = a.provider?;
    let default = match kind {
        ProviderKind::Anthropic => Some("api.anthropic.com"),
        ProviderKind::OpenAi => Some("api.openai.com"),
        ProviderKind::Gemini => Some("generativelanguage.googleapis.com"),
        ProviderKind::Compatible => None,
    };
    let given = a.endpoint.as_deref().and_then(host_of);
    let host = given.or_else(|| default.map(str::to_owned))?;
    let local = is_local(&host);
    Some(ProviderLabel { kind, host, local })
}

impl Api {
    /// Uses `settings` for the assistant's choices, the protected contexts the lock timer and the
    /// log policy. Without this the defaults, held in memory, apply.
    #[must_use]
    pub fn with_settings(mut self, settings: Arc<SettingsStore>) -> Self {
        self.gate.use_settings(Arc::clone(&settings));
        self.w7.settings = settings;
        self
    }

    /// Uses `authenticator` for the lock; an available one starts the lock `Unlocked`.
    #[must_use]
    pub fn with_authenticator(mut self, authenticator: Arc<dyn Authenticator>) -> Self {
        let state = if authenticator.available() {
            LockState::Unlocked
        } else {
            LockState::Unavailable
        };
        *locked(&self.w7.lock) = state;
        self.w7.authenticator = authenticator;
        self
    }

    /// Uses `parts` as the assistant's model and reads.
    #[must_use]
    pub fn with_assistant(mut self, parts: AssistantParts) -> Self {
        parts.reads.bind(crate::assistant::ReadDeps {
            backend: Arc::clone(&self.backend),
            clock: Arc::clone(&self.clock),
        });
        self.w7.assistant = parts;
        self
    }

    /// Uses `vault` for the API key (the fixtures and tests use an in-memory one).
    #[must_use]
    pub fn with_key_vault(mut self, vault: KeyVault) -> Self {
        self.w7.vault = Arc::new(vault);
        self
    }

    /// The display and watch settings as the engine applies them (rule C5): the screens read
    /// text size and density from here, and the Clusters pane disables the watch reconnect
    /// buttons when this says `Unsupported`.
    pub fn applied_settings(&self) -> AppliedSettings {
        self.w7.settings.settings().applied()
    }

    /// The settings document.
    pub fn settings_store(&self) -> Arc<SettingsStore> {
        Arc::clone(&self.w7.settings)
    }

    /// What the assistant needs before it can answer, or what it will talk to. Worked out from
    /// the settings and the last keychain check; it calls nothing (rule D6).
    pub fn assistant_status(&self) -> AssistantStatus {
        let settings = self.w7.settings.settings();
        let a = &settings.assistant;
        let Some(label) = provider_label(a) else {
            let missing = if a.provider.is_some() {
                vec![SetupStep::SetEndpoint]
            } else {
                vec![SetupStep::ChooseProvider]
            };
            return AssistantStatus::NotConfigured { missing };
        };
        let mut missing = Vec::new();
        let key_needed = !label.local;
        if key_needed {
            match &*locked(&self.w7.keychain) {
                KeychainState::KeySaved => {}
                KeychainState::Unchecked => missing.push(SetupStep::KeychainNotChecked),
                KeychainState::Unavailable { .. } => missing.push(SetupStep::KeychainUnavailable),
                KeychainState::NoKey => missing.push(SetupStep::AddKey),
            }
        }
        if a.model.as_deref().is_none_or(str::is_empty) {
            missing.push(SetupStep::ChooseModel);
        }
        match (&a.model, missing.is_empty()) {
            (Some(model), true) => AssistantStatus::Ready {
                provider: label,
                model: model.clone(),
                key: if key_needed {
                    KeyState::InKeychain
                } else {
                    KeyState::NotNeeded
                },
            },
            (Some(_) | None, _) => AssistantStatus::NotConfigured { missing },
        }
    }

    /// The last keychain check's result.
    pub fn keychain_state(&self) -> KeychainState {
        locked(&self.w7.keychain).clone()
    }

    /// Asks the system whether a keychain is there and holds a key. Never at start-up: the
    /// Settings pane calls it when the user opens the assistant pane, since it can show a
    /// system prompt. Runs off the UI thread.
    pub fn check_keychain(&self) -> Ticket<KeychainState> {
        let vault = Arc::clone(&self.w7.vault);
        let cache = Arc::clone(&self.w7.keychain);
        self.spawn_ticket(tracing::info_span!("check_keychain"), async move {
            let state = tokio::task::spawn_blocking(move || vault.probe())
                .await
                .unwrap_or_else(|_| KeychainState::Unavailable {
                    reason: "the keychain check did not finish".to_owned(),
                });
            *locked(&cache) = state.clone();
            state
        })
    }

    /// Saves `key` in the system keychain. With no keychain nothing is saved or kept (O2).
    pub fn save_key(&self, key: ApiKey) -> Ticket<Result<KeychainState, KeyError>> {
        self.change_key(Some(key))
    }

    /// Removes the saved key.
    pub fn remove_key(&self) -> Ticket<Result<KeychainState, KeyError>> {
        self.change_key(None)
    }

    fn change_key(&self, key: Option<ApiKey>) -> Ticket<Result<KeychainState, KeyError>> {
        let vault = Arc::clone(&self.w7.vault);
        let cache = Arc::clone(&self.w7.keychain);
        self.spawn_ticket(tracing::info_span!("change_key"), async move {
            let saved = key.is_some();
            let done = tokio::task::spawn_blocking(move || match &key {
                Some(key) => vault.save(key),
                None => vault.remove(),
            })
            .await
            .unwrap_or_else(|_| {
                Err(KeyError::Failed {
                    reason: "the keychain call did not finish".to_owned(),
                })
            });
            done.map(|()| {
                let state = if saved {
                    KeychainState::KeySaved
                } else {
                    KeychainState::NoKey
                };
                *locked(&cache) = state.clone();
                state
            })
        })
    }

    /// Asks the assistant. The model is contacted only here, on the user's action (rule D6).
    /// `conversation` continues one (it must be on `context`); `None` starts one. A locked app,
    /// a missing provider and a conversation on another context fail the ticket without a call.
    pub fn assistant_send(
        &self,
        conversation: Option<ConversationId>,
        context: &ContextId,
        input: AssistantInput,
    ) -> TurnTicket {
        let id = conversation.unwrap_or_else(|| {
            ConversationId(self.w7.next_conversation.fetch_add(1, Ordering::SeqCst))
        });
        let fail = |why| TurnTicket::failed(id, why);
        if self.gate.is_locked() {
            return fail(AssistantError::Locked);
        }
        if input.context().is_some_and(|c| c != context) {
            return fail(AssistantError::WrongContext);
        }
        let Some(history) = self.history_for(conversation, id, context) else {
            return fail(AssistantError::WrongContext);
        };
        let Some(provider) = self.w7.assistant.provider.clone() else {
            return fail(AssistantError::NoProvider);
        };
        let settings = self.w7.settings.settings();
        let host = self
            .w7
            .assistant
            .host
            .clone()
            .or_else(|| provider_label(&settings.assistant).map(|l| l.host))
            .unwrap_or_default();
        let turn = TurnInput {
            provider,
            errors: Arc::clone(&self.w7.assistant.errors),
            reads: Arc::clone(&self.w7.assistant.reads),
            context: context.clone(),
            conversation: id,
            history,
            prompt: input.into_prompt(),
            logs_allowed: settings.logs_for(context.as_str()) != LogsToModel::Off,
            host,
            clock: Arc::clone(&self.clock),
            repaint: Arc::clone(&self.repaint),
            proposal_ids: Arc::clone(&self.w7.proposal_ids),
        };
        self.spawn_turn(id, turn).unwrap_or_else(|| {
            fail(AssistantError::provider_failed(
                None,
                "the runtime is stopped",
            ))
        })
    }

    /// What an investigation by the twin needs to talk to the model: the same parts a send uses,
    /// with an engine-written prompt. Only `twin_investigate` calls this, on a user's press
    /// (rule D6). `Err` says why nothing can be sent; nothing was contacted.
    pub(super) fn twin_turn_input(
        &self,
        context: &ContextId,
        conversation: ConversationId,
        prompt: String,
    ) -> Result<TurnInput, AssistantError> {
        if self.gate.is_locked() {
            return Err(AssistantError::Locked);
        }
        let provider = self
            .w7
            .assistant
            .provider
            .clone()
            .ok_or(AssistantError::NoProvider)?;
        let settings = self.w7.settings.settings();
        let host = self
            .w7
            .assistant
            .host
            .clone()
            .or_else(|| provider_label(&settings.assistant).map(|l| l.host))
            .unwrap_or_default();
        Ok(TurnInput {
            provider,
            errors: Arc::clone(&self.w7.assistant.errors),
            reads: Arc::clone(&self.w7.assistant.reads),
            context: context.clone(),
            conversation,
            history: Vec::new(),
            prompt,
            logs_allowed: settings.logs_for(context.as_str()) != LogsToModel::Off,
            host,
            clock: Arc::clone(&self.clock),
            repaint: Arc::clone(&self.repaint),
            proposal_ids: Arc::clone(&self.w7.proposal_ids),
        })
    }

    /// Whether a model is set up and a provider is behind it.
    pub(super) fn model_ready(&self) -> bool {
        self.w7.assistant.provider.is_some()
            && matches!(self.assistant_status(), AssistantStatus::Ready { .. })
    }

    /// A fresh proposal id, from the counter the assistant uses (ids are unique in the app run).
    #[cfg(any(test, feature = "fixtures"))]
    pub(super) fn next_proposal_id(&self) -> ProposalId {
        ProposalId(self.w7.proposal_ids.fetch_add(1, Ordering::SeqCst))
    }

    /// The proposal id counter the assistant uses, shared with the MCP server so ids are unique
    /// in the app run.
    #[cfg(any(unix, test))]
    pub(super) fn proposal_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.w7.proposal_ids)
    }

    /// The history of conversation `id` on `context`, or an empty one for a new conversation
    /// (`given` is `None`); `None` when it does not exist or is on another context.
    fn history_for(
        &self,
        given: Option<ConversationId>,
        id: ConversationId,
        context: &ContextId,
    ) -> Option<Vec<Turn>> {
        let mut all = locked(&self.w7.conversations);
        if given.is_some() {
            return all
                .get(&id)
                .filter(|c| &c.context == context)
                .map(|c| c.history.clone());
        }
        all.insert(
            id,
            Conversation {
                context: context.clone(),
                history: Vec::new(),
            },
        );
        Some(Vec::new())
    }

    fn spawn_turn(&self, id: ConversationId, turn: TurnInput) -> Option<TurnTicket> {
        let handle = self.handle()?;
        let shared = Arc::new(TurnShared::default());
        let epoch = self.gate.epoch(&turn.context);
        let task = {
            let shared = Arc::clone(&shared);
            let conversations = Arc::clone(&self.w7.conversations);
            let registry = Arc::clone(&self.w7.proposals);
            let repaint = Arc::clone(&self.repaint);
            handle.spawn(async move {
                let finished = drive(turn, &shared).await;
                let result = finished.map(|done| {
                    if let Some(c) = locked(&conversations).get_mut(&id) {
                        c.history.extend(done.new_turns);
                    }
                    let mut proposals = Vec::new();
                    for (proposal, seen_revision) in done.proposals {
                        locked(&registry).insert(
                            proposal.id,
                            Registered {
                                proposal: proposal.clone(),
                                epoch,
                                seen_revision,
                            },
                        );
                        proposals.push(proposal);
                    }
                    (done.answer, proposals)
                });
                shared.finish(result);
                repaint();
            })
        };
        shared.set_abort(task.abort_handle());
        let mut turns = locked(&self.w7.turns);
        turns.retain(|t| t.strong_count() > 0);
        turns.push(Arc::downgrade(&shared));
        drop(turns);
        Some(TurnTicket::new(id, shared))
    }

    /// Asks the provider which models it offers, for the Settings picker. A user action (D6).
    pub fn assistant_models(&self) -> Ticket<Result<Vec<ModelEntry>, AssistantError>> {
        let provider = self.w7.assistant.provider.clone();
        let errors = Arc::clone(&self.w7.assistant.errors);
        self.spawn_ticket(tracing::info_span!("assistant_models"), async move {
            let provider = provider.ok_or(AssistantError::NoProvider)?;
            match provider.list_models().await {
                Ok(models) => Ok(models
                    .into_iter()
                    .map(|m| ModelEntry {
                        id: m.id,
                        label: m.display_name,
                    })
                    .collect()),
                Err(e) => Err(crate::assistant::provider_error(&errors, &e)),
            }
        })
    }

    /// Tests the connection with one models request (the Settings "Test" button). A user
    /// action (rule D6).
    pub fn assistant_test(&self) -> Ticket<Result<(), AssistantError>> {
        let provider = self.w7.assistant.provider.clone();
        let errors = Arc::clone(&self.w7.assistant.errors);
        self.spawn_ticket(tracing::info_span!("assistant_test"), async move {
            let provider = provider.ok_or(AssistantError::NoProvider)?;
            provider
                .list_models()
                .await
                .map(|_| ())
                .map_err(|e| crate::assistant::provider_error(&errors, &e))
        })
    }

    /// Opens a proposal for confirmation: the same plan a click makes, with the assistant as its
    /// origin (rule A10). `current` is the context open in the app. Only a proposal this
    /// session's engine made can be reviewed, and not after the lock, a switch of its context
    /// (rule A5) or, for a rollback, a change of revision. The result is a plan, never a change.
    pub fn review_proposal(
        &self,
        proposal: &Proposal,
        current: &ContextId,
    ) -> Ticket<ProposalReview> {
        let span = tracing::info_span!("review_proposal", context = %proposal.context);
        let seen = match self.review_refusal(proposal, current) {
            Ok(seen) => seen,
            Err(review) => return self.spawn_ticket(span, async move { *review }),
        };
        let origin = Origin::Assistant {
            conversation: proposal.conversation,
            proposal: proposal.id,
        };
        match proposal.kind.proposed_action() {
            ProposedAction::Cluster(action, target) => {
                let prepared = self.prepare_from(action, target, origin);
                self.spawn_ticket(span, async move {
                    match prepared.rx.await {
                        Ok(Ok(plan)) => ProposalReview::Action(plan),
                        Ok(Err(e)) => ProposalReview::Refused { reason: e.message },
                        Err(_) => refused("the review did not finish"),
                    }
                })
            }
            ProposedAction::Helm(release, op) => {
                let prepared = self.prepare_helm_from(&release, op, origin);
                self.spawn_ticket(span, async move {
                    match prepared.rx.await {
                        Ok(Ok(plan)) => bind_revision(plan, seen),
                        Ok(Err(e)) => ProposalReview::Refused { reason: e.message },
                        Err(_) => refused("the review did not finish"),
                    }
                })
            }
        }
    }

    /// The checks before anything is prepared; `Ok` carries the revision the assistant saw.
    fn review_refusal(
        &self,
        proposal: &Proposal,
        current: &ContextId,
    ) -> Result<Option<i64>, Box<ProposalReview>> {
        if self.gate.is_locked() {
            return Err(Box::new(refused("the app is locked")));
        }
        let registry = locked(&self.w7.proposals);
        let Some(entry) = registry
            .get(&proposal.id)
            .filter(|e| e.proposal == *proposal)
        else {
            return Err(Box::new(refused(
                "this session's assistant did not make that proposal",
            )));
        };
        if &proposal.context != current {
            return Err(Box::new(ProposalReview::WrongContext {
                proposal_context: proposal.context.clone(),
            }));
        }
        if self.gate.epoch(&proposal.context) != entry.epoch {
            return Err(Box::new(refused(
                "the context or namespace changed after this was proposed, so it is not offered",
            )));
        }
        Ok(entry.seen_revision)
    }

    /// The lock now. Cancels every running assistant turn and makes every change path refuse
    /// until signed in. With no system sign-in this does nothing and returns `Unavailable`.
    pub fn lock(&self, why: LockWhy) -> LockState {
        let mut state = locked(&self.w7.lock);
        if !self.w7.authenticator.available() {
            *state = LockState::Unavailable;
            return *state;
        }
        if state.is_locked() {
            return *state;
        }
        *state = LockState::Locked {
            why,
            at: self.clock.now(),
            attempt: SignInAttempt::None,
        };
        self.gate.set_locked(true);
        let turns = std::mem::take(&mut *locked(&self.w7.turns));
        for shared in turns.iter().filter_map(Weak::upgrade) {
            shared.cancel(AssistantError::Locked);
        }
        drop(state);
        self.twin_abort_all(&AssistantError::Locked);
        *locked(&self.w7.lock)
    }

    /// The lock's state.
    pub fn lock_state(&self) -> LockState {
        *locked(&self.w7.lock)
    }

    /// Asks the system to sign the user in (the lock screen's button). The ticket answers the
    /// new state: `Unlocked`, or `Locked` with what the attempt did. Does nothing when not
    /// locked.
    pub fn request_unlock(&self) -> Ticket<LockState> {
        let state = Arc::clone(&self.w7.lock);
        let authenticator = Arc::clone(&self.w7.authenticator);
        let gate = Arc::clone(&self.gate);
        self.spawn_ticket(tracing::info_span!("request_unlock"), async move {
            let current = *locked(&state);
            let LockState::Locked { why, at, .. } = current else {
                return current;
            };
            let attempt = |attempt| LockState::Locked { why, at, attempt };
            let next = match authenticator.sign_in().await {
                SignInOutcome::Ok(_proof) => {
                    gate.set_locked(false);
                    LockState::Unlocked
                }
                SignInOutcome::Cancelled => attempt(SignInAttempt::Cancelled),
                SignInOutcome::Failed | SignInOutcome::Unavailable => {
                    attempt(SignInAttempt::Failed)
                }
            };
            *locked(&state) = next;
            next
        })
    }

    /// Unlocks with proof the system signed the user in.
    pub fn unlock(&self, _proof: SignInProof) -> LockState {
        let mut state = locked(&self.w7.lock);
        if state.is_locked() {
            self.gate.set_locked(false);
            *state = LockState::Unlocked;
        }
        *state
    }
}
