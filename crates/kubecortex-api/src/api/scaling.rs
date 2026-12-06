//! Scaling on `Api` (Wave 11): the one read the views are built from, the replica history it
//! feeds, and the three confirmed actions (pin replicas, KEDA pause and resume, Karpenter
//! protect and unprotect). The actions go through the generic gated patch: `dryRun`, then bound
//! to the resource version the user was shown (rules A4, A5).

use super::reads::stamp_snapshot;
use super::{Api, Ticket};
use crate::merge_patch::{MergePatchPlan, MergePatchRequest};
use kubecortex_core::{
    Clock, ContextId, GapReason, HpaDetail, ProtectKind, QueryError, QueryErrorKind, QueryResult,
    ReplicaHistory, ReplicaRecorder, ScalingInputs, ScalingPatch, Target, WorkloadRef, overriders,
    pause_scaled_object, pin_replicas, protect, resume_scaled_object,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Entries kept per workload.
const HISTORY_CAPACITY: usize = 2_000;
/// Between two reads, more than this is a gap the history states as unknown.
const HISTORY_MAX_SILENCE: Duration = Duration::from_secs(120);

/// The recorder an `Api` starts with.
pub(super) fn new_history() -> Arc<Mutex<ReplicaRecorder>> {
    Arc::new(Mutex::new(ReplicaRecorder::new(
        HISTORY_CAPACITY,
        HISTORY_MAX_SILENCE,
    )))
}

/// The HPA that names `workload`, when exactly one does: its desired count is the history's.
fn desired_of(hpas: &[HpaDetail], workload: &WorkloadRef) -> Option<u32> {
    let mut named = hpas
        .iter()
        .filter(|h| h.target.points_at(&h.namespace, workload));
    match (named.next(), named.next()) {
        (Some(h), None) => h.desired_replicas,
        (None | Some(_), _) => None,
    }
}

fn record(
    history: &Mutex<ReplicaRecorder>,
    clock: &dyn Clock,
    context: &ContextId,
    result: &QueryResult<ScalingInputs>,
) {
    let at = clock.now();
    let mut recorder = history.lock().unwrap_or_else(PoisonError::into_inner);
    match result {
        QueryResult::Value(snapshot) => {
            let inputs = &snapshot.value;
            let hpas: &[HpaDetail] = inputs.hpas.value().map_or(&[], Vec::as_slice);
            for w in &inputs.workloads {
                recorder.observe(
                    context,
                    &w.workload,
                    at,
                    desired_of(hpas, &w.workload),
                    w.ready_replicas,
                );
            }
        }
        QueryResult::Error(e) => {
            recorder.mark_unobserved(
                context,
                at,
                &GapReason::ReadFailed {
                    reason: e.message.clone(),
                },
            );
        }
        QueryResult::Unsupported { reason } => {
            recorder.mark_unobserved(
                context,
                at,
                &GapReason::ReadFailed {
                    reason: reason.clone(),
                },
            );
        }
    }
}

fn not_shown(context: &ContextId, kind: &str, name: &str) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: Target {
            context: context.clone(),
            namespace: None,
            kind: kind.to_owned(),
            name: Some(name.to_owned()),
        },
        message: format!(
            "{kind} {name} is not in what was shown, so a change cannot be bound to a version"
        ),
    }
}

fn request(patch: ScalingPatch, resource_version: String) -> MergePatchRequest {
    MergePatchRequest {
        target: patch.target,
        resource_version,
        patch: patch.patch,
        verb: patch.verb,
        risk: patch.risk,
        effect: patch.effect,
        controller_dependent: patch.controller_dependent,
    }
}

impl Api {
    /// Reads everything the scaling views need from `context` and records the replica counts it
    /// saw. Feed the value to [`kubecortex_core::scaling_home`] and [`kubecortex_core::scaling_chain`].
    pub fn scaling_inputs(&self, context: &ContextId) -> Ticket<QueryResult<ScalingInputs>> {
        let span = tracing::info_span!("scaling_inputs", context = %context);
        let read = self.backend.scaling_inputs(context);
        let clock = Arc::clone(&self.clock);
        let history = Arc::clone(&self.scaling_history);
        let context = context.clone();
        self.spawn_ticket(span, async move {
            let result = stamp_snapshot(read.await, clock.as_ref());
            record(&history, clock.as_ref(), &context, &result);
            result
        })
    }

