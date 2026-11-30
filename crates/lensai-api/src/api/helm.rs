//! Helm releases and topology on `Api` (rules A4, A5, D4, D7): reads as tickets, the gated
//! rollback and uninstall, the gated values reveal, and the topology watch.
//!
//! Helm's own text (stderr, stdout) reaches the screen once, inside a `QueryError`'s message. It
//! is never put in a tracing field, so a refusal or a failure logs the release and the kind only.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once and the error is returned as is"
)]

use super::reads::stamp_snapshot;
use super::{Api, Ticket, Watch};
use crate::actions::{Confirmation, gate_refusal_named};
use crate::backend::{ClusterBackend, Slot};
use crate::helm::{HelmPlan, RevealedValues, ValuesPlan, release_error};
use crate::reveal::REVEAL_LIFETIME;
use lensai_core::{
    ContextId, DryRun, HelmBlock, HelmConflict, HelmInfo, HelmOp, HelmOutcome, NamespaceScope,
    QueryError, QueryErrorKind, QueryResult, ReleaseDetail, ReleaseDiff, ReleaseList, ReleaseRef,
    ReleaseRow, TopologyInputs,
};
use std::sync::Arc;

impl Api {
    /// Lists the Helm releases of `scope` from Helm's storage Secrets. Helm storage has no
    /// watch, so the value is a snapshot taken when the read finished (rule A2); the app reads
    /// it again every 30 seconds and on F5.
    pub fn releases(
        &self,
        context: &ContextId,
        scope: NamespaceScope,
    ) -> Ticket<QueryResult<ReleaseList>> {
        let span = tracing::info_span!("releases", context = %context, scope = ?scope);
        let read = self.backend.list_releases(context, scope);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Reads one release's history and notes, as a snapshot.
    pub fn release_detail(&self, release: &ReleaseRef) -> Ticket<QueryResult<ReleaseDetail>> {
        let span = release_span("release_detail", release);
        let read = self.backend.get_release(release);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Compares the rendered manifests of revisions `from` and `to` of a release.
    pub fn release_diff(
        &self,
        release: &ReleaseRef,
        from: i64,
        to: i64,
    ) -> Ticket<QueryResult<ReleaseDiff>> {
        let span = release_span("release_diff", release);
        let read = self.backend.get_release_diff(release, from, to);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(
            span,
            async move { stamp_snapshot(read.await, clock.as_ref()) },
        )
    }

    /// Looks for `helm` on PATH now (every call looks again, so "Check again" works without a
    /// restart).
    pub fn helm_info(&self) -> Ticket<Result<HelmInfo, HelmBlock>> {
        let read = self.backend.helm_info();
        self.spawn_ticket(tracing::info_span!("helm_info"), read)
    }

    /// Why write actions are off, for the screen to read when it draws Upgrade, Roll back and
    /// Uninstall (and again on "Check again"): `None` when nothing blocks them. With a release,
    /// a pending status comes first, then no usable `helm`, then no earlier revision to roll back
    /// to. When the release cannot be read this answers `None` and `prepare_helm` repeats every
    /// check at click time and refuses with the reason.
    pub fn helm_block(
        &self,
        context: &ContextId,
        release: Option<&ReleaseRef>,
    ) -> Ticket<Option<HelmBlock>> {
        let span = tracing::info_span!("helm_block", context = %context);
        let backend = Arc::clone(&self.backend);
        let release = release.cloned();
        self.spawn_ticket(span, async move {
            block_of(backend.as_ref(), release.as_ref()).await
        })
    }

    /// Reads the release, asks Helm for a dry run and works out what the operation changes, and
    /// returns a plan bound to the revision the release is at now and the context's epoch
    /// (rules A4, A5). A blocked release (pending, no helm, no such revision) is
    /// [`QueryErrorKind::Unsupported`] with the reason. A refused dry run is a plan whose
    /// `blocked()` is true: the dialog shows it and confirm stays off.
    pub fn prepare_helm(
        &self,
        release: &ReleaseRef,
        op: HelmOp,
    ) -> Ticket<Result<HelmPlan, QueryError>> {
        self.prepare_helm_from(release, op, lensai_core::Origin::User)
    }

    /// [`Api::prepare_helm`] for a plan that carries who asked for it. Only the proposal review
    /// passes an assistant origin; the checks are the same (rule A10).
    pub(crate) fn prepare_helm_from(
        &self,
        release: &ReleaseRef,
        op: HelmOp,
        origin: lensai_core::Origin,
    ) -> Ticket<Result<HelmPlan, QueryError>> {
        let span = release_span("prepare_helm", release);
        let epoch = self.gate.epoch(&release.context);
        let typed = self.gate.is_protected(&release.context);
        let kind = crate::production::ChangeKind::of_helm(op);
        let target = crate::helm::release_target(release);
        if let Some(error) = self.a11_refusal(&release.context, target, kind) {
            return self.spawn_ticket(span, async move { Err(error) });
        }
        let backend = Arc::clone(&self.backend);
        let release = release.clone();
        self.spawn_ticket(span, async move {
            prepare(backend.as_ref(), release, op, epoch, typed)
                .await
                .map(|plan| plan.with_origin(origin))
        })
    }

    /// Runs a confirmed rollback or uninstall. Order: the shared gate (a refusal is `Cancelled`,
    /// no cluster call); under a per-release lock, a re-read of the release (a different
    /// revision is `Conflict`, nothing runs, nothing is retried against the newer revision);
    /// `helm`; and a read of the release again to verify. A failed run, a mismatch and the
    /// timeout are `Failed` with the release read again; a mismatch is never success.
    ///
    /// The run is not cancelled by dropping the ticket, switching context or closing the tab:
    /// killing Helm mid-operation can leave the release pending (rule D4, a deliberate
    /// deviation, see the wave plan).
    pub fn run_helm_op(&self, plan: HelmPlan, confirmation: Confirmation) -> Ticket<HelmOutcome> {
        let span = release_span("run_helm_op", plan.release());
        let gate = Arc::clone(&self.gate);
        let backend = Arc::clone(&self.backend);
        let lock = self.helm_lock(plan.release());
        let recorder = self.twin_recorder(
            plan.origin(),
            lensai_core::BoundTo {
                context: plan.release().context.clone(),
                namespace: Some(plan.release().namespace.clone()),
                version: Some(plan.bound_revision().to_string()),
            },
        );
        self.spawn_ticket(span, async move {
            let refusal = gate_refusal_named(
                &plan.release().context,
                &plan.release().name,
                crate::production::ChangeKind::of_helm(plan.op()),
                plan.epoch(),
                plan.needs_typed_name(),
                &confirmation,
                &gate,
                || plan.dry_run_refusal(),
            );
            if let Some(reason) = refusal {
                // The reason can quote Helm's dry-run text: it goes to the screen, not the log.
                tracing::info!("helm operation refused by the gate");
                return HelmOutcome::Cancelled { reason };
            }
            let _held = lock.lock().await;
            let outcome = run_locked(backend.as_ref(), &plan).await;
            if let Some(recorder) = recorder {
                recorder.record(&crate::twin::Ended::from(&outcome));
            }
            outcome
        })
    }

    /// Checks that `get secrets` is allowed in the release's namespace and that the release
    /// exists, and returns a plan for revealing the values of `revision`. Reads no value.
    pub fn prepare_reveal_values(
        &self,
        release: &ReleaseRef,
        revision: i64,
    ) -> Ticket<Result<ValuesPlan, QueryError>> {
        let span = release_span("prepare_reveal_values", release);
        let epoch = self.gate.epoch(&release.context);
        let typed = self.gate.is_protected(&release.context);
        let backend = Arc::clone(&self.backend);
        let release = release.clone();
        self.spawn_ticket(span, async move {
            if let Some(refusal) = check_revision(&release, revision) {
                return Err(refusal);
            }
            match backend.release_now(&release).await? {
                Some(_) => {}
                None => {
                    return Err(release_error(
                        &release,
                        QueryErrorKind::Conflict,
                        "the release is gone, so there are no values to reveal",
                    ));
                }
            }
            let permission = backend.values_permission(&release).await?;
            Ok(ValuesPlan::new(release, revision, permission, epoch, typed))
        })
    }

    /// Reveals the values of one revision if the gate lets it through (the same checks as
    /// `Api::reveal`, through one shared function). A refusal is [`QueryErrorKind::Refused`] and
    /// nothing is read; a revision that is missing or unreadable is
    /// [`QueryErrorKind::Conflict`]. The value expires 60 seconds after the clock's time at the
    /// reveal.
    pub fn reveal_values(
        &self,
        plan: ValuesPlan,
        confirmation: Confirmation,
    ) -> Ticket<Result<RevealedValues, QueryError>> {
        let span = release_span("reveal_values", plan.release());
        let gate = Arc::clone(&self.gate);
        let backend = Arc::clone(&self.backend);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            let release = plan.release();
            let refusal = gate_refusal_named(
                &release.context,
                &release.name,
                crate::production::ChangeKind::HelmValuesReveal,
                plan.epoch(),
                plan.needs_typed_name(),
                &confirmation,
                &gate,
                || plan.permission_refusal(),
            );
            if let Some(reason) = refusal {
                tracing::info!("values reveal refused by the gate");
                return Err(release_error(release, QueryErrorKind::Refused, reason));
            }
            let value = backend.read_values(release, plan.revision()).await?;
            let expires_at = clock.now().checked_add(REVEAL_LIFETIME).ok_or_else(|| {
                release_error(
                    release,
                    QueryErrorKind::Other,
                    "the clock is too close to its limit to set an expiry",
                )
            })?;
            Ok(RevealedValues::new(
                release.clone(),
                plan.revision(),
                expires_at,
                value,
            ))
        })
    }

