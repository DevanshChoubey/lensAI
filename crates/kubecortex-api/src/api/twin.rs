//! The twin on `Api` (Wave 8): status, start and pause, findings, incidents, investigations,
//! review and decline, memory and policies. The state lives in `TwinState`, so `Api` grows by one
//! field. The twin's logic is in `crate::twin`; this file is the public surface.
//!
//! Rules this file carries: **`twin_investigate` is the only function here that can reach a
//! model, and the UI calls it only on a user's press (D6)**; a proposal goes no further than a
//! plan a person must confirm, with `Origin::Twin` (A4, A10); nothing here confirms a plan or
//! holds a `Confirmation`; every number the screens draw is made here (C5).

use super::wave7::{bind_revision, refused};
use super::{Api, ProposalReview, Ticket};
use crate::assistant::{TurnShared, drive};
#[cfg(any(test, feature = "fixtures"))]
use crate::twin::TwinSeed;
use crate::twin::{Checked, Engine, InvestigationTicket, TwinStore, TwinTick, locked};
use kubecortex_core::{
    ActivityEntry, ActivityFilter, ApprovalRecord, AssistantError, BoundTo, ContextId,
    ConversationId, Coverage, Fact, FindingFilter, GapWhy, Incident, IncidentId,
    InvestigationError, Landing, LandingOutcome, MemoryKey, MemorySnapshot, NamespaceResult,
    Origin, PolicyChange, ProposedAction, Runbook, Subject, TwinError, TwinFindings, TwinPolicy,
    TwinRun, TwinView, WatchGap,
};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Writes down what happened to a twin-origin plan after the user confirmed it.
pub(super) struct Recorder {
    data: Arc<Mutex<crate::twin::TwinData>>,
    clock: Arc<dyn kubecortex_core::Clock>,
    incident: IncidentId,
    bound: BoundTo,
}

impl Recorder {
    pub(super) fn record(&self, ended: &crate::twin::Ended) {
        crate::twin::record_outcome(
            &mut locked(&self.data),
            self.incident,
            self.clock.now(),
            self.bound.clone(),
            ended,
        );
    }
}

impl Api {
    /// Uses the fixture twin `seed` in place of detectors (step 0). Proposals in the seed are
    /// registered as this session's, bound to the current context epoch (rule A5).
    #[cfg(any(test, feature = "fixtures"))]
    #[must_use]
    pub fn with_twin_seed(mut self, seed: TwinSeed) -> Self {
        let TwinSeed {
            mut data, marks, ..
        } = seed;
        let ids: Vec<IncidentId> = data.incidents.keys().copied().collect();
        for id in ids {
            let Some(held) = data
                .incidents
                .get_mut(&id)
                .and_then(|i| i.proposal.as_mut())
            else {
                continue;
            };
            held.proposal.id = self.next_proposal_id();
            let rev = match &held.proposal.kind {
                kubecortex_core::ProposalKind::HelmRollback { .. } => Some(15),
                kubecortex_core::ProposalKind::DeletePod(_)
                | kubecortex_core::ProposalKind::Scale { .. }
                | kubecortex_core::ProposalKind::Restart(_)
                | kubecortex_core::ProposalKind::Cordon(_)
                | kubecortex_core::ProposalKind::Uncordon(_)
                | kubecortex_core::ProposalKind::Drain(_) => None,
            };
            data.registry.insert(
                held.proposal.id,
                crate::twin::Registered {
                    proposal: held.proposal.clone(),
                    incident: id,
                    epoch: self.gate.epoch(&held.proposal.context),
                    seen_revision: rev,
                },
            );
        }
        *locked(&self.tw.data) = data;
        *locked(&self.tw.marks) = marks;
        self.tw.engine = Engine::Fixture;
        self
    }

