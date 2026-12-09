//! Edit YAML's engine side: the plan an edit becomes before the user confirms it, and the pure
//! logic that builds it (rule C5: the same for every backend). `Api::prepare_apply` and
//! `Api::apply` are the only users.

mod changes;
mod parse;
mod rebase;

pub(crate) use changes::{field_changes, line_diff};
#[cfg(test)]
pub(crate) use parse::text;
pub(crate) use parse::{identity, key_line, owners, parse, resource_version};
pub(crate) use rebase::rebind_version;

use crate::actions::{Confirmation, ContextGate, gate_refusal};
use kubecortex_core::{
    ApplyCheck, ApplyConflict, Compared, DiffLine, DryRun, FieldChange, ObjectRef, QueryError,
};
use std::fmt;

/// What a backend learned from a dry-run replace: the live object and what the server said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacePreview {
    /// The object as it is now, as YAML with `managedFields` removed (rule A9).
    pub live: String,
    /// What the server's strict dry run said about the edited text, sent with the version the
    /// editor opened. A version the object has moved past is `Rejected` with a conflict.
    pub dry_run: DryRun,
    /// The object the server would store, as YAML with `managedFields` removed, when the dry run
    /// was accepted. `None` when it was rejected or not offered.
    pub server_result: Option<String>,
}

/// How the real replace ended, before `Api` words it for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplaceOutcome {
    /// The server stored the replacement.
    Done {
        /// What happened.
        summary: String,
    },
    /// The object moved after the editor opened it; nothing was written.
    Conflict {
        /// The object now, as YAML with `managedFields` removed.
        cluster_now: String,
        /// Its resource version now.
        now_version: String,
    },
    /// The request failed.
    Failed(QueryError),
}

/// The most field changes a plan lists. A replace that touches more says so and lists the rest
/// in the diff only (rule D3).
pub(crate) const MAX_CHANGES: usize = 500;

/// An edit prepared and ready to confirm. Opaque like `ActionPlan`: only `Api::prepare_apply`
/// makes one, so it always carries the version the editor opened and the context epoch it was
/// prepared at (rule A5). Not `Clone`: applying consumes it. It holds the edited document, which
/// can contain anything the user typed, so `Debug` prints counts and never the text (rule D7).
pub struct ApplyPlan {
    target: ObjectRef,
    edited: String,
    opened_version: String,
    checks: Vec<ApplyCheck>,
    dry_run: DryRun,
    compared: Compared,
    diff: Vec<DiffLine>,
    changes: Vec<FieldChange>,
    changes_total: usize,
    conflict: Option<ApplyConflict>,
    effect: String,
    epoch: u64,
    needs_typed_name: bool,
}

/// The inputs `Api::prepare_apply` assembled.
pub(crate) struct PlanParts {
    pub(crate) target: ObjectRef,
    pub(crate) edited: String,
    pub(crate) opened_version: String,
    pub(crate) checks: Vec<ApplyCheck>,
    pub(crate) dry_run: DryRun,
    pub(crate) compared: Compared,
    pub(crate) diff: Vec<DiffLine>,
    pub(crate) changes: Vec<FieldChange>,
    pub(crate) conflict: Option<ApplyConflict>,
    pub(crate) epoch: u64,
    pub(crate) needs_typed_name: bool,
}

impl ApplyPlan {
    pub(crate) fn new(parts: PlanParts) -> Self {
        let changes_total = parts.changes.len();
        let effect = effect_of(changes_total, &parts.opened_version);
        let (changes, _) = cap(parts.changes);
        Self {
            target: parts.target,
            edited: parts.edited,
            opened_version: parts.opened_version,
            checks: parts.checks,
            dry_run: parts.dry_run,
            compared: parts.compared,
            diff: parts.diff,
            changes,
            changes_total,
            conflict: parts.conflict,
            effect,
            epoch: parts.epoch,
            needs_typed_name: parts.needs_typed_name,
        }
    }

    /// The object being edited.
    pub fn target(&self) -> &ObjectRef {
        &self.target
    }

    /// The resource version the editor opened, which the replace is bound to (rule A5). Empty
    /// when the text did not say (an [`ApplyCheck::Invalid`] check then says so).
    pub fn opened_version(&self) -> &str {
        &self.opened_version
    }

    /// The Checks panel, in order: validity, version, ownership.
    pub fn checks(&self) -> &[ApplyCheck] {
        &self.checks
    }

    /// What the server's dry run said.
    pub fn dry_run(&self) -> &DryRun {
        &self.dry_run
    }

