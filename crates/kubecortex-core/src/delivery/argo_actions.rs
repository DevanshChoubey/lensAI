//! The two Argo CD requests this app writes: refresh and sync. Both are JSON merge patches on
//! the Application (it has no status subresource to route around). Neither is the effect: Argo
//! CD's controller decides what to do with them, and the confirmation says so.

use super::argo::{ArgoAppDetail, ArgoResource};
use super::patch::{DeliveryWarning, Refusal, WarningKind};
use super::reported::Reported;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The annotation Argo CD watches for a refresh request.
const REFRESH_ANNOTATION: &str = "argocd.argoproj.io/refresh";

/// How hard to refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefreshKind {
    /// `normal`: re-compare Git and the cluster, reusing caches.
    Normal,
    /// `hard`: drop the manifest cache first.
    Hard,
}

impl RefreshKind {
    fn value(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Hard => "hard",
        }
    }
}

/// What a sync asks for. Every option is off by default; an option that is off writes nothing,
/// so the controller's own defaults apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one switch per Argo CD sync option, as its API writes them"
)]
#[serde(default)]
pub struct SyncOptions {
    /// Delete resources that are no longer in Git (`operation.sync.prune`).
    pub prune: bool,
    /// Wave 29: Argo CD works the sync out and applies nothing (`operation.sync.dryRun`). Not
    /// the server dry run every request gets before it is confirmed.
    pub dry_run: bool,
    /// Wave 29: apply each object and skip hooks (`syncStrategy.apply` instead of `hook`).
    pub apply_only: bool,
    /// Wave 29: delete and recreate objects that cannot be patched (`syncStrategy.*.force`).
    pub force: bool,
    /// Wave 29: replace objects instead of applying them (sync option `Replace=true`).
    pub replace: bool,
    /// Wave 29: apply on the API server with field ownership (`ServerSideApply=true`).
    pub server_side_apply: bool,
}

impl SyncOptions {
    /// Whether the request can delete objects, restart pods or drop live fields: prune, force
    /// and replace. Such a sync is confirmed as destructive.
    pub fn is_destructive(self) -> bool {
        self.prune || self.force || self.replace
    }