    /// Keeps the twin's files in `dir` (created if missing) and reads what is there. A file that
    /// cannot be read becomes an issue on Twin home and is never overwritten.
    ///
    /// # Errors
    ///
    /// [`TwinError::Store`] when the directory cannot be created.
    pub fn with_twin_store(mut self, dir: &Path) -> Result<Self, TwinError> {
        let (store, loaded) = TwinStore::open(dir)?;
        {
            let mut data = locked(&self.tw.data);
            data.issues = loaded.issues;
            if !loaded.incidents.is_empty() {
                data.incidents = loaded.incidents.into_iter().map(|i| (i.id, i)).collect();
            }
            if !loaded.findings.is_empty() {
                data.findings = loaded
                    .findings
                    .into_iter()
                    .map(|f| (f.key.clone(), f))
                    .collect();
            }
            if loaded.memory != MemorySnapshot::default() {
                data.memory = loaded.memory;
            }
            if !loaded.activity.is_empty() {
                let mut activity = loaded.activity;
                activity.reverse();
                data.activity = activity;
            }
            let _ = (&store, &mut *data);
        }
        self.tw.store = Some(Arc::new(Mutex::new(store)));
        Ok(self)
    }

    pub(super) fn twin_recorder(&self, origin: Origin, bound: BoundTo) -> Option<Recorder> {
        match origin {
            Origin::Twin { incident } => Some(Recorder {
                data: Arc::clone(&self.tw.data),
                clock: Arc::clone(&self.clock),
                incident,
                bound,
            }),
            Origin::User | Origin::Assistant { .. } | Origin::Mcp { .. } => None,
        }
    }

    /// Ends every running investigation (pause, lock): nothing is written for them.
    pub(super) fn twin_abort_all(&self, why: &AssistantError) {
        self.tw.cancel_runs(why);
        let now = self.clock.now();
        let mut data = locked(&self.tw.data);
        let running: Vec<IncidentId> = data.investigating.keys().copied().collect();
        for id in running {
            crate::twin::abort(&mut data, id, now, why, "");
        }
    }

    /// The runner's tick: runs the detectors once when the twin is running. Holds no provider.
    pub fn twin_tick(&self) -> bool {
        self.twin_tick_handle().run()
    }

    /// The tick type, for the runner to own.
    pub fn twin_tick_handle(&self) -> TwinTick {
        TwinTick::new(
            Arc::clone(&self.tw.data),
            Arc::clone(&self.clock),
            Arc::clone(&self.repaint),
        )
    }

    /// What Twin home and the chrome draw: the one badge, the conditions, the rail count, the
    /// meters, the shift summary. Calls nothing (rule D6).
    pub fn twin_status(&self) -> TwinView {
        let data = locked(&self.tw.data);
        crate::twin::build_view(
            &data,
            self.assistant_status(),
            self.model_ready(),
            self.clock.now(),
        )
    }

    fn unless_not_built(&self) -> Result<(), TwinError> {
        match self.tw.engine {
            #[cfg(any(test, feature = "fixtures"))]
            Engine::Fixture => Ok(()),
            Engine::NotBuilt => Err(TwinError::not_built()),
        }
    }

    /// Start (once per session, O2): watches the contexts marked as watched and runs every
    /// detector once. Contacts no model (rule D6).
    ///
    /// # Errors
    ///
    /// `Unsupported` when the detectors are not built (a real cluster, until A8 and B8).
    pub fn twin_start(&self) -> Result<TwinView, TwinError> {
        self.unless_not_built()?;
        let now = self.clock.now();
        {
            let mut data = locked(&self.tw.data);
            match data.run {
                TwinRun::Running => {}
                TwinRun::NotStarted | TwinRun::Paused => {
                    close_gap(&mut data, now);
                    data.run = TwinRun::Running;
                    data.last_ran = Some(now);
                    let c = first_context(&data);
                    data.note(
                        now,
                        Subject::Local,
                        kubecortex_core::ActivityKind::Did,
                        &c,
                        None,
                        "You started the twin. Every detector ran once.",
                    );
                }
            }
        }
        self.tw.persist();
        (self.repaint)();
        Ok(self.twin_status())
    }

    /// Pause: nothing is watched, detected or investigated; a running investigation is cancelled
    /// and writes nothing.
    ///
    /// # Errors
    ///
    /// `Refused` when the twin was never started.
    pub fn twin_pause(&self) -> Result<TwinView, TwinError> {
        self.unless_not_built()?;
        let now = self.clock.now();
        {
            let mut data = locked(&self.tw.data);
            match data.run {
                TwinRun::NotStarted => {
                    return Err(TwinError::Refused {
                        reason: "the twin has not been started".to_owned(),
                    });
                }
                TwinRun::Paused => {
                    return Ok(crate::twin::build_view(
                        &data,
                        self.assistant_status(),
                        self.model_ready(),
                        now,
                    ));
                }
                TwinRun::Running => {}
            }
            data.run = TwinRun::Paused;
            data.paused_at = Some(now);
            let c = first_context(&data);
            data.note(
                now,
                Subject::Local,
                kubecortex_core::ActivityKind::Did,
                &c,
                None,
                "You paused the twin.",
            );
        }
        self.twin_abort_all(&AssistantError::Cancelled);
        self.tw.persist();
        (self.repaint)();
        Ok(self.twin_status())
    }

