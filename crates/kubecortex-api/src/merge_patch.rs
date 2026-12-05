//! The generic gated merge patch (Wave 10): one confirmation model for every delivery action
//! (refresh, sync, reconcile, suspend, pause, promote), whatever the kind (rules A4, A5).
//!
//! `Api::prepare_merge_patch` dry-runs the patch (`dryRun=All`) bound to the version the user
//! was shown and returns a [`MergePatchPlan`]; `Api::confirm_merge_patch` runs the same gate as
//! every other action (locked app, context epoch, dry run accepted, typed name on a protected
//! context) and then sends the patch with that version. A moved object is
//! [`kubecortex_core::ActionOutcome::Conflict`] and is never retried with the newer version.

use crate::actions::{Confirmation, ContextGate, gate_refusal_named};
use crate::production::ChangeKind;
use kubecortex_core::{ActionRisk, DryRun, GatedPatchTarget, PatchSubresource};
use serde_json::Value;

/// What a caller asks to have confirmed.
#[derive(Debug, Clone, PartialEq)]
pub struct MergePatchRequest {
    /// The object.
    pub target: GatedPatchTarget,
    /// The `metadata.resourceVersion` the user was shown. The patch is bound to it.
    pub resource_version: String,
    /// The JSON merge patch body, without `metadata.resourceVersion` (the backend adds it).
    pub patch: Value,
    /// The word on the confirmation button, for example `Sync`.
    pub verb: String,
    /// The action's risk (rule A4).
    pub risk: ActionRisk,
    /// One sentence naming what the patch does, shown in the confirmation.
    pub effect: String,
    /// Whether the real effect is done by a controller after the patch lands (refresh,
    /// reconcile, sync). The confirmation then says so, and the app does not verify the result.
    pub controller_dependent: bool,
}

/// The words added to the effect of a controller-dependent action.
pub const CONTROLLER_NOTE: &str = "This only requests the work: the effect depends on the controller and is not verified by this app.";

/// A patch read, dry-run and ready to confirm. Opaque: only `Api::prepare_merge_patch` makes
/// one, so it always carries the version and context epoch it was prepared at. Not `Clone`.
#[derive(Debug)]
pub struct MergePatchPlan {
    request: MergePatchRequest,
    effect: String,
    dry_run: DryRun,
    epoch: u64,
    needs_typed_name: bool,
    subresource: PatchSubresource,
    /// What A11 calls this patch, checked again at confirm time.
    kind: ChangeKind,
}

impl MergePatchPlan {
    pub(crate) fn new(
        request: MergePatchRequest,
        dry_run: DryRun,
        epoch: u64,
        needs_typed_name: bool,
        kind: ChangeKind,
    ) -> Self {
        let effect = if request.controller_dependent {
            format!("{} {CONTROLLER_NOTE}", request.effect)
        } else {
            request.effect.clone()
        };
        Self {
            request,
            effect,
            dry_run,
            epoch,
            needs_typed_name,
            subresource: PatchSubresource::Main,
            kind,
        }
    }

    /// The same plan, for a patch sent to `subresource` (the dry run was made there too).
    pub(crate) fn on(mut self, subresource: PatchSubresource) -> Self {
        self.subresource = subresource;
        self
    }

    /// Where the patch is sent: the object or its `status` subresource.
    pub fn subresource(&self) -> PatchSubresource {
        self.subresource
    }

    /// The object, for the dialog's context, namespace, kind and name.
    pub fn target(&self) -> &GatedPatchTarget {
        &self.request.target
    }

    /// The button word.
    pub fn verb(&self) -> &str {
        &self.request.verb
    }

    /// The action's risk.
    pub fn risk(&self) -> ActionRisk {
        self.request.risk
    }

    /// The effect sentence, with the controller note when the action needs one.
    pub fn effect(&self) -> &str {
        &self.effect
    }

    /// Whether the effect depends on a controller the app does not verify.
    pub fn controller_dependent(&self) -> bool {
        self.request.controller_dependent
    }

    /// What the server's dry run said, to show before the real call (rule A4).
    pub fn dry_run(&self) -> &DryRun {
        &self.dry_run
    }

    /// The version the confirmation is bound to (rule A5).
    pub fn resource_version(&self) -> &str {
        &self.request.resource_version
    }

    /// The patch that will be sent.
    pub fn patch(&self) -> &Value {
        &self.request.patch
    }

    /// Whether the dialog must ask for the typed name (the context was protected).
    pub fn needs_typed_name(&self) -> bool {
        self.needs_typed_name
    }

    /// What the patch is, for the production gate (A11): a sync, a reconcile, a replica pin.
    pub fn kind(&self) -> ChangeKind {
        self.kind
    }

    pub(crate) fn refusal(
        &self,
        confirmation: &Confirmation,
        gate: &ContextGate,
    ) -> Option<String> {
        let target = &self.request.target;
        gate_refusal_named(
            &target.context,
            &target.name,
            self.kind,
            self.epoch,
            self.needs_typed_name,
            confirmation,
            gate,
            || match &self.dry_run {
                DryRun::Accepted { .. } => None,
                DryRun::Rejected(error) => Some(format!(
                    "the server's dry run rejected this change: {}",
                    error.message
                )),
                // A patch always needs its dry run (rule A4): fail closed.
                DryRun::NotOffered { reason } => Some(format!(
                    "this action must be dry-run first and no dry run was offered: {reason}"
                )),
            },
        )
    }

    pub(crate) fn into_parts(self) -> (GatedPatchTarget, String, Value) {
        (
            self.request.target,
            self.request.resource_version,
            self.request.patch,
        )
    }
}

/// The error target for a failure aimed at `target`.
pub(crate) fn target_of_patch(target: &GatedPatchTarget) -> kubecortex_core::Target {
    kubecortex_core::Target {
        context: target.context.clone(),
        namespace: target.namespace.clone(),
        kind: target.kind.clone(),
        name: Some(target.name.clone()),
    }
}