    /// What [`ApplyPlan::diff`] and [`ApplyPlan::changes`] were computed against.
    pub fn compared(&self) -> Compared {
        self.compared
    }

    /// The line diff of the object now against what would be stored.
    pub fn diff(&self) -> &[DiffLine] {
        &self.diff
    }

    /// The fields that would change, sorted by path. At most 500; see
    /// [`ApplyPlan::changes_truncated`].
    pub fn changes(&self) -> &[FieldChange] {
        &self.changes
    }

    /// Whether more fields changed than [`ApplyPlan::changes`] lists.
    pub fn changes_truncated(&self) -> bool {
        self.changes_total > self.changes.len()
    }

    /// Set when the object moved after the editor opened it: the cluster's copy and what applying
    /// the edit to it would change, for the "Cluster now" and "Your edit" columns.
    pub fn conflict(&self) -> Option<&ApplyConflict> {
        self.conflict.as_ref()
    }

    /// The sentence naming what applying does, shown above the confirm button.
    pub fn effect(&self) -> &str {
        &self.effect
    }

    /// The apply's risk: it changes the object, so it is a write.
    pub fn risk(&self) -> kubecortex_core::ActionRisk {
        kubecortex_core::ActionRisk::Write
    }

    /// Whether the dialog must ask the user to type the target's name.
    pub fn needs_typed_name(&self) -> bool {
        self.needs_typed_name
    }

    /// Why this plan may not be applied at all, or `None` when the checks and the dry run allow
    /// it. Fails closed: anything but an accepted dry run, or a bad check, refuses.
    pub fn blocked(&self) -> Option<String> {
        for check in &self.checks {
            match check {
                ApplyCheck::Invalid { message, .. } => {
                    return Some(format!("the text cannot be applied: {message}"));
                }
                ApplyCheck::OutOfDate { opened, now } => {
                    return Some(format!(
                        "the object moved from resourceVersion {opened} to {now} after the \
                         editor opened it; nothing was changed"
                    ));
                }
                ApplyCheck::Refused { message } => {
                    return Some(format!("the cluster refused the text: {message}"));
                }
                ApplyCheck::SchemaValid
                | ApplyCheck::UpToDate { .. }
                | ApplyCheck::OwnedBy { .. } => {}
            }
        }
        match &self.dry_run {
            DryRun::Accepted { .. } => None,
            DryRun::Rejected(error) => Some(format!(
                "the server's dry run rejected this change: {}",
                error.message
            )),
            DryRun::NotOffered { reason } => Some(format!(
                "an apply must be dry-run first and no dry run was offered: {reason}"
            )),
        }
    }

    pub(crate) fn refusal(
        &self,
        confirmation: &Confirmation,
        gate: &ContextGate,
    ) -> Option<String> {
        gate_refusal(
            &self.target,
            crate::production::ChangeKind::Apply,
            self.epoch,
            self.needs_typed_name,
            confirmation,
            gate,
            || self.blocked(),
        )
    }

    pub(crate) fn into_request(self) -> (ObjectRef, String, String) {
        (self.target, self.edited, self.opened_version)
    }
}

impl fmt::Debug for ApplyPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dry_run = match &self.dry_run {
            DryRun::Accepted { .. } => "Accepted",
            DryRun::Rejected(_) => "Rejected",
            DryRun::NotOffered { .. } => "NotOffered",
        };
        f.debug_struct("ApplyPlan")
            .field("target", &self.target)
            .field("opened_version", &self.opened_version)
            .field("checks", &self.checks.len())
            .field("changes", &self.changes.len())
            .field("diff_lines", &self.diff.len())
            .field("dry_run", &dry_run)
            .field("conflict", &self.conflict.is_some())
            .finish_non_exhaustive()
    }
}

fn effect_of(total: usize, version: &str) -> String {
    let summary = match total {
        0 => "No field changes".to_owned(),
        1 => "1 field change".to_owned(),
        n => format!("{n} field changes"),
    };
    format!(
        "{summary}. The object is replaced as you edited it, as field manager kubecortex, only if \
         it is still at resourceVersion {version}."
    )
}

/// Truncates `changes` to [`MAX_CHANGES`] and says how many were cut.
pub(crate) fn cap(mut changes: Vec<FieldChange>) -> (Vec<FieldChange>, usize) {
    let extra = changes.len().saturating_sub(MAX_CHANGES);
    changes.truncate(MAX_CHANGES);
    (changes, extra)
}
