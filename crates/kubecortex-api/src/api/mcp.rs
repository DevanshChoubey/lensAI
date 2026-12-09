//! The app's side of the MCP server (decision P6): register clients, expose contexts, start and
//! stop the socket, read the indicator, activity and proposals, and review, confirm or decline a
//! proposal. A proposal becomes a plan only here, when the user opens it, through the same
//! prepare call a click makes, with `Origin::Mcp` (rules A4, A10). It runs only on the user's
//! confirmation, through the same confirm call a click makes.

use super::delivery_actions::{DeliveryPlan, DeliveryPrepareError};
use super::wave7::{ProposalReview, bind_revision};
use super::{Api, Ticket};
use crate::actions::{ActionPlan, Confirmation};
use crate::apply::ApplyPlan;
use crate::helm::HelmPlan;
#[cfg(any(unix, test))]
use crate::mcp::state::Deps;
use crate::mcp::state::{Core, locked};
use crate::mcp::{McpError, McpToken, server};
use crate::reads::failure;
#[cfg(any(unix, test))]
use crate::reads::{LiveReads, ReadDeps, ReadSource};
use kubecortex_core::{
    ActionOutcome, ApplyOutcome, ContextId, HelmOutcome, McpActivity, McpChange, McpClientId,
    McpClientRow, McpIndicator, McpOutcome, McpProposal, McpProposalState, Origin, ProposalId,
    QueryError,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A proposal the user opened, prepared exactly as a click prepares it.
#[derive(Debug)]
pub struct McpPlan {
    proposal: ProposalId,
    origin: Origin,
    kind: McpPlanKind,
}

/// The plan inside an [`McpPlan`]: the same plan types the screens confirm.
#[derive(Debug)]
pub enum McpPlanKind {
    /// A cluster action (delete pod, scale, restart, cordon, uncordon, drain).
    Action(ActionPlan),
    /// A Helm rollback or uninstall.
    Helm(HelmPlan),
    /// An edited object's YAML.
    Apply(ApplyPlan),
    /// An Argo CD, Flux or Rollouts action.
    Delivery(DeliveryPlan),
}

impl McpPlan {
    /// The proposal it came from.
    pub fn proposal(&self) -> ProposalId {
        self.proposal
    }

    /// Who proposed it: `Origin::Mcp` with the client.
    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// The plan, for the confirmation dialog.
    pub fn kind(&self) -> &McpPlanKind {
        &self.kind
    }
}

/// What opening a proposal found.
#[derive(Debug)]
pub enum McpReview {
    /// Prepared; show the confirmation for it.
    Ready(Box<McpPlan>),
    /// The proposal is on another context than the one open: switch first.
    WrongContext {
        /// Its context.
        proposal_context: ContextId,
    },
    /// The release moved from the revision the client read. Nothing was prepared.
    Moved {
        /// What changed.
        reason: String,
    },
    /// Not opened, with the reason.
    Refused {
        /// Why.
        reason: String,
    },
}

/// One tool MCP clients are offered, for the settings screen's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpToolInfo {
    /// The name a client calls it by.
    pub name: &'static str,
    /// What it does, as `tools/list` says it.
    pub description: String,
    /// Whether it records a proposal for the user (otherwise it only reads).
    pub proposes: bool,
}

fn refused(reason: &str) -> McpReview {
    McpReview::Refused {
        reason: reason.to_owned(),
    }
}

impl Api {
    /// Registers an MCP client and makes its token. The token is shown to the user once (for
    /// the client's config) and kept only in memory.
    ///
    /// # Errors
    ///
    /// [`McpError::EmptyName`], or [`McpError::Token`] when no random token can be made.
    pub fn mcp_add_client(&self, name: &str) -> Result<(McpClientId, McpToken), McpError> {
        let name: String = name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        if name.is_empty() {
            return Err(McpError::EmptyName);
        }
        let token = McpToken::generate()?;
        let id = self
            .mcp
            .core
            .add_client(name, token.duplicate(), self.clock.now());
        (self.repaint)();
        Ok((id, token))
    }

