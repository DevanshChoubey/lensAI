//! Wave 29: the Argo CD requests the application page adds: selective sync, terminate, auto-sync
//! on or off, and rollback. Each goes through the same path as Wave 10's sync
//! (`Api::prepare_delivery`): read the Application fresh, let `kubecortex_core` build the patch or
//! refuse, dry-run it bound to the version read, and hand back a [`DeliveryPlan`] for
//! `Api::confirm_delivery`. The A11 production gate refuses before anything is read.

use super::delivery::application_crd;
use super::delivery_actions::{Built, DeliveryPlan, DeliveryPrepareError};
use super::{Api, Ticket};
use crate::production::ChangeKind;
use kubecortex_core::{
    ActionRisk, ArgoAppDetail, ContextId, PatchSubresource, SyncOptions, SyncResource,
    auto_sync_patch, auto_sync_warnings, rollback_patch, sync_effect, sync_selected_patch,
    sync_warnings, terminate_patch,
};

/// A delivery prepare ticket.
type Prep = Ticket<Result<DeliveryPlan, DeliveryPrepareError>>;

impl Api {
    /// Asks Argo CD to sync only `resources` of an application (`operation.sync.resources`).
    pub fn prepare_argo_sync_selected(
        &self,
        context: &ContextId,
        (namespace, name): (&str, &str),
        options: SyncOptions,
        resources: Vec<SyncResource>,
    ) -> Prep {
        self.prepare_delivery(
            context,
            application_crd(),
            namespace,
            name,
            ChangeKind::ArgoSync,
            move |o| {
                let detail = ArgoAppDetail::from_object(o);
                let listed: Vec<String> = resources.iter().map(SyncResource::label).collect();
                Ok(Built {
                    patch: sync_selected_patch(&detail, options, &resources)?,
                    subresource: PatchSubresource::Main,
                    verb: "Sync".to_owned(),
                    risk: if options.is_destructive() {
                        ActionRisk::Destructive
                    } else {
                        ActionRisk::Write
                    },
                    effect: format!(
                        "{} Only these resources: {}.",
                        sync_effect(&detail, options),
                        listed.join(", ")
                    ),
                    warnings: sync_warnings(&detail, options),
                })
            },
        )
    }

    /// Asks Argo CD to stop the running operation (`status.operationState.phase` set to
    /// `Terminating`, as Argo CD's own terminate does).
    pub fn prepare_argo_terminate(&self, context: &ContextId, namespace: &str, name: &str) -> Prep {
        self.prepare_delivery(
            context,
            application_crd(),
            namespace,
            name,
            ChangeKind::ArgoTerminate,
            move |o| {
                let detail = ArgoAppDetail::from_object(o);
                Ok(Built {
                    patch: terminate_patch(&detail)?,
                    subresource: PatchSubresource::Main,
                    verb: "Terminate".to_owned(),
                    risk: ActionRisk::Write,
                    effect: format!(
                        "Asks Argo CD to stop the operation running on {}. Objects it already \
                         applied stay as they are.",
                        detail.row.name
                    ),
                    warnings: Vec::new(),
                })
            },
        )
    }

    /// Turns an application's automated sync on (`on`) or off (`spec.syncPolicy.automated`).
    pub fn prepare_argo_auto_sync(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
        on: bool,
    ) -> Prep {
        self.prepare_delivery(
            context,
            application_crd(),
            namespace,
            name,
            ChangeKind::ArgoAutoSync,
            move |o| {
                let detail = ArgoAppDetail::from_object(o);
                let (verb, effect) = if on {
                    (
                        "Enable auto-sync",
                        "Argo CD will sync it on its own whenever Git and the cluster differ.",
                    )
                } else {
                    (
                        "Suspend auto-sync",
                        "Argo CD will sync it only when someone asks.",
                    )
                };
                Ok(Built {
                    patch: auto_sync_patch(&detail, on)?,
                    subresource: PatchSubresource::Main,
                    verb: verb.to_owned(),
                    risk: ActionRisk::Write,
                    effect: format!(
                        "Changes the sync policy of {} in the cluster. {effect}",
                        detail.row.name
                    ),
                    warnings: auto_sync_warnings(&detail, on),
                })
            },
        )
    }

    /// Asks Argo CD to sync the revision of history entry `id` again. Destructive (rule A4).
    pub fn prepare_argo_rollback(
        &self,
        context: &ContextId,
        (namespace, name): (&str, &str),
        id: i64,
        prune: bool,
    ) -> Prep {
        self.prepare_delivery(
            context,
            application_crd(),
            namespace,
            name,
            ChangeKind::ArgoRollback,
            move |o| {
                let detail = ArgoAppDetail::from_object(o);
                let patch = rollback_patch(&detail, id, prune)?;
                let revision = detail
                    .history
                    .iter()
                    .find(|h| h.id == id)
                    .and_then(|h| h.revision.clone())
                    .unwrap_or_default();
                Ok(Built {
                    patch,
                    subresource: PatchSubresource::Main,
                    verb: "Roll back".to_owned(),
                    risk: ActionRisk::Destructive,
                    effect: format!(
                        "Asks Argo CD to sync {} to revision {revision} (history entry {id}), \
                         which differs from what Git targets now. It stays out of sync until \
                         Git changes or the next sync.",
                        detail.row.name
                    ),
                    warnings: Vec::new(),
                })
            },
        )
    }
}
