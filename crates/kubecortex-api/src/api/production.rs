//! Production is PR-only on `Api` (rule A11): the gate the screens ask before they offer a
//! control, the pull request draft with its Git source, the linked repositories and turning the
//! production flag off. Every prepare path also refuses on its own (see `crate::production`),
//! so a screen that skips [`Api::production_gate`] still changes nothing.

use super::{Api, Ticket};
use crate::production::{
    self, ChangeKind, GitSource, LinkedRepo, LinkedRepoError, ProductionDraft, ProductionFlagError,
    ProductionVerdict, find_source,
};
use kubecortex_capability::audit::{AuditRecord, OUTCOME_OK, Source as AuditSource};
use kubecortex_core::{
    ContextId, McpChange, ObjectMarks, ObjectRef, PullRequestDraft, QueryError, QueryResult,
    Target, TrackingKnowledge,
};
use std::sync::Arc;

impl Api {
    /// The A11 refusal for `kind` on `context` as the typed error a prepare call returns
    /// (`Unsupported`, nothing sent), or `None` when the normal confirmation applies.
    pub(super) fn a11_refusal(
        &self,
        context: &ContextId,
        target: Target,
        kind: ChangeKind,
    ) -> Option<QueryError> {
        production::refusal(self.gate.is_protected(context), context, kind)
            .map(|reason| production::refusal_error(target, reason))
    }

    /// Whether `context` is production (the protected flag, from Settings or
    /// [`Api::set_protected`]), read live.
    pub fn is_production(&self, context: &ContextId) -> bool {
        self.gate.is_protected(context)
    }

    /// What A11 says about offering `kind` on `context` now: confirm as usual, a pull request
    /// draft only ([`Api::draft_pull_request`]), or `Unsupported` with the reason to show in
    /// place of the control. Reads the live flag; calls nothing.
    pub fn production_gate(&self, context: &ContextId, kind: ChangeKind) -> ProductionVerdict {
        production::verdict(self.gate.is_protected(context), context, kind)
    }

    /// Writes `change` up as a pull request draft with where it would go: the Argo CD or Flux
    /// object that owns the target, else a linked repository, or a `Pick` list when several
    /// match. `Unsupported` when the change cannot be a draft or no Git source is known; there
    /// is never an apply fallback. Reads the object's labels and Argo CD's tracking method;
    /// changes nothing, creates no branch and contacts no Git host.
    pub fn draft_pull_request(&self, change: McpChange, why: String) -> Ticket<ProductionDraft> {
        let context = change.context().clone();
        let span = tracing::info_span!("draft_pull_request", context = %context);
        let kind = ChangeKind::of_change(&change);
        let refused = match production::verdict(true, &context, kind) {
            ProductionVerdict::PullRequest => None,
            ProductionVerdict::Allowed => Some(format!(
                "{} is confirmed as usual, even on production (A11); it is not drafted",
                kind.label()
            )),
            ProductionVerdict::Unsupported { reason } => Some(reason),
        };
        let object = match &change {
            McpChange::Cluster { target, .. }
            | McpChange::EditYaml { target, .. }
            | McpChange::SuspendCronJob { target, .. }
            | McpChange::SetImage { target, .. } => Some(target.clone()),
            McpChange::Helm { .. }
            | McpChange::ArgoRefresh { .. }
            | McpChange::ArgoSync { .. }
            | McpChange::FluxReconcile { .. }
            | McpChange::FluxSuspend { .. }
            | McpChange::FluxResume { .. }
            | McpChange::Rollout { .. } => None,
        };
        let (Some(object), None) = (object, &refused) else {
            let reason = refused.unwrap_or_else(|| {
                format!("{} has no object to draft against (A11)", kind.label())
            });
            return self.spawn_ticket(span, async move { ProductionDraft::Unsupported { reason } });
        };
        let lookup = self.source_lookup(&object);
        self.spawn_ticket(span, async move {
            let draft = Box::new(PullRequestDraft::of(change, why));
            match lookup.await {
                QueryResult::Value(snapshot) => match snapshot.value {
                    GitSource::NoSource { unchecked } => ProductionDraft::Unsupported {
                        reason: production::no_source_reason(&draft.target, unchecked.as_deref()),
                    },
                    source @ (GitSource::Delivery(_)
                    | GitSource::Linked { .. }
                    | GitSource::Pick { .. }) => ProductionDraft::PullRequest { draft, source },
                },
                QueryResult::Unsupported { reason } => ProductionDraft::Unsupported {
                    reason: format!("the Git source of {} is not known: {reason}", draft.target),
                },
                QueryResult::Error(e) => ProductionDraft::Unsupported {
                    reason: format!(
                        "the Git source of {} could not be read: {}",
                        draft.target, e.message
                    ),
                },
            }
        })
    }