    /// Resume after Pause: re-lists, runs every detector once and records the gap.
    ///
    /// # Errors
    ///
    /// `Refused` when the twin was never started (use Start).
    pub fn twin_resume(&self) -> Result<TwinView, TwinError> {
        self.unless_not_built()?;
        if locked(&self.tw.data).run == TwinRun::NotStarted {
            return Err(TwinError::Refused {
                reason: "the twin has not been started: press Start".to_owned(),
            });
        }
        self.twin_start()
    }

    /// The findings, sorted (rule A7), with their freshness; `current` is false while the twin is
    /// not running or a context is stale.
    pub fn twin_findings(&self, filter: &FindingFilter) -> TwinFindings {
        crate::twin::list_findings(&locked(&self.tw.data), filter)
    }

    /// "What was checked": per context and namespace. While the twin is paused or not started
    /// nothing is shown as checked.
    pub fn twin_coverage(&self) -> Vec<Coverage> {
        let data = locked(&self.tw.data);
        let idle = crate::twin::idle_reason(data.run);
        data.coverage
            .iter()
            .cloned()
            .map(|mut c| {
                if let Some(reason) = &idle {
                    for row in &mut c.namespaces {
                        if row.result == NamespaceResult::Checked {
                            row.result = NamespaceResult::NotChecked(reason.clone());
                        }
                    }
                }
                c
            })
            .collect()
    }

    /// Every incident, open and closed: highest severity first, then oldest first.
    pub fn twin_incidents(&self) -> Vec<Incident> {
        let mut list: Vec<Incident> = locked(&self.tw.data).incidents.values().cloned().collect();
        list.sort_by(|a, b| {
            b.severity
                .cmp(&a.severity)
                .then_with(|| a.opened.cmp(&b.opened))
                .then_with(|| a.id.cmp(&b.id))
        });
        list
    }

    /// One incident.
    ///
    /// # Errors
    ///
    /// [`TwinError::UnknownIncident`].
    pub fn twin_incident(&self, id: IncidentId) -> Result<Incident, TwinError> {
        locked(&self.tw.data)
            .incidents
            .get(&id)
            .cloned()
            .ok_or(TwinError::UnknownIncident(id))
    }

    /// **The twin's one model use**, on the user's press (Investigate, Investigate again, Retry).
    /// Refused without a call when the app is locked, the twin is not running, the context is
    /// stale, no model is set up or the budget is used up; nothing is queued. Dropping the ticket
    /// stops it.
    pub fn twin_investigate(&self, id: IncidentId) -> InvestigationTicket {
        let now = self.clock.now();
        let refuse = |why| {
            InvestigationTicket::refused(
                id,
                why,
                Arc::clone(&self.tw.data),
                Arc::clone(&self.clock),
            )
        };
        if self.gate.is_locked() {
            return refuse(InvestigationError::Locked);
        }
        let prepared = {
            let mut data = locked(&self.tw.data);
            match crate::twin::preflight(&mut data, id, now, self.model_ready()) {
                Ok(prepared) => prepared,
                Err(why) => {
                    note_refusal(&mut data, id, now, &why);
                    return refuse(why);
                }
            }
        };
        let turn = match self.twin_turn_input(
            &prepared.context,
            ConversationId(u64::from(id.0)),
            prepared.prompt,
        ) {
            Ok(turn) => turn,
            Err(why) => {
                crate::twin::abort(&mut locked(&self.tw.data), id, now, &why, "");
                return refuse(InvestigationError::NoModel);
            }
        };
        self.spawn_investigation(id, &prepared.context, prepared.minutes, turn)
            .unwrap_or_else(|| refuse(InvestigationError::Assistant(AssistantError::Cancelled)))
    }