    /// Gives a client a new token, shown to the user once. The old token stops working at once
    /// and the client's connections close; it connects again with the new one.
    ///
    /// # Errors
    ///
    /// [`McpError::UnknownClient`], or [`McpError::Token`] when no random token can be made.
    pub fn mcp_rotate_token(&self, client: McpClientId) -> Result<McpToken, McpError> {
        let token = McpToken::generate()?;
        let replaced = self
            .mcp
            .core
            .replace_token(client, token.duplicate(), self.clock.now());
        (self.repaint)();
        if replaced {
            Ok(token)
        } else {
            Err(McpError::UnknownClient)
        }
    }

    /// Removes a client: its connections close, its open proposals expire, its token stops
    /// working.
    ///
    /// # Errors
    ///
    /// [`McpError::UnknownClient`].
    pub fn mcp_remove_client(&self, client: McpClientId) -> Result<(), McpError> {
        let removed = self
            .mcp
            .core
            .remove_client(client, "the client was removed");
        (self.repaint)();
        if removed {
            Ok(())
        } else {
            Err(McpError::UnknownClient)
        }
    }

    /// Closes every connection of `client`; it may connect again with its token.
    pub fn mcp_disconnect(&self, client: McpClientId) {
        self.mcp.core.disconnect(Some(client));
        (self.repaint)();
    }

    /// The registered clients, with their open connections and calls.
    pub fn mcp_clients(&self) -> Vec<McpClientRow> {
        self.mcp.core.client_rows()
    }

    /// Exposes `context` to MCP clients, or stops exposing it (its open proposals expire). No
    /// context is exposed until the user exposes it.
    pub fn mcp_set_exposed(&self, context: &ContextId, exposed: bool) {
        let core = &self.mcp.core;
        if exposed {
            locked(&core.exposed).insert(context.clone());
        } else {
            locked(&core.exposed).remove(context);
            locked(&core.registry).expire_where("the context is no longer exposed", |p| {
                p.change.context() == context
            });
        }
        (self.repaint)();
    }

    /// Reads or changes the SRE agent's issues, the ones the MCP issue tools, prompts and
    /// resources serve. The engine writes through this; nothing else holds the book.
    pub fn with_sre_issues<R>(&self, f: impl FnOnce(&mut crate::sre::IssueBook) -> R) -> R {
        f(&mut locked(&self.mcp.core.issues))
    }

    /// The exposed contexts, sorted.
    pub fn mcp_exposed(&self) -> Vec<ContextId> {
        locked(&self.mcp.core.exposed).iter().cloned().collect()
    }

    /// Every tool MCP clients are offered, in the order `tools/list` gives them. Empty where the
    /// server cannot run (no Unix sockets).
    #[cfg(any(unix, test))]
    pub fn mcp_tools() -> Vec<McpToolInfo> {
        crate::mcp::tools::McpTool::all()
            .into_iter()
            .map(|t| McpToolInfo {
                name: t.name(),
                description: t.description(),
                proposes: !t.read_only(),
            })
            .collect()
    }

    /// Every tool MCP clients are offered: none, the server cannot run here.
    #[cfg(not(any(unix, test)))]
    pub fn mcp_tools() -> Vec<McpToolInfo> {
        Vec::new()
    }

    /// Where the socket goes under the user's runtime directory.
    pub fn mcp_default_socket(runtime_dir: &Path) -> PathBuf {
        server::default_socket(runtime_dir)
    }

    /// Where the server's socket goes: under the runtime directory the dock's terminals use
    /// (`XDG_RUNTIME_DIR`, else the temporary directory). Nothing is made until it starts.
    pub fn mcp_socket(&self) -> PathBuf {
        let config = self
            .local_terminal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let env = config.environment_or_process();
        let plan = crate::terminal::LocalPlan::resolve(&config, &env, ContextId(String::new()));
        server::default_socket(&plan.runtime_dir)
    }

