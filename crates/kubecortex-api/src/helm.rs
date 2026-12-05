//! The Helm plans (rules A4, A5, D7): a rollback or uninstall ready to confirm ([`HelmPlan`]), the
//! values reveal ([`ValuesPlan`] and [`RevealedValues`]). Opaque like `ActionPlan` and
//! `RevealPlan`: only `Api` makes one, so each carries the epoch and the revision it was
//! prepared at. None of them prints a value, a manifest or Helm's own text.

use crate::reveal::{REVEAL_LIFETIME, RevealPermission};
use kubecortex_core::{
    ActionRisk, DryRun, HelmOp, ObjectKey, Origin, PlanChanges, QueryError, QueryErrorKind,
    ReleaseRef, SecretValue, Target,
};
use std::fmt;
use std::time::SystemTime;

/// How many objects a sentence names before it says "and N more".
const NAMED_OBJECTS: usize = 5;

/// What a failed Helm request was aimed at: the release, as a `HelmRelease` target.
pub(crate) fn release_target(release: &ReleaseRef) -> Target {
    Target {
        context: release.context.clone(),
        namespace: Some(release.namespace.clone()),
        kind: "HelmRelease".to_owned(),
        name: Some(release.name.clone()),
    }
}

/// A failure aimed at `release`.
pub(crate) fn release_error(
    release: &ReleaseRef,
    kind: QueryErrorKind,
    message: impl Into<String>,
) -> QueryError {
    QueryError {
        kind,
        target: release_target(release),
        message: message.into(),
    }
}

/// A rollback or uninstall read, dry-run and ready to confirm. Not `Clone`: confirming consumes
/// it. Its `Debug` prints the release, the operation and counts only: the dry run can quote
/// Helm's text and the changes name objects (rule D7).
pub struct HelmPlan {
    release: ReleaseRef,
    op: HelmOp,
    bound_revision: i64,
    dry_run: DryRun,
    changes: PlanChanges,
    epoch: u64,
    needs_typed_name: bool,
    origin: Origin,
}

impl HelmPlan {
    pub(crate) fn new(
        release: ReleaseRef,
        op: HelmOp,
        bound_revision: i64,
        dry_run: DryRun,
        changes: PlanChanges,
        epoch: u64,
        needs_typed_name: bool,
    ) -> Self {
        Self {
            release,
            op,
            bound_revision,
            dry_run,
            changes,
            epoch,
            needs_typed_name,
            origin: Origin::User,
        }
    }

    /// Marks the plan as one the assistant proposed (rule A10); changes the dialog's words only.
    #[must_use]
    pub(crate) fn with_origin(mut self, origin: Origin) -> Self {
        self.origin = origin;
        self
    }

    /// Who asked for the operation: the user's click, or an assistant proposal the user opened.
    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// The release: context, namespace and name for the dialog.
    pub fn release(&self) -> &ReleaseRef {
        &self.release
    }

    /// What Helm would be asked to do.
    pub fn op(&self) -> HelmOp {
        self.op
    }

    /// The action's risk: always destructive (rule A4).
    pub fn risk(&self) -> ActionRisk {
        self.op.risk()
    }

    /// The revision the release was at when the dialog opened, which the run is bound to
    /// (rule A5).
    pub fn bound_revision(&self) -> i64 {
        self.bound_revision
    }

    /// What the Helm dry run said.
    pub fn dry_run(&self) -> &DryRun {
        &self.dry_run
    }

    /// What the operation would change, worked out from the stored manifests.
    pub fn changes(&self) -> &PlanChanges {
        &self.changes
    }

