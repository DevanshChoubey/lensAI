//! Wave 7 on `Api`: settings, proposal revision binding and the lock. The state lives in
//! [`Wave7`] so `Api` itself grows by one field.
//!
//! Rules this file carries: a Helm proposal is offered only at the revision it read (A4, A10);
//! the lock refuses every change path until signed in.

use super::{Api, Ticket};
use crate::actions::ActionPlan;
use crate::helm::HelmPlan;
use crate::lock::{Authenticator, SignInOutcome, SignInProof, UnavailableAuthenticator};
use crate::settings::SettingsStore;
use kubecortex_capability::audit::{AuditSink, NoopAudit};
use kubecortex_core::{AppliedSettings, ContextId, LockState, LockWhy, Settings, SignInAttempt};
#[cfg(any(unix, test))]
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, PoisonError};

/// Why a proposal could not be opened for confirmation, or the plan to confirm.
#[derive(Debug)]
pub enum ProposalReview {
    /// A cluster action, prepared exactly as a click prepares it. Confirm it with `Api::confirm`.
    Action(ActionPlan),
    /// A Helm rollback, prepared as a click prepares it. Confirm with `Api::run_helm_op`.
    Helm(HelmPlan),
    /// The proposal is on another context than the one open: switch first.
    WrongContext {
        /// The context the proposal is on.
        proposal_context: ContextId,
    },
    /// The release is not at the revision the proposal read. Nothing was prepared.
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
    /// The durable record of the few changes the app makes to its own protections (rule A11).
    pub(super) audit: Arc<dyn AuditSink>,
    #[cfg(any(unix, test))]
    proposal_ids: Arc<AtomicU64>,
}

impl Wave7 {
    pub(crate) fn new() -> Self {
        Self {
            lock: Arc::new(Mutex::new(LockState::Unavailable)),
            authenticator: Arc::new(UnavailableAuthenticator),
            settings: Arc::new(SettingsStore::in_memory(Settings::default())),
            audit: Arc::new(NoopAudit),
            #[cfg(any(unix, test))]
            proposal_ids: Arc::new(AtomicU64::new(1)),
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
                "the release is at revision {} now; the proposal read revision {seen}. \
                 Nothing was prepared.",
                plan.bound_revision()
            ),
        },
        Some(_) => ProposalReview::Helm(plan),
        None => refused("the proposal did not read this release"),
    }
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Api {
    /// Uses `settings` for the protected contexts, the lock timer and the display settings.
    /// Without this the defaults, held in memory, apply.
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

    /// Uses `audit` for the durable record of turning production off (rule A11). Without this
    /// nothing is recorded.
    #[must_use]
    pub fn with_audit(mut self, audit: Arc<dyn AuditSink>) -> Self {
        self.w7.audit = audit;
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

    /// The proposal id counter, shared with the MCP server so ids are unique in the app run.
    #[cfg(any(unix, test))]
    pub(super) fn proposal_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.w7.proposal_ids)
    }

    /// The lock now. Makes every change path refuse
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
        *state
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