    /// Starts the server on `socket` (a user action only; it is off by default).
    ///
    /// # Errors
    ///
    /// [`McpError`] when it is running, the socket cannot be made, or the platform has no Unix
    /// sockets. The reason is also the indicator's `Failed` state.
    pub fn mcp_start(&self, socket: &Path) -> Result<PathBuf, McpError> {
        let started = self.mcp_listen(socket);
        if let Err(e) = &started {
            locked(&self.mcp.core.listening).failed = Some(e.to_string());
        }
        (self.repaint)();
        started
    }

    #[cfg(unix)]
    fn mcp_listen(&self, socket: &Path) -> Result<PathBuf, McpError> {
        let handle = self.handle().ok_or(McpError::NoRuntime)?;
        let mut listening = locked(&self.mcp.core.listening);
        if listening.accept.is_some() {
            return Err(McpError::AlreadyRunning);
        }
        let listener = server::bind(socket)?;
        let owner = match server::owner_of(socket) {
            Ok(owner) => owner,
            Err(e) => {
                server::remove_socket(socket);
                return Err(e);
            }
        };
        let deps = Arc::new(self.mcp_deps());
        let task = handle.spawn(server::accept_loop(deps, listener, owner));
        listening.accept = Some(task.abort_handle());
        listening.socket = Some(socket.to_path_buf());
        listening.failed = None;
        tracing::info!("mcp server started");
        Ok(socket.to_path_buf())
    }

    /// No Unix sockets here: the server does not start, and says why (rule A1). It is never
    /// offered over TCP instead (rule D6).
    #[cfg(not(unix))]
    fn mcp_listen(&self, _socket: &Path) -> Result<PathBuf, McpError> {
        Err(McpError::Unsupported)
    }

    /// Stops the server: the socket is removed, every connection closes and every open proposal
    /// expires. Returns whether it was running.
    pub fn mcp_stop(&self) -> bool {
        let was = self.mcp.stop();
        locked(&self.mcp.core.registry).expire_where("the MCP server was stopped", |_| true);
        (self.repaint)();
        was
    }

    /// The status bar's indicator.
    pub fn mcp_indicator(&self) -> McpIndicator {
        let core = &self.mcp.core;
        let listening = locked(&core.listening);
        match (&listening.socket, &listening.failed) {
            (Some(socket), _) => McpIndicator::Listening {
                socket: socket.clone(),
                connected: core.connection_count(),
                exposed: locked(&core.exposed).len(),
                pending: self
                    .mcp_proposals()
                    .iter()
                    .filter(|p| p.state.is_open())
                    .count(),
            },
            (None, Some(reason)) => McpIndicator::Failed {
                reason: reason.clone(),
            },
            (None, None) => McpIndicator::Off,
        }
    }

    /// The activity log, newest first.
    pub fn mcp_activity(&self) -> Vec<McpActivity> {
        locked(&self.mcp.core.activity).list()
    }

    /// Every proposal, newest first, with expiry applied now.
    pub fn mcp_proposals(&self) -> Vec<McpProposal> {
        let mut registry = locked(&self.mcp.core.registry);
        registry.refresh(self.clock.now(), |c| self.gate.epoch(c));
        registry.list()
    }

    /// Declines a proposal; the client's poll then says so. Returns whether it was open.
    pub fn decline_mcp_proposal(&self, proposal: ProposalId, reason: &str) -> bool {
        let state = McpProposalState::Declined {
            reason: reason.chars().take(500).collect(),
        };
        let changed = locked(&self.mcp.core.registry).set_state(proposal, state);
        (self.repaint)();
        changed
    }