    fn spawn_investigation(
        &self,
        id: IncidentId,
        context: &ContextId,
        minutes: u32,
        turn: crate::assistant::TurnInput,
    ) -> Option<InvestigationTicket> {
        let handle = self.handle()?;
        let shared = Arc::new(TurnShared::default());
        let timed_out = Arc::new(AtomicBool::new(false));
        let epoch = self.gate.epoch(context);
        let host = turn.host.clone();
        let started = self.clock.now();
        let task = {
            let (shared, timed_out) = (Arc::clone(&shared), Arc::clone(&timed_out));
            let (data, clock, repaint) = (
                Arc::clone(&self.tw.data),
                Arc::clone(&self.clock),
                Arc::clone(&self.repaint),
            );
            let host = host.clone();
            handle.spawn(async move {
                let limit = std::time::Duration::from_secs(u64::from(minutes) * 60);
                let run = tokio::time::timeout(limit, drive(turn, &shared)).await;
                let now = clock.now();
                let result = match run {
                    Err(_elapsed) => {
                        timed_out.store(true, std::sync::atomic::Ordering::SeqCst);
                        crate::twin::abort(
                            &mut locked(&data),
                            id,
                            now,
                            &AssistantError::Cancelled,
                            &host,
                        );
                        Err(AssistantError::Cancelled)
                    }
                    Ok(Err(why)) => {
                        crate::twin::abort(&mut locked(&data), id, now, &why, &host);
                        Err(why)
                    }
                    Ok(Ok(done)) => {
                        let answer = done.answer.clone();
                        crate::twin::finish_ok(
                            &mut locked(&data),
                            id,
                            now,
                            done,
                            epoch,
                            started,
                            &host,
                        );
                        Ok((answer, Vec::new()))
                    }
                };
                shared.finish(result);
                repaint();
            })
        };
        shared.set_abort(task.abort_handle());
        self.tw.track(&shared);
        Some(InvestigationTicket::running(
            id,
            host,
            Arc::clone(&self.tw.data),
            Arc::clone(&self.clock),
            crate::assistant::TurnTicket::new(ConversationId(u64::from(id.0)), shared),
            timed_out,
        ))
    }