    /// Starts the merged watch of Services, Ingresses, Deployments, `StatefulSets`, `DaemonSets`
    /// and `EndpointSlices` in `scope`. Each report is a one-element list. Dropping the
    /// [`Watch`] stops it. Feed the latest value to [`crate::topology_view`].
    pub fn watch_topology(
        &self,
        context: &ContextId,
        scope: NamespaceScope,
    ) -> Watch<TopologyInputs> {
        let slot = Slot::new();
        let sink = self.sink(&slot);
        let span =
            tracing::info_span!("watch", kind = "Topology", context = %context, scope = ?scope);
        let fut = self
            .backend
            .watch_topology_inputs(context.clone(), scope, sink.clone());
        self.spawn_watch(slot, sink, fut, span)
    }

    /// The lock that serialises Helm runs on one release inside this app.
    fn helm_lock(&self, release: &ReleaseRef) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .helm_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(locks.entry(release.clone()).or_default())
    }
}

fn release_span(name: &'static str, release: &ReleaseRef) -> tracing::Span {
    tracing::info_span!(
        "helm",
        op = name,
        context = %release.context,
        namespace = %release.namespace,
        release = %release.name,
    )
}

fn check_revision(release: &ReleaseRef, revision: i64) -> Option<QueryError> {
    (revision < 1).then(|| {
        release_error(
            release,
            QueryErrorKind::Other,
            "name the revision whose values to reveal",
        )
    })
}