    /// Puts a proposal the user opened and closed without answering back to pending.
    pub fn return_mcp_proposal(&self, proposal: ProposalId) -> bool {
        let mut registry = locked(&self.mcp.core.registry);
        let in_review = registry
            .get(proposal)
            .is_some_and(|e| e.proposal.state == McpProposalState::InReview);
        in_review && registry.set_state(proposal, McpProposalState::Pending)
    }

    /// What a session reads through. Sessions run only over the Unix socket (and in tests).
    #[cfg(any(unix, test))]
    pub(super) fn mcp_deps(&self) -> Deps {
        let reads = Arc::new(LiveReads::default());
        reads.bind(ReadDeps {
            backend: Arc::clone(&self.backend),
            clock: Arc::clone(&self.clock),
        });
        Deps {
            core: Arc::clone(&self.mcp.core),
            backend: Arc::clone(&self.backend),
            clock: Arc::clone(&self.clock),
            gate: Arc::clone(&self.gate),
            proposal_ids: self.proposal_counter(),
            settings: self.settings_store(),
            reads,
            repaint: Arc::clone(&self.repaint),
        }
    }

    /// Runs one MCP session over `stream` on the runtime, as an accepted socket would.
    #[cfg(test)]
    pub(super) fn mcp_session_over<S>(&self, stream: S)
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + 'static,
    {
        let deps = Arc::new(self.mcp_deps());
        if let Some(handle) = self.handle() {
            let _detached = handle.spawn(crate::mcp::session::serve(deps, stream));
        }
    }

    /// Registers a client with a known token, for tests.
    #[cfg(test)]
    pub(super) fn mcp_add_client_with(&self, name: &str, token: &str) -> McpClientId {
        self.mcp
            .core
            .add_client(name.to_owned(), McpToken::for_test(token), self.clock.now())
    }
}

/// The review checks before anything is prepared; `Ok` is the entry's change, client and
/// revision.
fn review_checks(
    core: &Core,
    proposal: ProposalId,
    current: &ContextId,
    epoch_of: impl Fn(&ContextId) -> u64,
    is_production: impl Fn(&ContextId) -> bool,
    now: std::time::SystemTime,
) -> Result<(McpChange, McpClientId, Option<i64>), McpReview> {
    let mut registry = locked(&core.registry);
    registry.refresh(now, &epoch_of);
    let Some(entry) = registry.get(proposal).cloned() else {
        return Err(refused("no MCP client made that proposal"));
    };
    if !entry.proposal.state.is_open() {
        return Err(refused(&format!(
            "it is {} and can no longer be confirmed",
            entry.proposal.state.label()
        )));
    }
    let context = entry.proposal.change.context();
    if context != current {
        return Err(McpReview::WrongContext {
            proposal_context: context.clone(),
        });
    }
    if epoch_of(context) != entry.epoch {
        return Err(refused(
            "the context or namespace changed after it was proposed",
        ));
    }
    if is_production(context) {
        registry.make_draft(proposal);
        return Err(refused(kubecortex_core::PRODUCTION_IS_PR_ONLY));
    }
    registry.set_state(proposal, McpProposalState::InReview);
    Ok((
        entry.proposal.change,
        entry.proposal.client,
        entry.seen_revision,
    ))
}

