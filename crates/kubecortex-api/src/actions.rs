//! The confirmation gate's data: a prepared [`ActionPlan`], the user's [`Confirmation`], and the
//! per-context state the gate checks (rules A4, A5). `Api::prepare` and `Api::confirm` are the
//! only users, so the UI, the CLI and MCP share one gate.

use crate::production::ChangeKind;
use crate::settings::SettingsStore;
use kubecortex_core::{Action, ActionRisk, ContextId, DryRun, ObjectRef, Origin, PodOwner, Target};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// An action read, dry-run and ready to confirm. Opaque: only `Api::prepare` makes one, so a
/// plan always carries the resource version and context epoch it was prepared at (rule A5).
/// Not `Clone`: confirming consumes it, so one plan cannot run twice.
#[derive(Debug)]
pub struct ActionPlan {
    action: Action,
    target: ObjectRef,
    resource_version: String,
    effect: String,
    dry_run: DryRun,
    epoch: u64,
    needs_typed_name: bool,
    origin: Origin,
}

impl ActionPlan {
    pub(crate) fn new(
        action: Action,
        target: ObjectRef,
        resource_version: String,
        dry_run: DryRun,
        epoch: u64,
        needs_typed_name: bool,
        owner: PodOwner,
    ) -> Self {
        let effect = action.effect_with(&target, owner);
        Self {
            action,
            target,
            resource_version,
            effect,
            dry_run,
            epoch,
            needs_typed_name,
            origin: Origin::User,
        }
    }

    /// Marks the plan as one the assistant proposed (rule A10). Only the engine's proposal review
    /// calls this; it changes what the dialog says, never what the gate checks.
    #[must_use]
    pub(crate) fn with_origin(mut self, origin: Origin) -> Self {
        self.origin = origin;
        self
    }

    /// Who asked for the action: the user's own click, or an assistant proposal the user opened.
    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// The action the user is asked to confirm.
    pub fn action(&self) -> Action {
        self.action
    }

    /// The object it is aimed at: context, namespace, kind and name for the dialog.
    pub fn target(&self) -> &ObjectRef {
        &self.target
    }

    /// The sentence naming what the action does to the target.
    pub fn effect(&self) -> &str {
        &self.effect
    }

    /// What the server-side dry run said, to show before the real call (rule A4).
    pub fn dry_run(&self) -> &DryRun {
        &self.dry_run
    }

    /// The action's risk.
    pub fn risk(&self) -> ActionRisk {
        self.action.risk()
    }

    /// The resource version the confirmation is bound to (rule A5).
    pub fn resource_version(&self) -> &str {
        &self.resource_version
    }

    /// Whether the dialog must ask the user to type the target's name: the context was marked
    /// protected when the plan was prepared. `Api::confirm` also checks the live flag.
    pub fn needs_typed_name(&self) -> bool {
        self.needs_typed_name
    }

    /// Why this plan may not run now, or `None` when the gate lets it through. Checks, in
    /// order: the context was not switched since prepare, the context is not production now
    /// (A11), the dry run allows the call, and a protected context got the typed target name
    /// (see [`gate_refusal`]).
    pub(crate) fn refusal(
        &self,
        confirmation: &Confirmation,
        gate: &ContextGate,
    ) -> Option<String> {
        gate_refusal(
            &self.target,
            ChangeKind::of_action(self.action),
            self.epoch,
            self.needs_typed_name,
            confirmation,
            gate,
            || self.dry_run_refusal(),
        )
    }

    fn dry_run_refusal(&self) -> Option<String> {
        match &self.dry_run {
            DryRun::Accepted { .. } => None,
            DryRun::Rejected(error) => Some(format!(
                "the server's dry run rejected this change: {}",
                error.message
            )),
            DryRun::NotOffered { reason } => self.action.supports_dry_run().then(|| {
                format!("this action must be dry-run first and no dry run was offered: {reason}")
            }),
        }
    }
}

/// The one confirmation gate (rules A4, A5, A11), shared by `Api::confirm` and `Api::reveal`.
/// Checks, in order: the context was not switched since the plan was prepared (`planned_epoch`);
/// the context is not production now for a `kind` A11 refuses (the live flag, so a context marked
/// production after review cannot be confirmed); `middle`, the check only this kind of plan has (the dry run for an action, the permission
/// check for a reveal); and, on a protected context, that the typed name equals the target's
/// name. Returns the reason for the first check that fails.
pub(crate) fn gate_refusal(
    target: &ObjectRef,
    kind: ChangeKind,
    planned_epoch: u64,
    planned_typed_name: bool,
    confirmation: &Confirmation,
    gate: &ContextGate,
    middle: impl FnOnce() -> Option<String>,
) -> Option<String> {
    gate_refusal_named(
        &target.context,
        &target.name,
        kind,
        planned_epoch,
        planned_typed_name,
        confirmation,
        gate,
        middle,
    )
}