    /// Where a change to `object` would go (see [`find_source`]): its labels and annotations
    /// and Argo CD's tracking method are read; an unreadable tracking method is not a guess,
    /// it is carried in the result's `unchecked`. A failed label read is the error.
    pub fn git_source(&self, object: &ObjectRef) -> Ticket<QueryResult<GitSource>> {
        let span =
            tracing::info_span!("git_source", context = %object.context, name = %object.name);
        let lookup = self.source_lookup(object);
        self.spawn_ticket(span, lookup)
    }

    fn source_lookup(
        &self,
        object: &ObjectRef,
    ) -> impl std::future::Future<Output = QueryResult<GitSource>> + Send + 'static {
        let marks = self.backend.object_marks(object);
        let tracking = self.backend.argo_tracking(&object.context);
        let repos = self.production_repos.of(&object.context);
        let clock = Arc::clone(&self.clock);
        let object = object.clone();
        async move {
            let marks = marks.await;
            let tracking = match tracking.await {
                QueryResult::Value(s) => s.value,
                QueryResult::Unsupported { reason } => TrackingKnowledge::Unknown { reason },
                QueryResult::Error(e) => TrackingKnowledge::Unknown { reason: e.message },
            };
            super::reads::stamp_snapshot(
                super::delivery_watch::map_result(&marks, |m: &ObjectMarks| {
                    find_source(&object, m, &tracking, &repos)
                }),
                clock.as_ref(),
            )
        }
    }

    /// Links a repository to its context, replacing one linked at the same address.
    ///
    /// # Errors
    ///
    /// [`LinkedRepoError`]: an empty address or branch, a credential in the address, no path
    /// rule, or a path outside the repository.
    pub fn link_repo(&self, repo: LinkedRepo) -> Result<(), LinkedRepoError> {
        let linked = self.production_repos.link(repo);
        (self.repaint)();
        linked
    }

    /// Unlinks the repository at `url` from `context`. Returns whether one was linked.
    pub fn unlink_repo(&self, context: &ContextId, url: &str) -> bool {
        let unlinked = self.production_repos.unlink(context, url);
        (self.repaint)();
        unlinked
    }

    /// The repositories linked to `context`, by their order then address.
    pub fn linked_repos(&self, context: &ContextId) -> Vec<LinkedRepo> {
        self.production_repos.of(context)
    }

    /// Turns production off for `context`: `typed` must be the context's name exactly. Clears
    /// both the Settings list and the in-app mark, and records the change in the activity log
    /// (the app's audit path). Turning it off removes the pull request requirement; that is the
    /// owner's call, and KubeCortex AI does not make it.
    ///
    /// # Errors
    ///
    /// [`ProductionFlagError::NameMismatch`] (nothing changed), `NotProduction`, or `Settings`
    /// when the settings file could not be written (the flag stays on).
    pub fn turn_off_production(
        &self,
        context: &ContextId,
        typed: &str,
    ) -> Result<(), ProductionFlagError> {
        if typed != context.as_str() {
            return Err(ProductionFlagError::NameMismatch {
                context: context.clone(),
            });
        }
        if !self.gate.is_protected(context) {
            return Err(ProductionFlagError::NotProduction {
                context: context.clone(),
            });
        }
        let store = self.settings_store();
        if store.is_protected(context.as_str()) {
            store.clear_protected(context.as_str())?;
        }
        self.gate.set_protected(context, false);
        // The durable record rule A11 asks for. Bookkeeping fails open (a lost line never
        // blocks the change the user typed the name for), and the context name is no secret.
        self.w7.audit.record(AuditRecord {
            source: AuditSource::Ui,
            tool: "production flag turned off".to_owned(),
            args: serde_json::json!({"by": "user, typed context name"}),
            app: None,
            cluster: Some(context.as_str().to_owned()),
            resource: None,
            decision: "approved",
            outcome: OUTCOME_OK,
            error: None,
            result_bytes: None,
        });
        tracing::info!(%context, "production turned off with the typed name (A11)");
        (self.repaint)();
        Ok(())
    }
}