impl Api {
    /// Opens an MCP proposal for confirmation: the same plan a click makes, with the client as
    /// its origin (rule A10). `current` is the context open in the app. Nothing runs here.
    pub fn review_mcp_proposal(
        &self,
        proposal: ProposalId,
        current: &ContextId,
    ) -> Ticket<McpReview> {
        let span = tracing::info_span!("review_mcp_proposal", proposal = proposal.0);
        if self.gate.is_locked() {
            return self.spawn_ticket(span, async { refused("the app is locked") });
        }
        let checked = review_checks(
            &self.mcp.core,
            proposal,
            current,
            |c| self.gate.epoch(c),
            |c| self.gate.is_protected(c),
            self.clock.now(),
        );
        let (change, client, seen) = match checked {
            Ok(c) => c,
            Err(review) => return self.spawn_ticket(span, async move { review }),
        };
        let origin = Origin::Mcp { client, proposal };
        let core = Arc::clone(&self.mcp.core);
        let wrap = move |kind: McpPlanKind| McpPlan {
            proposal,
            origin,
            kind,
        };
        let prepared = self.prepare_mcp(change, origin, seen);
        self.spawn_ticket(span, async move {
            let review = match prepared.await {
                Prepared::Plan(kind) => McpReview::Ready(Box::new(wrap(*kind))),
                Prepared::Moved(reason) => McpReview::Moved { reason },
                Prepared::Refused(reason) => McpReview::Refused { reason },
            };
            if let McpReview::Moved { reason } | McpReview::Refused { reason } = &review {
                // Not offered: the client's poll says why, and it cannot be opened again.
                let expired = McpProposalState::Expired {
                    reason: format!("not offered for confirmation: {reason}"),
                };
                locked(&core.registry).set_state(proposal, expired);
            }
            review
        })
    }

    /// Confirms an opened proposal through the confirm call a click makes, and records how it
    /// ended for the client's poll.
    pub fn confirm_mcp(&self, plan: McpPlan, confirmation: Confirmation) -> Ticket<McpOutcome> {
        let span = tracing::info_span!("confirm_mcp", proposal = plan.proposal.0);
        let proposal = plan.proposal;
        if let Some(reason) = self.mcp_confirm_refusal(proposal) {
            return self.spawn_ticket(span, async { McpOutcome::Cancelled { reason } });
        }
        let core = Arc::clone(&self.mcp.core);
        let running = self.run_mcp(plan.kind, confirmation);
        self.spawn_ticket(span, async move {
            let outcome = running.await;
            let state = McpProposalState::Confirmed {
                outcome: outcome.clone(),
            };
            locked(&core.registry).set_state(proposal, state);
            outcome
        })
    }

    /// [`Api::confirm_mcp`] for a cluster action, answering with the action's own outcome, as
    /// `Api::confirm` does for a click, so the confirmation dialog reports it in the same words.
    /// The client's poll gets the same result. A plan of another kind is not run: the answer is
    /// `Cancelled` and the proposal goes back to pending.
    pub fn confirm_mcp_action(
        &self,
        plan: McpPlan,
        confirmation: Confirmation,
    ) -> Ticket<ActionOutcome> {
        let span = tracing::info_span!("confirm_mcp_action", proposal = plan.proposal.0);
        let proposal = plan.proposal;
        let McpPlanKind::Action(action) = plan.kind else {
            self.return_mcp_proposal(proposal);
            return self.spawn_ticket(span, async {
                ActionOutcome::Cancelled {
                    reason: "this proposal is not a cluster action; nothing was sent".to_owned(),
                }
            });
        };
        if let Some(reason) = self.mcp_confirm_refusal(proposal) {
            return self.spawn_ticket(span, async { ActionOutcome::Cancelled { reason } });
        }
        let core = Arc::clone(&self.mcp.core);
        let running = self.confirm(action, confirmation);
        self.spawn_ticket(span, async move {
            let outcome = answer(running).await.unwrap_or_else(|| {
                ActionOutcome::Failed(QueryError {
                    kind: kubecortex_core::QueryErrorKind::Other,
                    target: kubecortex_core::Target {
                        context: ContextId(String::new()),
                        namespace: None,
                        kind: "Action".to_owned(),
                        name: None,
                    },
                    message: "the run did not report how it ended".to_owned(),
                })
            });
            let state = McpProposalState::Confirmed {
                outcome: from_action(outcome.clone()),
            };
            locked(&core.registry).set_state(proposal, state);
            outcome
        })
    }