/// The gate for a target that is not an [`ObjectRef`] (a Helm release): the same three checks,
/// with `name` as what the user types on a protected context. One function, so the Helm flows
/// cannot drift from the others (rule A4).
#[expect(
    clippy::too_many_arguments,
    reason = "the one shared gate: every check's input is named, so no caller can skip one"
)]
pub(crate) fn gate_refusal_named(
    context: &ContextId,
    name: &str,
    kind: ChangeKind,
    planned_epoch: u64,
    planned_typed_name: bool,
    confirmation: &Confirmation,
    gate: &ContextGate,
    middle: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if gate.is_locked() {
        return Some(format!(
            "the app is locked; nothing was changed on {context}"
        ));
    }
    if gate.epoch(context) != planned_epoch {
        return Some(format!(
            "the context or namespace changed after this confirmation was prepared; \
             nothing was changed on {context}"
        ));
    }
    if let Some(reason) = crate::production::refusal(gate.is_protected(context), context, kind) {
        return Some(reason);
    }
    if let Some(reason) = middle() {
        return Some(reason);
    }
    let protected = gate.is_protected(context);
    if (protected || planned_typed_name) && confirmation.typed_name.as_deref() != Some(name) {
        // The name is also asked for where the change itself is that large (a namespace delete).
        return Some(if protected {
            format!("{context} is a protected context: type the name {name} to confirm")
        } else {
            format!("type the name {name} to confirm")
        });
    }
    None
}

/// What the user gave when confirming.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Confirmation {
    /// The name the user typed. Required, and compared exactly with the target's name, when the
    /// context is protected.
    pub typed_name: Option<String>,
}

/// Per-context state the gate reads: an epoch that `cancel_pending` bumps and the protected
/// flag. Owned by one `Api` (rule C6).
#[derive(Debug, Default)]
pub(crate) struct ContextGate {
    epochs: Mutex<BTreeMap<ContextId, u64>>,
    protected: Mutex<BTreeSet<ContextId>>,
    /// The settings document: its `clusters.protected` names count as protected too, read live
    /// so a change in Settings reaches the gate with no second call (Wave 7 C7).
    settings: Mutex<Option<Arc<SettingsStore>>>,
    /// Goes up when the app locks or unlocks, so every plan prepared before refuses (Wave 7).
    generation: AtomicU64,
    /// While true every change path refuses, whatever its epoch.
    locked: AtomicBool,
}

impl ContextGate {
    pub(crate) fn epoch(&self, context: &ContextId) -> u64 {
        let epochs = self.epochs.lock().unwrap_or_else(PoisonError::into_inner);
        // Both parts only go up, so the sum changes on every bump of either.
        epochs
            .get(context)
            .copied()
            .unwrap_or(0)
            .saturating_add(self.generation.load(Ordering::SeqCst))
    }

    /// Locks or unlocks. Both invalidate every plan prepared before: a plan made while locked
    /// (it can be prepared, never confirmed) must not become valid on unlock either.
    pub(crate) fn set_locked(&self, locked: bool) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.locked.store(locked, Ordering::SeqCst);
    }

    /// Reads the protected contexts from `settings` from now on.
    pub(crate) fn use_settings(&self, settings: Arc<SettingsStore>) {
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = Some(settings);
    }

    pub(crate) fn is_locked(&self) -> bool {
        self.locked.load(Ordering::SeqCst)
    }

    pub(crate) fn bump(&self, context: &ContextId) {
        let mut epochs = self.epochs.lock().unwrap_or_else(PoisonError::into_inner);
        let epoch = epochs.entry(context.clone()).or_insert(0);
        *epoch = epoch.saturating_add(1);
    }

    pub(crate) fn set_protected(&self, context: &ContextId, protected: bool) {
        let mut set = self
            .protected
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if protected {
            set.insert(context.clone());
        } else {
            set.remove(context);
        }
    }

    pub(crate) fn is_protected(&self, context: &ContextId) -> bool {
        let marked = self
            .protected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(context);
        marked
            || self
                .settings
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .is_some_and(|s| s.is_protected(context.as_str()))
    }
}

/// The error target for a failure aimed at `object`.
pub(crate) fn target_of(object: &ObjectRef) -> Target {
    Target {
        context: object.context.clone(),
        namespace: object.namespace.clone(),
        kind: object.kind.as_str().to_owned(),
        name: Some(object.name.clone()),
    }
}