/// A [`HelmBlock`] as the `Unsupported` error `prepare_helm` answers with.
fn block_error(release: &ReleaseRef, block: &HelmBlock) -> QueryError {
    release_error(release, QueryErrorKind::Unsupported, block.reason())
}

async fn block_of(backend: &dyn ClusterBackend, release: Option<&ReleaseRef>) -> Option<HelmBlock> {
    let detail = match release {
        Some(release) => match backend.get_release(release).await {
            QueryResult::Value(snapshot) => Some(snapshot.value),
            QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
        },
        None => None,
    };
    if let Some(detail) = &detail
        && detail.row.status.is_pending()
    {
        return Some(HelmBlock::Pending(detail.row.status.clone()));
    }
    if let Err(block) = backend.helm_info().await {
        return Some(block);
    }
    detail.and_then(|d| {
        d.previous_revision()
            .is_none()
            .then_some(HelmBlock::NoEarlierRevision)
    })
}

async fn read_detail(
    backend: &dyn ClusterBackend,
    release: &ReleaseRef,
) -> Result<ReleaseDetail, QueryError> {
    match backend.get_release(release).await {
        QueryResult::Value(snapshot) => Ok(snapshot.value),
        QueryResult::Error(error) => Err(error),
        QueryResult::Unsupported { reason } => {
            Err(release_error(release, QueryErrorKind::Unsupported, reason))
        }
    }
}

