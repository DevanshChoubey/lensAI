//! The create plan: an `ExternalSecret` manifest, dry-run and ready to confirm. The same gate as
//! every action (locked app, context epoch, dry run accepted, typed name on a protected
//! context; rules A4, A5). Only an `ExternalSecret` can pass through it, so a Secret (and its
//! values) never can (rule D7).

use crate::actions::{Confirmation, ContextGate, gate_refusal_named};
use kubecortex_core::DryRun;
use kubecortex_core::esync::{CreateTarget, EsoKind};
#[cfg(feature = "fixtures")]
use kubecortex_core::{QueryError, QueryErrorKind, Target};
use serde_json::Value;

/// A create read, dry-run and ready to confirm. Opaque: only `Api::prepare_esync_create` makes
/// one. Not `Clone`.
#[derive(Debug)]
pub struct EsyncCreatePlan {
    target: CreateTarget,
    body: Value,
    yaml: String,
    dry_run: DryRun,
    epoch: u64,
    needs_typed_name: bool,
}

/// Why `body` may not be created through this path, if it may not: it must be an
/// `ExternalSecret` of the target's version, name and namespace. `None` when it is.
pub(crate) fn kind_refusal(target: &CreateTarget, body: &Value) -> Option<String> {
    let text = |path: &[&str]| {
        path.iter()
            .try_fold(body, |v, k| v.get(*k))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let checks = [
        (
            text(&["kind"]),
            EsoKind::ExternalSecret.kind_name().to_owned(),
            "kind",
        ),
        (
            text(&["apiVersion"]),
            target.version.api_version(),
            "apiVersion",
        ),
        (
            text(&["metadata", "name"]),
            target.name.clone(),
            "metadata.name",
        ),
        (
            text(&["metadata", "namespace"]),
            target.namespace.clone(),
            "metadata.namespace",
        ),
    ];
    checks.into_iter().find_map(|(got, want, field)| {
        (got != want).then(|| {
            format!("{field} is '{got}', but only an ExternalSecret '{want}' can be created here")
        })
    })
}

#[cfg(feature = "fixtures")]
pub(crate) fn refused_error(target: &CreateTarget, message: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: Target {
            context: target.context.clone(),
            namespace: Some(target.namespace.clone()),
            kind: EsoKind::ExternalSecret.kind_name().to_owned(),
            name: Some(target.name.clone()),
        },
        message,
    }
}

impl EsyncCreatePlan {
    pub(crate) fn new(
        target: CreateTarget,
        body: Value,
        yaml: String,
        dry_run: DryRun,
        epoch: u64,
        needs_typed_name: bool,
    ) -> Self {
        Self {
            target,
            body,
            yaml,
            dry_run,
            epoch,
            needs_typed_name,
        }
    }

    /// The object that would be created.
    pub fn target(&self) -> &CreateTarget {
        &self.target
    }

    /// The YAML shown to the user: exactly what is sent, as JSON, is derived from it.
    pub fn yaml(&self) -> &str {
        &self.yaml
    }

    /// What the server's dry run said, to show before the real call (rule A4).
    pub fn dry_run(&self) -> &DryRun {
        &self.dry_run
    }

    /// Whether the dialog must ask for the typed name (the context is protected).
    pub fn needs_typed_name(&self) -> bool {
        self.needs_typed_name
    }

    /// The sentence naming the effect: what KubeCortex AI writes and what the controller then does.
    pub fn effect(&self) -> String {
        format!(
            "Creates ExternalSecret {}/{} ({}) from the form. The External Secrets controller then creates the Secret from the store; KubeCortex AI never writes or reads its values. This only requests the work: the effect depends on the controller and is not verified by this app.",
            self.target.namespace,
            self.target.name,
            self.target.version.api_version(),
        )
    }

    pub(crate) fn body(&self) -> &Value {
        &self.body
    }

    pub(crate) fn refusal(
        &self,
        confirmation: &Confirmation,
        gate: &ContextGate,
    ) -> Option<String> {
        gate_refusal_named(
            &self.target.context,
            &self.target.name,
            crate::production::ChangeKind::ExternalSecretCreate,
            self.epoch,
            self.needs_typed_name,
            confirmation,
            gate,
            || match &self.dry_run {
                DryRun::Accepted { .. } => kind_refusal(&self.target, &self.body),
                DryRun::Rejected(error) => Some(format!(
                    "the server's dry run rejected this change: {}",
                    error.message
                )),
                DryRun::NotOffered { reason } => Some(format!(
                    "this action must be dry-run first and no dry run was offered: {reason}"
                )),
            },
        )
    }
}