    /// What this app saw of `workload`'s replicas while it was open, in memory, with the periods
    /// it did not observe stated as unknown.
    pub fn replica_history(&self, context: &ContextId, workload: &WorkloadRef) -> ReplicaHistory {
        self.scaling_history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .history(context, workload)
    }

    /// States that nothing was observed on `context` from now (a dropped watch, a closed
    /// context): the next reading closes the gap.
    pub fn mark_scaling_unobserved(&self, context: &ContextId, reason: &GapReason) {
        let at = self.clock.now();
        self.scaling_history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mark_unobserved(context, at, reason);
    }

    /// Prepares pinning `workload` to `replicas`. The confirmation names, from `shown`, every
    /// HPA, `ScaledObject` and delivery tool that will override it.
    pub fn prepare_pin_replicas(
        &self,
        context: &ContextId,
        shown: &ScalingInputs,
        workload: &WorkloadRef,
        replicas: u32,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        let Some(info) = shown.workloads.iter().find(|w| &w.workload == workload) else {
            return self.failed_plan(not_shown(
                context,
                workload.kind.kind_name(),
                &workload.name,
            ));
        };
        let who = overriders(shown, workload);
        let patch = pin_replicas(context, workload, info.spec_replicas, replicas, &who);
        self.prepare_patch_as(
            request(patch, info.resource_version.clone()),
            kubecortex_core::PatchSubresource::Main,
            crate::production::ChangeKind::PinReplicas,
        )
    }

    /// Prepares pausing (`pause`) or resuming a `ScaledObject`.
    pub fn prepare_pause_scaled_object(
        &self,
        context: &ContextId,
        shown: &ScalingInputs,
        namespace: &str,
        name: &str,
        pause: bool,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        let found = shown.keda.value().and_then(|k| {
            k.scaled_objects
                .iter()
                .find(|s| s.namespace == namespace && s.name == name)
        });
        let Some(so) = found else {
            return self.failed_plan(not_shown(context, "ScaledObject", name));
        };
        let patch = if pause {
            pause_scaled_object(context, namespace, name, &so.managed_by)
        } else {
            resume_scaled_object(context, namespace, name, &so.managed_by)
        };
        self.prepare_patch_as(
            request(patch, so.resource_version.clone()),
            kubecortex_core::PatchSubresource::Main,
            crate::production::ChangeKind::ScaledObjectPause,
        )
    }

    /// Prepares protecting (`on`) or unprotecting a node or `NodeClaim` from disruption. A pod
    /// is not offered: its version is not part of what the scaling views read.
    pub fn prepare_protect(
        &self,
        context: &ContextId,
        shown: &ScalingInputs,
        what: ProtectKind,
        name: &str,
        on: bool,
    ) -> Ticket<Result<MergePatchPlan, QueryError>> {
        let version = shown.karpenter.value().and_then(|k| match what {
            ProtectKind::Node => k
                .nodes
                .iter()
                .find(|n| n.node == name)
                .map(|n| n.resource_version.clone()),
            ProtectKind::NodeClaim => k
                .claims
                .iter()
                .find(|c| c.name == name)
                .map(|c| c.resource_version.clone()),
            ProtectKind::Pod => None,
        });
        let Some(version) = version else {
            return self.failed_plan(not_shown(context, "node or NodeClaim", name));
        };
        self.prepare_patch_as(
            request(protect(context, what, None, name, on), version),
            kubecortex_core::PatchSubresource::Main,
            crate::production::ChangeKind::KarpenterProtect,
        )
    }

    fn failed_plan(&self, error: QueryError) -> Ticket<Result<MergePatchPlan, QueryError>> {
        let span = tracing::info_span!("scaling_not_shown");
        self.spawn_ticket(span, async move { Err(error) })
    }
}