    /// The names of the options that are on, in the dialog's order, for a confirmation line.
    pub fn named(self) -> Vec<&'static str> {
        [
            (self.prune, "prune"),
            (self.dry_run, "dry run"),
            (self.apply_only, "apply only"),
            (self.force, "force"),
            (self.replace, "replace"),
            (self.server_side_apply, "server-side apply"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }

    /// The body of `operation.sync` these options ask for.
    pub(super) fn body(self) -> serde_json::Map<String, Value> {
        let mut sync = serde_json::Map::new();
        sync.insert("prune".to_owned(), Value::Bool(self.prune));
        if self.dry_run {
            sync.insert("dryRun".to_owned(), Value::Bool(true));
        }
        if self.apply_only || self.force {
            let strategy = if self.apply_only { "apply" } else { "hook" };
            let inner = if self.force {
                json!({"force": true})
            } else {
                json!({})
            };
            sync.insert("syncStrategy".to_owned(), json!({ strategy: inner }));
        }
        let mut options = Vec::new();
        if self.replace {
            options.push(Value::String("Replace=true".to_owned()));
        }
        if self.server_side_apply {
            options.push(Value::String("ServerSideApply=true".to_owned()));
        }
        if !options.is_empty() {
            sync.insert("syncOptions".to_owned(), Value::Array(options));
        }
        sync
    }
}

/// The patch asking for a refresh, or why not.
///
/// # Errors
/// [`Refusal`] when a refresh request is still pending on the object.
pub fn refresh_patch(detail: &ArgoAppDetail, kind: RefreshKind) -> Result<Value, Refusal> {
    if let Some(pending) = &detail.refresh_requested {
        return Err(Refusal::new(format!(
            "a refresh request ({pending}) is still on the Application; Argo CD removes it when it \
             has handled it"
        )));
    }
    Ok(json!({"metadata": {"annotations": {REFRESH_ANNOTATION: kind.value()}}}))
}

/// The patch asking for a sync of the revision the source targets, or why not. The request is
/// `operation.sync`; with no `revision`, Argo CD syncs the source's `targetRevision`.
///
/// # Errors
/// [`Refusal`] when the Application already carries an operation, or one is running: a merge
/// patch would blend the new request into it.
pub fn sync_patch(detail: &ArgoAppDetail, options: SyncOptions) -> Result<Value, Refusal> {
    free_for_operation(detail)?;
    Ok(json!({"operation": {"sync": options.body()}}))
}

/// Refuses while the Application carries a requested operation or one is running.
pub(super) fn free_for_operation(detail: &ArgoAppDetail) -> Result<(), Refusal> {
    if detail.row.operation_pending {
        return Err(Refusal::new(
            "the Application already has an operation waiting for Argo CD; a second request would \
             be merged into it",
        ));
    }
    if let Reported::Value(phase) = &detail.row.operation_phase
        && phase.is_in_progress()
    {
        return Err(Refusal::new(
            "an operation is still running on this Application (status.operationState)",
        ));
    }
    Ok(())
}

/// The sentence for the confirmation: what is being asked, in words that claim no effect.
pub fn sync_effect(detail: &ArgoAppDetail, options: SyncOptions) -> String {
    let target = detail
        .row
        .source
        .as_ref()
        .and_then(|s| s.target_revision.clone())
        .unwrap_or_else(|| "HEAD".to_owned());
    let differing = detail.summary.out_of_sync;
    let known = match differing {
        0 => "No resource is listed as out of sync now, so this re-applies the same revision."
            .to_owned(),
        1 => "1 resource is out of sync now; the controller may change more.".to_owned(),
        n => format!("{n} resources are out of sync now; the controller may change more."),
    };
    let named = options.named();
    let prune = if named.is_empty() {
        String::new()
    } else {
        format!(" Options: {}.", named.join(", "))
    };
    format!(
        "Asks Argo CD to sync {} to the revision its source targets ({target}).{prune} {known}",
        detail.row.name
    )
}

fn describe(r: &ArgoResource) -> String {
    match &r.namespace {
        Some(ns) => format!("{} {ns}/{}", r.kind, r.name),
        None => format!("{} {}", r.kind, r.name),
    }
}

/// The warnings a sync confirmation carries. Empty when nothing is listed as out of sync and
/// nothing would be pruned.
pub fn sync_warnings(detail: &ArgoAppDetail, options: SyncOptions) -> Vec<DeliveryWarning> {
    let mut out = Vec::new();
    if !detail.summary.out_of_sync_resources.is_empty() {
        let mut lines: Vec<String> = detail
            .summary
            .out_of_sync_resources
            .iter()
            .map(describe)
            .collect();
        lines.push(
            "A sync replaces live values with Git's. Edits made directly in the cluster are lost."
                .to_owned(),
        );
        out.push(DeliveryWarning {
            kind: WarningKind::ManagedObjectsOverwritten,
            title: "This application owns objects that differ from Git".to_owned(),
            lines,
        });
    }
    if options.force || options.replace {
        out.push(DeliveryWarning {
            kind: WarningKind::Disruptive,
            title: if options.replace {
                "Replace is on".to_owned()
            } else {
                "Force is on".to_owned()
            },
            lines: vec![
                "Objects that cannot be patched are deleted and created again; pods restart and \
                 live fields that are not in Git are dropped."
                    .to_owned(),
            ],
        });
    }
    if options.prune && detail.summary.requires_pruning > 0 {
        out.push(DeliveryWarning {
            kind: WarningKind::ManagedObjectsOverwritten,
            title: "Prune is on".to_owned(),
            lines: vec![format!(
                "{} resources are listed as needing to be pruned and would be deleted.",
                detail.summary.requires_pruning
            )],
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::json::tests::object;
    use super::*;
    use serde_json::json;

    // provenance for the patch shapes: `pending`. Derived from the Argo CD docs as recalled, not
    // re-read this session (no network): the refresh annotation `argocd.argoproj.io/refresh`
    // with values `normal` and `hard` (Argo CD "Architecture"/"Application" docs), and
    // `Application.operation.sync` (the field the API server's sync writes; `prune` and
    // `revision` are `SyncOperation` fields). The CRD has no status subresource, so a main
    // resource merge patch reaches `operation`. Verification on a kind cluster is task 10e.

    fn detail(fields: Value) -> ArgoAppDetail {
        ArgoAppDetail::from_object(&object("argocd", "payments-gateway", "7", fields))
    }

    #[test]
    fn refresh_sets_only_the_annotation_and_a_pending_one_is_refused() {
        let d = detail(json!({"spec": {"project": "payments"}}));
        assert_eq!(
            refresh_patch(&d, RefreshKind::Normal),
            Ok(json!({"metadata": {"annotations": {"argocd.argoproj.io/refresh": "normal"}}}))
        );
        assert_eq!(
            refresh_patch(&d, RefreshKind::Hard),
            Ok(json!({"metadata": {"annotations": {"argocd.argoproj.io/refresh": "hard"}}}))
        );
        let mut pending = d.clone();
        pending.refresh_requested = Some("normal".into());
        assert!(refresh_patch(&pending, RefreshKind::Normal).is_err());
    }

    #[test]
    fn sync_writes_operation_sync_and_nothing_else() {
        let d = detail(json!({"spec": {"project": "payments"}}));
        assert_eq!(
            sync_patch(
                &d,
                SyncOptions {
                    prune: false,
                    ..SyncOptions::default()
                }
            ),
            Ok(json!({"operation": {"sync": {"prune": false}}}))
        );
        assert_eq!(
            sync_patch(
                &d,
                SyncOptions {
                    prune: true,
                    ..SyncOptions::default()
                }
            ),
            Ok(json!({"operation": {"sync": {"prune": true}}}))
        );
    }

    #[test]
    fn sync_is_refused_while_an_operation_exists_or_runs() {
        let with_operation = detail(json!({"operation": {"sync": {}}}));
        assert!(sync_patch(&with_operation, SyncOptions::default()).is_err());
        let running = detail(json!({"status": {"operationState": {"phase": "Running"}}}));
        assert!(sync_patch(&running, SyncOptions::default()).is_err());
        let finished = detail(json!({"status": {"operationState": {"phase": "Succeeded"}}}));
        assert!(sync_patch(&finished, SyncOptions::default()).is_ok());
        // A phase the app does not know is not "running": it cannot be told, and the request is
        // allowed; the server's dry run and the controller are the check (rule A1 shows the
        // unsupported value on the row).
        let strange = detail(json!({"status": {"operationState": {"phase": "Paused"}}}));
        assert!(strange.row.operation_phase.is_unsupported());
    }

    #[test]
    fn the_out_of_sync_resources_are_the_warning_and_a_clean_app_has_none() {
        let d = detail(json!({"status": {"resources": [
            {"kind": "Deployment", "name": "payments-gateway", "namespace": "payments", "status": "OutOfSync", "version": "v1", "group": "apps"},
            {"kind": "Service", "name": "payments-gateway", "namespace": "payments", "status": "Synced"},
            {"kind": "ConfigMap", "name": "payments-gateway-config", "namespace": "payments", "status": "OutOfSync", "requiresPruning": true}
        ]}}));
        let warnings = sync_warnings(
            &d,
            SyncOptions {
                prune: false,
                ..SyncOptions::default()
            },
        );
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].kind, WarningKind::ManagedObjectsOverwritten);
        assert_eq!(
            warnings[0].lines[..2],
            [
                "Deployment payments/payments-gateway".to_owned(),
                "ConfigMap payments/payments-gateway-config".to_owned()
            ]
        );
        assert_eq!(
            sync_warnings(
                &d,
                SyncOptions {
                    prune: true,
                    ..SyncOptions::default()
                }
            )
            .len(),
            2
        );
        let clean = detail(json!({"status": {"resources": [
            {"kind": "Service", "name": "s", "namespace": "p", "status": "Synced"}]}}));
        assert_eq!(sync_warnings(&clean, SyncOptions::default()).len(), 0);
        assert!(
            sync_effect(&clean, SyncOptions::default()).contains("re-applies the same revision")
        );
        assert!(sync_effect(&d, SyncOptions::default()).contains("2 resources are out of sync"));
    }
}