    /// Why an opened proposal may not run now: it is no longer in review, or its context is
    /// production (checked live: marked production after review, it never runs and becomes a
    /// pull request draft; owner decision 2026-11-30). `None` when it may run.
    fn mcp_confirm_refusal(&self, proposal: ProposalId) -> Option<String> {
        let mut registry = locked(&self.mcp.core.registry);
        registry.refresh(self.clock.now(), |c| self.gate.epoch(c));
        let entry = registry.get(proposal);
        let in_review = entry.is_some_and(|e| e.proposal.state == McpProposalState::InReview);
        let production = entry.is_some_and(|e| self.gate.is_protected(e.proposal.change.context()));
        if in_review && production {
            registry.make_draft(proposal);
        }
        if production {
            return Some(kubecortex_core::PRODUCTION_IS_PR_ONLY.to_owned());
        }
        if !in_review {
            return Some(
                "the proposal expired before it was confirmed; nothing was sent".to_owned(),
            );
        }
        None
    }
}

/// What preparing a proposal gave.
enum Prepared {
    Plan(Box<McpPlanKind>),
    Moved(String),
    Refused(String),
}

type Waiting<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send>>;

async fn answer<T>(ticket: Ticket<T>) -> Option<T> {
    ticket.rx.await.ok()
}

fn from_query<T>(
    got: Option<Result<T, QueryError>>,
    kind: impl FnOnce(T) -> McpPlanKind,
) -> Prepared {
    match got {
        Some(Ok(plan)) => Prepared::Plan(Box::new(kind(plan))),
        Some(Err(e)) => Prepared::Refused(e.message),
        None => Prepared::Refused("the review did not finish".to_owned()),
    }
}

fn from_delivery(got: Option<Result<DeliveryPlan, DeliveryPrepareError>>) -> Prepared {
    match got {
        Some(Ok(plan)) => Prepared::Plan(Box::new(McpPlanKind::Delivery(plan))),
        Some(Err(e)) => Prepared::Refused(e.to_string()),
        None => Prepared::Refused("the review did not finish".to_owned()),
    }
}

impl Api {
    fn prepare_mcp(
        &self,
        change: McpChange,
        origin: Origin,
        seen: Option<i64>,
    ) -> Waiting<Prepared> {
        match change {
            McpChange::Cluster { action, target } => {
                let t = self.prepare_from(action, target, origin);
                Box::pin(async move { from_query(answer(t).await, McpPlanKind::Action) })
            }
            McpChange::Helm { release, op } => {
                let t = self.prepare_helm_from(&release, op, origin);
                Box::pin(async move {
                    match answer(t).await {
                        Some(Ok(plan)) => match bind_revision(plan, seen) {
                            ProposalReview::Helm(plan) => {
                                Prepared::Plan(Box::new(McpPlanKind::Helm(plan)))
                            }
                            ProposalReview::Moved { reason } => Prepared::Moved(reason),
                            ProposalReview::Refused { reason } => Prepared::Refused(reason),
                            ProposalReview::Action(_) | ProposalReview::WrongContext { .. } => {
                                Prepared::Refused("the release could not be bound".to_owned())
                            }
                        },
                        Some(Err(e)) => Prepared::Refused(e.message),
                        None => Prepared::Refused("the review did not finish".to_owned()),
                    }
                })
            }
            McpChange::EditYaml { target, yaml } => {
                let t = self.prepare_apply(target, yaml);
                Box::pin(async move { from_query(answer(t).await, McpPlanKind::Apply) })
            }
            McpChange::ArgoRefresh { app, kind } => {
                let t = self.prepare_argo_refresh(&app.context, &app.namespace, &app.name, kind);
                Box::pin(async move { from_delivery(answer(t).await) })
            }
            McpChange::ArgoSync { app, options } => {
                let t = self.prepare_argo_sync(&app.context, &app.namespace, &app.name, options);
                Box::pin(async move { from_delivery(answer(t).await) })
            }
            McpChange::FluxReconcile { kind, object } => {
                let t = self.prepare_flux_reconcile(
                    &object.context,
                    kind,
                    &object.namespace,
                    &object.name,
                );
                Box::pin(async move { from_delivery(answer(t).await) })
            }
            McpChange::FluxSuspend { kind, object } => {
                let t = self.prepare_flux_suspend(
                    &object.context,
                    kind,
                    &object.namespace,
                    &object.name,
                );
                Box::pin(async move { from_delivery(answer(t).await) })
            }
            McpChange::FluxResume { kind, object } => {
                let t = self.prepare_flux_resume(
                    &object.context,
                    kind,
                    &object.namespace,
                    &object.name,
                );
                Box::pin(async move { from_delivery(answer(t).await) })
            }
            McpChange::Rollout { action, rollout } => {
                let t = self.prepare_rollout(
                    &rollout.context,
                    &rollout.namespace,
                    &rollout.name,
                    action,
                );
                Box::pin(async move { from_delivery(answer(t).await) })
            }
        }
    }