    /// Opens an incident's proposal for confirmation: the same plan a click makes, with the twin
    /// as its origin (rule A10). `current` is the context open in the app. Refused after the lock,
    /// a switch of its context (A5), a change of the object (Helm revision), when the proposal is
    /// out of date or declined, and for an object managed from Git (it lands as a pull request or
    /// a copied patch, O14). The result is a plan, never a change.
    pub fn twin_review(&self, id: IncidentId, current: &ContextId) -> Ticket<ProposalReview> {
        let span = tracing::info_span!("twin_review", incident = %id);
        let early = |review: ProposalReview| self.spawn_ticket(span.clone(), async move { review });
        if self.gate.is_locked() {
            return early(refused("the app is locked"));
        }
        let checked =
            crate::twin::check_review(&locked(&self.tw.data), id, current, |c| self.gate.epoch(c));
        let entry = match checked {
            Checked::Ready(entry) => *entry,
            Checked::WrongContext(proposal_context) => {
                return early(ProposalReview::WrongContext { proposal_context });
            }
            Checked::Refused(reason) => return early(ProposalReview::Refused { reason }),
        };
        let landing = crate::twin::landing_of(&locked(&self.tw.marks), &entry.proposal.kind);
        if let Some(reason) = crate::twin::landing_refusal(&landing) {
            return early(ProposalReview::Refused { reason });
        }
        let origin = Origin::Twin { incident: id };
        let (data, clock) = (Arc::clone(&self.tw.data), Arc::clone(&self.clock));
        let seen = entry.seen_revision;
        match entry.proposal.kind.proposed_action() {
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
                    let review = match prepared.rx.await {
                        Ok(Ok(plan)) => bind_revision(plan, seen),
                        Ok(Err(e)) => ProposalReview::Refused { reason: e.message },
                        Err(_) => refused("the review did not finish"),
                    };
                    if let ProposalReview::Moved { reason } = &review {
                        crate::twin::mark_out_of_date(&mut locked(&data), id, clock.now(), reason);
                    }
                    review
                })
            }
        }
    }

    /// Declines the proposal with a reason: the same proposal is not offered for 24 hours and the
    /// twin keeps watching.
    ///
    /// # Errors
    ///
    /// `Refused` without a reason (or one that looks like a credential), or without a proposal.
    pub fn twin_decline(&self, id: IncidentId, reason: &str) -> Result<(), TwinError> {
        if self.gate.is_locked() {
            return Err(TwinError::Locked);
        }
        crate::twin::decline(&mut locked(&self.tw.data), id, self.clock.now(), reason)?;
        self.tw.persist();
        Ok(())
    }

    /// How the incident's proposal lands (O14): the normal confirmation, or for an object managed
    /// from Git a pull request or a copied patch, never a direct write.
    ///
    /// # Errors
    ///
    /// `UnknownIncident`, or `Refused` when the incident has no proposal.
    pub fn twin_landing(&self, id: IncidentId) -> Result<Landing, TwinError> {
        let kind = {
            let data = locked(&self.tw.data);
            let incident = data
                .incidents
                .get(&id)
                .ok_or(TwinError::UnknownIncident(id))?;
            incident
                .proposal
                .as_ref()
                .map(|p| p.proposal.kind.clone())
                .ok_or_else(|| TwinError::Refused {
                    reason: "this incident has no proposal".to_owned(),
                })?
        };
        Ok(crate::twin::landing_of(&locked(&self.tw.marks), &kind))
    }

    /// The patch for a Git-managed object, as text to copy. Step 0: the seam only.
    ///
    /// # Errors
    ///
    /// `Refused` when the proposal does not land as a patch; `Unsupported` ("not built yet")
    /// otherwise (a pull request, a copied patch, or a source that could not be resolved).
    pub fn twin_copy_patch(&self, id: IncidentId) -> Result<LandingOutcome, TwinError> {
        self.landing_action(id)
    }

    /// Opens a pull request for a Git-managed object (one human click, never automatic, never
    /// retried). Step 0: the seam only.
    ///
    /// # Errors
    ///
    /// As [`Api::twin_copy_patch`].
    pub fn twin_open_pull_request(&self, id: IncidentId) -> Result<LandingOutcome, TwinError> {
        match self.twin_landing(id)? {
            Landing::PullRequest { .. } => Err(TwinError::not_built()),
            Landing::Confirm
            | Landing::CopyPatch { .. }
            | Landing::SourceNotResolved { .. }
            | Landing::Unsupported { .. } => Err(TwinError::Refused {
                reason: "this proposal does not land as a pull request".to_owned(),
            }),
        }
    }

    fn landing_action(&self, id: IncidentId) -> Result<LandingOutcome, TwinError> {
        match self.twin_landing(id)? {
            // O14: an unresolved source offers the copied patch only (the mock's "unresolved").
            Landing::PullRequest { .. }
            | Landing::CopyPatch { .. }
            | Landing::SourceNotResolved { .. } => Err(TwinError::not_built()),
            Landing::Confirm | Landing::Unsupported { .. } => Err(TwinError::Refused {
                reason: "this proposal does not land as a patch".to_owned(),
            }),
        }
    }

    /// The activity log, newest first.
    pub fn twin_activity(&self, filter: &ActivityFilter) -> Vec<ActivityEntry> {
        locked(&self.tw.data)
            .activity
            .iter()
            .filter(|e| filter.kind.is_none_or(|k| e.kind == k))
            .filter(|e| filter.incident.is_none_or(|i| e.incident == Some(i)))
            .cloned()
            .collect()
    }

    /// Approvals and declines of twin proposals, oldest first.
    pub fn twin_approvals(&self) -> Vec<ApprovalRecord> {
        locked(&self.tw.data).approvals.clone()
    }

    /// Everything Memory shows.
    pub fn twin_memory(&self) -> MemorySnapshot {
        locked(&self.tw.data).memory.clone()
    }

    fn memory_op<T>(
        &self,
        op: impl FnOnce(&mut crate::twin::TwinData, SystemTime) -> Result<T, TwinError>,
    ) -> Result<T, TwinError> {
        let out = op(&mut locked(&self.tw.data), self.clock.now())?;
        self.tw.persist();
        (self.repaint)();
        Ok(out)
    }

    /// Adds a fact typed by the user ("You told it"). Text with a credential is refused.
    ///
    /// # Errors
    ///
    /// `Refused` for empty, long or credential-like text.
    pub fn twin_add_fact(&self, context: &ContextId, text: &str) -> Result<Fact, TwinError> {
        self.memory_op(|d, now| crate::twin::add_fact(d, now, context, text))
    }

    /// Imports a runbook the user chose or pasted. The twin never fetches a URL (O8).
    ///
    /// # Errors
    ///
    /// `Refused` for empty, over 64 KiB or credential-like text.
    pub fn twin_import_runbook(
        &self,
        context: &ContextId,
        title: &str,
        source_label: &str,
        text: &str,
    ) -> Result<Runbook, TwinError> {
        self.memory_op(|d, now| {
            crate::twin::import_runbook(d, now, context, title, source_label, text)
        })
    }

    /// "Remember outcome": keeps the incident's outcome as a fact, because the user pressed it.
    ///
    /// # Errors
    ///
    /// `UnknownIncident`, or `Refused` without a diagnosis.
    pub fn twin_remember_outcome(&self, incident: IncidentId) -> Result<Fact, TwinError> {
        self.memory_op(|d, now| crate::twin::remember_outcome(d, now, incident))
    }

    /// Forget: removes the item and leaves a tombstone with the key only.
    ///
    /// # Errors
    ///
    /// `Refused` when there is no such item.
    pub fn twin_forget(&self, key: &MemoryKey) -> Result<(), TwinError> {
        self.memory_op(|d, now| crate::twin::forget(d, now, key))
    }

    /// Edits a baseline's range ("edited by you"); the engine stops updating it.
    ///
    /// # Errors
    ///
    /// `Refused` for a bad range or an unknown baseline.
    pub fn twin_edit_baseline(
        &self,
        key: &MemoryKey,
        low: i64,
        high: i64,
    ) -> Result<(), TwinError> {
        self.memory_op(|d, now| crate::twin::edit_baseline(d, now, key, low, high))
    }

    /// Lets the engine update an edited baseline again.
    ///
    /// # Errors
    ///
    /// `Refused` for an unknown baseline.
    pub fn twin_reset_baseline(&self, key: &MemoryKey) -> Result<(), TwinError> {
        self.memory_op(|d, now| crate::twin::reset_baseline(d, now, key))
    }

    /// The policies of every context.
    pub fn twin_policy(&self) -> TwinPolicy {
        locked(&self.tw.data).policy.clone()
    }

    /// Changes a policy. Turning a watch on starts nothing (rule D6); a context that cannot be
    /// watched is refused with its reason.
    ///
    /// # Errors
    ///
    /// `Refused` for a switch that cannot be turned on or a budget out of range.
    pub fn twin_set_policy(&self, change: PolicyChange) -> Result<TwinPolicy, TwinError> {
        self.memory_op(|d, now| crate::twin::apply_policy(d, now, change))
    }
}

