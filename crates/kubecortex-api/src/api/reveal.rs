//! `Api::prepare_reveal` and `Api::reveal`: the secret reveal, a gated read that shares the
//! confirmation gate with `Api::confirm` (rules A4, A5, D7).

use super::{Api, Ticket};
use crate::actions::{Confirmation, gate_refusal, target_of};
use crate::reveal::{REVEAL_LIFETIME, RevealPlan, Revealed};
use kubecortex_core::{ObjectRef, QueryError, QueryErrorKind, ResourceKind};

impl Api {
    /// Reads a secret's resource version, whether `key` exists and its size, and runs the
    /// permission check for `get secrets` in its namespace. Reads no value. The plan is bound to
    /// the context's current epoch and to the resource version that was read (rule A5).
    pub fn prepare_reveal(
        &self,
        target: ObjectRef,
        key: String,
    ) -> Ticket<Result<RevealPlan, QueryError>> {
        // The span names the secret and the key, never a value (rule D7).
        let span = tracing::info_span!(
            "prepare_reveal",
            context = %target.context,
            namespace = ?target.namespace,
            name = %target.name,
            key = %key,
        );
        let epoch = self.gate.epoch(&target.context);
        let needs_typed_name = self.gate.is_protected(&target.context);
        let backend_call = match check_secret(&target, &key) {
            Some(refusal) => Err(refusal),
            None => Ok(self.backend.prepare_reveal(&target, &key)),
        };
        self.spawn_ticket(span, async move {
            let check = backend_call?.await?;
            if check.resource_version.is_empty() {
                return Err(refused(
                    &target,
                    QueryErrorKind::Other,
                    "the backend reported no resource version, so the reveal cannot be bound \
                     to the secret that was shown"
                        .to_owned(),
                ));
            }
            Ok(RevealPlan::new(target, key, check, epoch, needs_typed_name))
        })
    }

    /// Reveals one key if the gate lets it through, with the same checks as [`Api::confirm`]
    /// through one shared function: the context epoch is unchanged, the permission check was
    /// allowed, and on a protected context the typed name equals the secret's name. A refusal is
    /// [`QueryErrorKind::Refused`] and nothing is read. Otherwise the backend reads the value
    /// bound to the plan's resource version: a secret that changed since is
    /// [`QueryErrorKind::Conflict`], never the newer value (rule A5). The value expires 60
    /// seconds after the clock's time at the reveal.
    pub fn reveal(
        &self,
        plan: RevealPlan,
        confirmation: Confirmation,
    ) -> Ticket<Result<Revealed, QueryError>> {
        let span = tracing::info_span!(
            "reveal",
            context = %plan.target().context,
            namespace = ?plan.target().namespace,
            name = %plan.target().name,
            key = %plan.key(),
        );
        let gate = std::sync::Arc::clone(&self.gate);
        let backend = std::sync::Arc::clone(&self.backend);
        let clock = std::sync::Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            if let Some(reason) = gate_refusal(
                plan.target(),
                crate::production::ChangeKind::SecretReveal,
                plan.epoch(),
                plan.needs_typed_name(),
                &confirmation,
                &gate,
                || plan.permission_refusal(),
            ) {
                tracing::info!(%reason, "reveal refused");
                return Err(refused(plan.target(), QueryErrorKind::Refused, reason));
            }
            let value = backend
                .reveal_secret_key(plan.target(), plan.key(), plan.resource_version())
                .await?;
            let expires_at = clock.now().checked_add(REVEAL_LIFETIME).ok_or_else(|| {
                refused(
                    plan.target(),
                    QueryErrorKind::Other,
                    "the clock is too close to its limit to set an expiry".to_owned(),
                )
            })?;
            Ok(Revealed::new(plan.key().to_owned(), expires_at, value))
        })
    }
}

/// Why `key` of `target` cannot be revealed, found before any call to the cluster.
fn check_secret(target: &ObjectRef, key: &str) -> Option<QueryError> {
    if target.kind != ResourceKind::Secret {
        return Some(refused(
            target,
            QueryErrorKind::Other,
            format!("only a Secret can be revealed, not a {}", target.kind),
        ));
    }
    if target.namespace.is_none() {
        return Some(refused(
            target,
            QueryErrorKind::Other,
            "a Secret needs a namespace".to_owned(),
        ));
    }
    if key.is_empty() {
        return Some(refused(
            target,
            QueryErrorKind::Other,
            "name the key to reveal".to_owned(),
        ));
    }
    None
}

fn refused(target: &ObjectRef, kind: QueryErrorKind, message: String) -> QueryError {
    QueryError {
        kind,
        target: target_of(target),
        message,
    }
}