    fn run_mcp(&self, kind: McpPlanKind, confirmation: Confirmation) -> Waiting<McpOutcome> {
        let lost = || McpOutcome::Failed {
            reason: "the run did not report how it ended".to_owned(),
        };
        match kind {
            McpPlanKind::Action(plan) => {
                let t = self.confirm(plan, confirmation);
                Box::pin(async move { answer(t).await.map_or_else(lost, from_action) })
            }
            McpPlanKind::Delivery(plan) => {
                let t = self.confirm_delivery(plan, confirmation);
                Box::pin(async move { answer(t).await.map_or_else(lost, from_action) })
            }
            McpPlanKind::Helm(plan) => {
                let t = self.run_helm_op(plan, confirmation);
                Box::pin(async move { answer(t).await.map_or_else(lost, from_helm) })
            }
            McpPlanKind::Apply(plan) => {
                let t = self.apply(plan, confirmation);
                Box::pin(async move { answer(t).await.map_or_else(lost, from_apply) })
            }
        }
    }
}

fn from_action(outcome: ActionOutcome) -> McpOutcome {
    match outcome {
        ActionOutcome::Done { summary } => McpOutcome::Done { summary },
        ActionOutcome::Conflict { message, .. } => McpOutcome::Conflict { message },
        ActionOutcome::Cancelled { reason } => McpOutcome::Cancelled { reason },
        ActionOutcome::Partial { done, remaining } => McpOutcome::Partial { done, remaining },
        ActionOutcome::Failed(e) => McpOutcome::Failed {
            reason: failure(&e),
        },
    }
}

fn from_helm(outcome: HelmOutcome) -> McpOutcome {
    match outcome {
        HelmOutcome::Done { summary, .. } => McpOutcome::Done { summary },
        HelmOutcome::Conflict(c) => McpOutcome::Conflict {
            message: format!(
                "the release is at revision {} now; revision {} was confirmed. Nothing ran.",
                c.now, c.bound
            ),
        },
        HelmOutcome::Cancelled { reason } => McpOutcome::Cancelled { reason },
        HelmOutcome::Failed { error, .. } => McpOutcome::Failed {
            reason: failure(&error),
        },
    }
}

/// The conflict's YAML of the object now is not passed on: it is the cluster's text (rule D7).
fn from_apply(outcome: ApplyOutcome) -> McpOutcome {
    match outcome {
        ApplyOutcome::Done { summary } => McpOutcome::Done { summary },
        ApplyOutcome::Conflict(_) => McpOutcome::Conflict {
            message: "the object changed after it was shown; nothing was written".to_owned(),
        },
        ApplyOutcome::Cancelled { reason } => McpOutcome::Cancelled { reason },
        ApplyOutcome::Failed(e) => McpOutcome::Failed {
            reason: failure(&e),
        },
    }
}