fn first_context(data: &crate::twin::TwinData) -> ContextId {
    data.policy
        .contexts
        .iter()
        .find(|c| c.watched)
        .map_or_else(|| ContextId(String::new()), |c| c.context.clone())
}

fn close_gap(data: &mut crate::twin::TwinData, now: SystemTime) {
    if let Some(from) = data.paused_at.take() {
        data.gaps.push(WatchGap {
            from,
            until: Some(now),
            why: GapWhy::Paused,
        });
    }
}

/// A press that was refused is logged as skipped, so the log shows what the user tried.
fn note_refusal(
    data: &mut crate::twin::TwinData,
    id: IncidentId,
    now: SystemTime,
    why: &InvestigationError,
) {
    let Some(context) = data.incidents.get(&id).map(|i| i.context.clone()) else {
        return;
    };
    let text = match why {
        InvestigationError::NotStarted => {
            "Investigate refused: the twin has not been started. Nothing was queued.".to_owned()
        }
        InvestigationError::Paused => {
            "Investigate refused: the twin is paused. Nothing was queued.".to_owned()
        }
        InvestigationError::Stale { .. } => {
            "Investigate refused: this context's data is stale. Nothing was queued.".to_owned()
        }
        InvestigationError::NoModel => {
            "Investigate refused: no model is set up. Nothing was queued.".to_owned()
        }
        InvestigationError::BudgetUsed { which } => format!(
            "Investigate refused: the budget for {} is used up. Nothing was queued.",
            which.label()
        ),
        InvestigationError::UnknownIncident
        | InvestigationError::Locked
        | InvestigationError::Assistant(_) => return,
    };
    data.note(
        now,
        Subject::Twin,
        kubecortex_core::ActivityKind::Skipped,
        &context,
        Some(id),
        text,
    );
}

#[cfg(test)]
mod tests {}
