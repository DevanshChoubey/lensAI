//! The Argo CD requests Wave 29 adds: selective sync, terminate, auto-sync on or off, and
//! rollback. Like Wave 10's refresh and sync, each is a JSON merge patch on the Application
//! (its CRD has no status subresource), built here from what the object shows, or refused with
//! the reason. None of them is the effect: the controller decides, and the confirmation says so.

use super::argo::{ArgoAppDetail, AutoSync, OperationPhase};
use super::argo_actions::{SyncOptions, free_for_operation};
use super::patch::{DeliveryWarning, Refusal, WarningKind};
use super::reported::Reported;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One resource of a selective sync (`operation.sync.resources[]`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SyncResource {
    /// The API group, empty for the core group.
    pub group: String,
    /// The kind.
    pub kind: String,
    /// The namespace, `None` for a cluster-scoped kind.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
}

impl SyncResource {
    fn body(&self) -> Value {
        let mut out = serde_json::Map::new();
        if !self.group.is_empty() {
            out.insert("group".to_owned(), Value::String(self.group.clone()));
        }
        out.insert("kind".to_owned(), Value::String(self.kind.clone()));
        out.insert("name".to_owned(), Value::String(self.name.clone()));
        if let Some(ns) = &self.namespace {
            out.insert("namespace".to_owned(), Value::String(ns.clone()));
        }
        Value::Object(out)
    }

    /// `Kind namespace/name`, for a confirmation line.
    pub fn label(&self) -> String {
        match &self.namespace {
            Some(ns) => format!("{} {ns}/{}", self.kind, self.name),
            None => format!("{} {}", self.kind, self.name),
        }
    }
}

/// The patch asking Argo CD to sync only `resources`, or why not.
///
/// # Errors
/// [`Refusal`] when nothing is picked, a picked resource is not one the Application declares,
/// or an operation is pending or running.
pub fn sync_selected_patch(
    detail: &ArgoAppDetail,
    options: SyncOptions,
    resources: &[SyncResource],
) -> Result<Value, Refusal> {
    if resources.is_empty() {
        return Err(Refusal::new(
            "no resource is ticked, so there is nothing to sync",
        ));
    }
    for picked in resources {
        let declared = detail.resources.iter().any(|r| {
            r.group == picked.group
                && r.kind == picked.kind
                && r.namespace == picked.namespace
                && r.name == picked.name
        });
        if !declared {
            return Err(Refusal::new(format!(
                "{} is not listed in the Application's status.resources",
                picked.label()
            )));
        }
    }
    free_for_operation(detail)?;
    let mut body = options.body();
    body.insert(
        "resources".to_owned(),
        Value::Array(resources.iter().map(SyncResource::body).collect()),
    );
    Ok(json!({"operation": {"sync": body}}))
}

/// The patch asking Argo CD to stop the running operation, or why not. This is what the Argo CD
/// API server writes for `argocd app terminate-op`: `status.operationState.phase` set to
/// `Terminating`, on the object itself.
///
/// # Errors
/// [`Refusal`] unless the last operation is `Running`.
pub fn terminate_patch(detail: &ArgoAppDetail) -> Result<Value, Refusal> {
    match &detail.row.operation_phase {
        Reported::Value(OperationPhase::Running) => Ok(json!({
            "status": {"operationState": {"phase": "Terminating"}}
        })),
        Reported::Value(OperationPhase::Terminating) => {
            Err(Refusal::new("the operation is already being terminated"))
        }
        Reported::Value(
            OperationPhase::Failed | OperationPhase::Error | OperationPhase::Succeeded,
        )
        | Reported::Absent => Err(Refusal::new(
            "no operation is running on this Application, so there is nothing to terminate",
        )),
        Reported::Unsupported { reason } => Err(Refusal::new(format!(
            "the operation's phase is not one this version knows ({reason}), so it cannot tell \
             whether it runs"
        ))),
    }
}

/// The patch turning automated sync on (`on`) or off, or why not. Off removes the `automated`
/// block, so its prune and self-heal settings go with it; on writes `automated.enabled: true`,
/// which keeps settings an `enabled: false` block still holds.
///
/// # Errors
/// [`Refusal`] when the policy is already what is asked, or the Application is being deleted.
pub fn auto_sync_patch(detail: &ArgoAppDetail, on: bool) -> Result<Value, Refusal> {
    if detail.row.deleting.is_some() {
        return Err(Refusal::new(
            "the Application is being deleted; its sync policy no longer matters",
        ));
    }
    match (detail.row.policy, on) {
        (AutoSync::Automated { .. }, true) => Err(Refusal::new("automated sync is already on")),
        (AutoSync::Manual, false) => Err(Refusal::new("automated sync is already off")),
        (AutoSync::Manual, true) => Ok(json!({
            "spec": {"syncPolicy": {"automated": {"enabled": true}}}
        })),
        (AutoSync::Automated { .. }, false) => Ok(json!({
            "spec": {"syncPolicy": {"automated": null}}
        })),
    }
}

/// The warnings an auto-sync change carries: an owning `ApplicationSet` may set the policy back,
/// and turning it off drops the prune and self-heal settings.
pub fn auto_sync_warnings(detail: &ArgoAppDetail, on: bool) -> Vec<DeliveryWarning> {
    let mut out = Vec::new();
    if let Some(set) = &detail.row.owner_set {
        out.push(DeliveryWarning {
            kind: WarningKind::OwnerMayRevert,
            title: format!("The ApplicationSet {set} owns this Application"),
            lines: vec![
                "Its template writes the sync policy. The ApplicationSet controller may set it \
                 back at its next reconcile; change the template in Git to make it stick."
                    .to_owned(),
            ],
        });
    }
    if let (false, AutoSync::Automated { prune, self_heal }) = (on, detail.row.policy)
        && (prune || self_heal)
    {
        out.push(DeliveryWarning {
            kind: WarningKind::Disruptive,
            title: "Prune and self-heal settings are removed".to_owned(),
            lines: vec![
                "Turning automated sync back on later starts with prune and self-heal off."
                    .to_owned(),
            ],
        });
    }
    out
}

/// The patch asking Argo CD to sync the revision of history entry `id` again, or why not. Like
/// the Argo CD API server's rollback, it is refused while automated sync is on (the controller
/// would sync the target revision straight back).
///
/// # Errors
/// [`Refusal`] when automated sync is on, the Application has several sources, an operation is
/// pending or running, it is being deleted, or no history entry `id` with a revision exists.
pub fn rollback_patch(detail: &ArgoAppDetail, id: i64, prune: bool) -> Result<Value, Refusal> {
    if let AutoSync::Automated { .. } = detail.row.policy {
        return Err(Refusal::new(
            "rollback cannot run while automated sync is on: Argo CD would sync the target \
             revision straight back. Suspend auto-sync first",
        ));
    }
    if detail.row.deleting.is_some() {
        return Err(Refusal::new("the Application is being deleted"));
    }
    if detail.row.source_count > 1 {
        return Err(Refusal::new(
            "this Application has several sources; a rollback of one revision is not offered",
        ));
    }
    let entry = detail
        .history
        .iter()
        .find(|h| h.id == id)
        .ok_or_else(|| Refusal::new(format!("history entry {id} is no longer kept")))?;
    let revision = entry.revision.as_deref().ok_or_else(|| {
        Refusal::new(format!(
            "history entry {id} records no revision to go back to"
        ))
    })?;
    free_for_operation(detail)?;
    Ok(json!({"operation": {"sync": {"revision": revision, "prune": prune}}}))
}