async fn prepare(
    backend: &dyn ClusterBackend,
    release: ReleaseRef,
    op: HelmOp,
    epoch: u64,
    needs_typed_name: bool,
) -> Result<HelmPlan, QueryError> {
    if let Err(block) = backend.helm_info().await {
        return Err(block_error(&release, &block));
    }
    let detail = read_detail(backend, &release).await?;
    if detail.row.status.is_pending() {
        let block = HelmBlock::Pending(detail.row.status.clone());
        return Err(block_error(&release, &block));
    }
    if let HelmOp::Rollback { to } = op
        && let Some(why) = detail.rollback_refusal(to)
    {
        return Err(release_error(&release, QueryErrorKind::Unsupported, why));
    }
    let dry_run = match backend.helm_dry_run(&release, op).await {
        Ok(summary) => DryRun::Accepted { summary },
        Err(error) => DryRun::Rejected(error),
    };
    let changes = backend.release_plan_changes(&release, op).await?;
    Ok(HelmPlan::new(
        release,
        op,
        detail.row.revision,
        dry_run,
        changes,
        epoch,
        needs_typed_name,
    ))
}

/// Everything after the gate: re-read, run, verify. Holds the per-release lock.
async fn run_locked(backend: &dyn ClusterBackend, plan: &HelmPlan) -> HelmOutcome {
    let release = plan.release();
    let bound = plan.bound_revision();
    match backend.release_now(release).await {
        Err(error) => return failed(error, None),
        Ok(None) => {
            let error = release_error(
                release,
                QueryErrorKind::Conflict,
                "the release is gone, so nothing ran",
            );
            return failed(error, None);
        }
        Ok(Some(row)) if row.revision != bound => {
            return HelmOutcome::Conflict(HelmConflict {
                bound,
                now: row.revision,
            });
        }
        Ok(Some(row)) if row.status.is_pending() => {
            return HelmOutcome::Cancelled {
                reason: format!(
                    "the release is now {}, so nothing ran: lensAI waits while a release is \
                     pending; check that no operation is still running",
                    row.status.label()
                ),
            };
        }
        Ok(Some(_)) => {}
    }
    match backend.helm_run(release, plan.op()).await {
        Err(error) => {
            let now = reread(backend, release).await;
            failed(error, now)
        }
        // Helm's own output is dropped here: the effect is read from the cluster, not trusted.
        Ok(_output) => verify(backend, plan).await,
    }
}

fn failed(error: QueryError, release_now: Option<ReleaseRow>) -> HelmOutcome {
    HelmOutcome::Failed {
        error: Box::new(error),
        release_now: release_now.map(Box::new),
    }
}

async fn reread(backend: &dyn ClusterBackend, release: &ReleaseRef) -> Option<ReleaseRow> {
    backend.release_now(release).await.ok().flatten()
}

/// Reads the release again and checks Helm did what the plan said. A mismatch is `Failed`.
async fn verify(backend: &dyn ClusterBackend, plan: &HelmPlan) -> HelmOutcome {
    let release = plan.release();
    let bound = plan.bound_revision();
    match plan.op() {
        HelmOp::Rollback { to } => {
            let detail = match read_detail(backend, release).await {
                Ok(detail) => detail,
                Err(error) => return failed(error, None),
            };
            let expected = bound.saturating_add(1);
            let description = detail
                .history
                .first()
                .and_then(|e| e.description.as_deref());
            if detail.row.revision == expected && description == Some(&format!("Rollback to {to}"))
            {
                return HelmOutcome::Done {
                    new_revision: Some(expected),
                    summary: format!(
                        "Helm created revision {expected} from revision {to} and returned once \
                         the objects were submitted. Pod readiness is not checked here: watch the \
                         Deployment on the Deployments screen. The release was read again from \
                         Helm storage."
                    ),
                };
            }
            let error = release_error(
                release,
                QueryErrorKind::Other,
                format!(
                    "Helm returned, but the release read again is at revision {} where revision \
                     {expected} (Rollback to {to}) was expected, so this is not reported as done",
                    detail.row.revision
                ),
            );
            failed(error, Some(detail.row))
        }
        HelmOp::Uninstall => match backend.release_now(release).await {
            Ok(None) => HelmOutcome::Done {
                new_revision: None,
                summary: "Helm removed the release and its stored revisions. The release was \
                          read again from Helm storage and is gone. Objects marked to keep, and \
                          claims created from volume templates, are still in the cluster."
                    .to_owned(),
            },
            Ok(Some(row)) => {
                let error = release_error(
                    release,
                    QueryErrorKind::Other,
                    format!(
                        "Helm returned, but the release is still stored at revision {}, so this \
                         is not reported as done",
                        row.revision
                    ),
                );
                failed(error, Some(row))
            }
            Err(error) => failed(error, None),
        },
    }
}