    /// Whether the dialog must ask for the release's name: the context was protected when the
    /// plan was prepared. `Api::run_helm_op` also checks the live flag.
    pub fn needs_typed_name(&self) -> bool {
        self.needs_typed_name
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Whether confirm must stay off: the dry run was not accepted. Fails closed (rule A4).
    pub fn blocked(&self) -> bool {
        self.dry_run_refusal().is_some()
    }

    pub(crate) fn dry_run_refusal(&self) -> Option<String> {
        match &self.dry_run {
            DryRun::Accepted { .. } => None,
            DryRun::Rejected(error) => Some(format!(
                "Helm's dry run refused this: {}. Nothing was changed.",
                error.message
            )),
            DryRun::NotOffered { reason } => Some(format!(
                "this action must be dry-run first and no dry run was offered: {reason}"
            )),
        }
    }

    /// The sentence naming what the operation does (rule A4), built from the plan.
    pub fn effect(&self) -> String {
        let at = self.bound_revision;
        match (&self.op, &self.changes) {
            (HelmOp::Rollback { to }, _) => format!(
                "Helm creates revision {} from revision {to}'s chart and values and applies its \
                 manifests, so the live release moves from revision {at} to the content of \
                 {to}. It runs only if the release is still at revision {at}. Helm returns when \
                 the objects are submitted; it does not wait for pods to become ready.",
                at.saturating_add(1)
            ),
            (
                HelmOp::Uninstall,
                PlanChanges::Uninstall {
                    objects,
                    kept,
                    revisions,
                },
            ) => {
                let keeps = if kept.is_empty() {
                    "Objects marked helm.sh/resource-policy: keep and claims created from volume \
                     templates stay."
                        .to_owned()
                } else {
                    format!(
                        "{} marked helm.sh/resource-policy: keep stay, as do claims created from \
                         volume templates.",
                        count(kept.len(), "object")
                    )
                };
                format!(
                    "Helm deletes the {} in revision {at}'s manifest and removes the release's \
                     {} stored revisions, so it can no longer be rolled back. {keeps} It runs \
                     only if the release is still at revision {at}.",
                    count(objects.len(), "object"),
                    revisions
                )
            }
            (HelmOp::Uninstall, PlanChanges::Rollback { .. }) => format!(
                "Helm uninstalls the release. It runs only if the release is still at revision \
                 {at}."
            ),
        }
    }

    /// The dry-run line the dialog shows under the effect: what Helm said, what the stored
    /// manifests say would change, and the revision it is bound to.
    pub fn dry_run_line(&self) -> String {
        let at = self.bound_revision;
        match &self.dry_run {
            DryRun::Accepted { summary } => {
                format!(
                    "Dry run: {summary}. {} Bound to revision {at}.",
                    self.changes_sentence()
                )
            }
            DryRun::Rejected(error) => format!(
                "Dry run refused by Helm: {}. Nothing was changed, and you cannot confirm until \
                 a dry run passes.",
                error.message
            ),
            DryRun::NotOffered { reason } => format!("No dry run was offered: {reason}."),
        }
    }

    fn changes_sentence(&self) -> String {
        match (&self.op, &self.changes) {
            (HelmOp::Rollback { to }, PlanChanges::Rollback { changed, unchanged }) => format!(
                "Stored manifests of revisions {} and {to} differ in {}; {} unchanged.",
                self.bound_revision,
                named(changed),
                count(
                    usize::try_from(*unchanged).unwrap_or(usize::MAX),
                    "other object"
                )
            ),
            (HelmOp::Uninstall, PlanChanges::Uninstall { objects, kept, .. }) => format!(
                "The stored manifest lists {}; {}.",
                named(objects),
                if kept.is_empty() {
                    "none is marked to keep".to_owned()
                } else {
                    format!("{} marked to keep", kept.len())
                }
            ),
            (HelmOp::Rollback { .. }, PlanChanges::Uninstall { .. })
            | (HelmOp::Uninstall, PlanChanges::Rollback { .. }) => {
                "The stored manifests were not compared.".to_owned()
            }
        }
    }
}

impl fmt::Debug for HelmPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (changed, other) = match &self.changes {
            PlanChanges::Rollback { changed, unchanged } => (changed.len(), *unchanged as usize),
            PlanChanges::Uninstall { objects, kept, .. } => (objects.len(), kept.len()),
        };
        f.debug_struct("HelmPlan")
            .field("release", &self.release.name)
            .field("namespace", &self.release.namespace)
            .field("op", &self.op)
            .field("bound_revision", &self.bound_revision)
            .field("objects", &changed)
            .field("others", &other)
            .finish_non_exhaustive()
    }
}

fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// `1 Deployment payments/payments-gateway`, or `N objects (kinds ...)`: at most five named.
fn named(objects: &[ObjectKey]) -> String {
    if objects.is_empty() {
        return "0 objects".to_owned();
    }
    let shown: Vec<String> = objects
        .iter()
        .take(NAMED_OBJECTS)
        .map(|o| match &o.namespace {
            Some(ns) => format!("{} {ns}/{}", o.kind, o.name),
            None => format!("{} {}", o.kind, o.name),
        })
        .collect();
    let more = objects.len().saturating_sub(NAMED_OBJECTS);
    let tail = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!(
        "{} ({}{tail})",
        count(objects.len(), "object"),
        shown.join(", ")
    )
}

/// A values reveal ready to confirm: the release, the revision whose values would show, and the
/// permission check. Holds no value.
#[derive(Debug)]
pub struct ValuesPlan {
    release: ReleaseRef,
    revision: i64,
    permission: RevealPermission,
    epoch: u64,
    needs_typed_name: bool,
}

impl ValuesPlan {
    pub(crate) fn new(
        release: ReleaseRef,
        revision: i64,
        permission: RevealPermission,
        epoch: u64,
        needs_typed_name: bool,
    ) -> Self {
        Self {
            release,
            revision,
            permission,
            epoch,
            needs_typed_name,
        }
    }

    /// The release.
    pub fn release(&self) -> &ReleaseRef {
        &self.release
    }

    /// The revision whose values would be shown: the one the release was at when asked.
    pub fn revision(&self) -> i64 {
        self.revision
    }

    /// The sentence naming what the reveal does (rule A4), as the mock says it.
    pub fn effect(&self) -> String {
        format!(
            "The values you supplied for revision {} of release {} in {} on {} are shown on \
             screen for {} seconds, then hidden again. They can include passwords. They are not \
             logged or sent to the assistant.",
            self.revision,
            self.release.name,
            self.release.namespace,
            self.release.context,
            REVEAL_LIFETIME.as_secs()
        )
    }

    /// The permission line, for example "Permission check: get secrets allowed in the release's
    /// namespace."
    pub fn permission_line(&self) -> String {
        match &self.permission {
            RevealPermission::Allowed => {
                "Permission check: get secrets allowed in the release's namespace.".to_owned()
            }
            RevealPermission::Denied { reason } => {
                format!("Permission check: get secrets denied ({reason})")
            }
        }
    }

    /// Whether the permission check allowed the read.
    pub fn permission_allowed(&self) -> bool {
        match &self.permission {
            RevealPermission::Allowed => true,
            RevealPermission::Denied { .. } => false,
        }
    }

    /// Whether the dialog must ask for the release's name.
    pub fn needs_typed_name(&self) -> bool {
        self.needs_typed_name
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn permission_refusal(&self) -> Option<String> {
        match &self.permission {
            RevealPermission::Allowed => None,
            RevealPermission::Denied { reason } => Some(format!(
                "the permission check for get secrets in {} was denied: {reason}",
                self.release.namespace
            )),
        }
    }
}

/// The revealed values of one revision, as YAML. The value sits in a [`SecretValue`] (no
/// `Debug`, `Clone` or `Serialize`, zeroed on drop). The app drops it on expiry, Hide, release
/// or revision change, leaving the screen, context or namespace switch and lock. It never goes
/// into an outcome, a tracing field, the assistant or the app log (rule D7).
pub struct RevealedValues {
    release: ReleaseRef,
    revision: i64,
    expires_at: SystemTime,
    value: SecretValue,
}

impl RevealedValues {
    pub(crate) fn new(
        release: ReleaseRef,
        revision: i64,
        expires_at: SystemTime,
        value: SecretValue,
    ) -> Self {
        Self {
            release,
            revision,
            expires_at,
            value,
        }
    }

    /// The release the values belong to.
    pub fn release(&self) -> &ReleaseRef {
        &self.release
    }

    /// The revision they were read from.
    pub fn revision(&self) -> i64 {
        self.revision
    }

    /// When the value must be dropped: the clock's time at the reveal plus 60 seconds.
    pub fn expires_at(&self) -> SystemTime {
        self.expires_at
    }

    /// The values as YAML text bytes, for drawing on screen only.
    pub fn value(&self) -> &SecretValue {
        &self.value
    }
}

impl fmt::Debug for RevealedValues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevealedValues")
            .field("release", &self.release.name)
            .field("revision", &self.revision)
            .field("expires_at", &self.expires_at)
            .field("value", &"<hidden>")
            .finish()
    }
}
