//! `Api::prepare_apply` and `Api::apply`: Edit YAML's engine (rules A4, A5, A9, D5, D7). The
//! logic that does not need a cluster is in `crate::apply`, so every backend gets the same
//! answers.

use super::{Api, Ticket};
use crate::actions::{Confirmation, target_of};
use crate::apply::{
    ApplyPlan, PlanParts, ReplaceOutcome, ReplacePreview, field_changes, identity, key_line,
    line_diff, owners, parse, rebind_version, resource_version,
};
use crate::backend::ClusterBackend;
use kubecortex_core::{
    ApplyCheck, ApplyConflict, ApplyOutcome, Compared, DryRun, ObjectRef, QueryError,
    QueryErrorKind, ResourceKind,
};
use serde_yaml::Value;
use std::sync::Arc;

impl Api {
    /// Checks `edited`, the text the user changed from `target`'s YAML, and asks the server for
    /// a strict dry run of replacing the object with it. Changes nothing on the cluster. The
    /// plan carries the checks, a line diff and the field changes, all computed here from the
    /// live object and the server's result (rule C5), and is bound to the `resourceVersion` the
    /// text says it was opened at and to the context's current epoch (rule A5).
    ///
    /// A text that cannot be applied (not YAML, a changed identity, no `resourceVersion`) is a
    /// plan whose checks say so and which `apply` refuses; only a failure to reach the cluster
    /// is the `Err`. Secrets are refused outright: their values must not pass through an editor
    /// (rule D7).
    pub fn prepare_apply(
        &self,
        target: ObjectRef,
        edited: String,
    ) -> Ticket<Result<ApplyPlan, QueryError>> {
        // The text is never a tracing field (rule D7); only the object is.
        let span = tracing::info_span!(
            "prepare_apply",
            context = %target.context,
            kind = %target.kind,
            namespace = ?target.namespace,
            name = %target.name,
        );
        let kind = crate::production::ChangeKind::Apply;
        if let Some(error) =
            self.a11_refusal(&target.context, crate::actions::target_of(&target), kind)
        {
            return self.spawn_ticket(span, async move { Err(error) });
        }
        let prep = Prep {
            epoch: self.gate.epoch(&target.context),
            needs_typed_name: self.gate.is_protected(&target.context),
            target,
            edited,
        };
        let refusal = refuse_target(&prep.target);
        let backend = Arc::clone(&self.backend);
        self.spawn_ticket(span, async move {
            match refusal {
                Some(error) => Err(error),
                None => prep.build(backend.as_ref()).await.map_err(|error| *error),
            }
        })
    }

    /// "Reload, keep my edits": `text` with its `metadata.resourceVersion` line set to the
    /// version the cluster has now (`conflict.now_version`), so a fresh dry run compares it with
    /// the object as it is. `None` when the text has no such line to change; the text is then
    /// the user's to fix.
    ///
    /// This is a rebase and never a force (rule A5): nothing is merged, nothing is sent and
    /// nothing is applied. The result needs its own `prepare_apply`, a new confirmation and the
    /// new version as the replace's precondition, so a second move is a second conflict.
    #[must_use]
    pub fn rebase(text: &str, conflict: &ApplyConflict) -> Option<String> {
        rebind_version(text, &conflict.now_version)
    }

    /// Replaces the object if the gate lets the plan through. The result is
    /// [`ApplyOutcome::Cancelled`], and the cluster is not touched, when the context epoch
    /// changed since [`Api::prepare_apply`], when a check is `Invalid` or `OutOfDate`, when the
    /// server's dry run did not accept the text, or when the context is protected and the typed
    /// name is not the object's name. Otherwise the backend replaces it with the plan's version
    /// as the precondition, and a moved object comes back as [`ApplyOutcome::Conflict`], never
    /// retried (rule A5).
    pub fn apply(&self, plan: ApplyPlan, confirmation: Confirmation) -> Ticket<ApplyOutcome> {
        let span = tracing::info_span!(
            "apply",
            context = %plan.target().context,
            kind = %plan.target().kind,
            namespace = ?plan.target().namespace,
            name = %plan.target().name,
        );
        let gate = Arc::clone(&self.gate);
        let backend = Arc::clone(&self.backend);
        self.spawn_ticket(span, async move {
            if let Some(reason) = plan.refusal(&confirmation, &gate) {
                tracing::info!(%reason, "apply refused");
                return ApplyOutcome::Cancelled { reason };
            }
            let prior = plan.checks().to_vec();
            let (target, edited, version) = plan.into_request();
            match backend.replace(&target, &edited, &version).await {
                ReplaceOutcome::Done { summary } => ApplyOutcome::Done { summary },
                ReplaceOutcome::Failed(error) => ApplyOutcome::Failed(error),
                ReplaceOutcome::Conflict {
                    cluster_now,
                    now_version,
                } => conflict_outcome(&target, &edited, &prior, &version, cluster_now, now_version),
            }
        })
    }
}

/// What `prepare_apply` works from.
struct Prep {
    target: ObjectRef,
    edited: String,
    epoch: u64,
    needs_typed_name: bool,
}

impl Prep {
    fn parts(&self) -> PlanParts {
        PlanParts {
            target: self.target.clone(),
            edited: self.edited.clone(),
            opened_version: String::new(),
            checks: Vec::new(),
            dry_run: DryRun::NotOffered {
                reason: "the text was not sent to the server".to_owned(),
            },
            compared: Compared::YourEdit,
            diff: Vec::new(),
            changes: Vec::new(),
            conflict: None,
            epoch: self.epoch,
            needs_typed_name: self.needs_typed_name,
        }
    }

    /// A plan for text that cannot be applied: one `Invalid` check and nothing sent.
    fn not_sent(&self, check: ApplyCheck) -> ApplyPlan {
        ApplyPlan::new(PlanParts {
            checks: vec![check],
            ..self.parts()
        })
    }

    async fn build(self, backend: &dyn ClusterBackend) -> Result<ApplyPlan, Box<QueryError>> {
        let target = &self.target;
        let doc = match parse(&self.edited) {
            Ok(doc) => doc,
            Err(check) => return Ok(self.not_sent(check)),
        };
        let Some(opened) = resource_version(&doc) else {
            let line = key_line(&self.edited, &["metadata"]);
            return Ok(self.not_sent(ApplyCheck::Invalid {
                line,
                message: "metadata.resourceVersion is missing; the editor needs the version it \
                          was opened at to refuse a stale apply"
                    .to_owned(),
            }));
        };
        if let Err(check) = identity(&doc, &self.edited, target) {
            return Ok(self.not_sent(check));
        }
        let preview = backend
            .replace_dry_run(target, &self.edited, &opened)
            .await?;
        let Ok(live_doc) = parse(&preview.live) else {
            return Err(boxed_failure(
                target,
                "the cluster's copy of the object could not be read as YAML",
            ));
        };
        let Some(now) = resource_version(&live_doc) else {
            return Err(boxed_failure(
                target,
                "the backend reported no resource version for the object, so the edit cannot \
                 be bound to it",
            ));
        };
        let moved = now != opened;
        let (compared, compared_text, compared_doc) = compared_with(&preview, &self.edited, &doc);
        let changes = field_changes(&live_doc, &compared_doc);
        let dry_run = worded_dry_run(preview.dry_run, compared, changes.len());
        let checks = checks_for(&dry_run, &live_doc, &opened, &now);
        let conflict = moved.then(|| ApplyConflict {
            cluster_now: preview.live.clone(),
            now_version: now.clone(),
            changes_now: field_changes(&live_doc, &doc),
            checks: checks.clone(),
        });
        Ok(ApplyPlan::new(PlanParts {
            opened_version: opened.clone(),
            checks,
            diff: line_diff(&preview.live, &compared_text),
            changes,
            dry_run,
            compared,
            conflict,
            ..self.parts()
        }))
    }
}

/// An accepted dry run, worded as the mock words it, with the number of fields that differ from
/// the object now. Every backend gets the same sentence (rule C5). When the diff is against the
/// user's text, because the server gave no object, the backend's own words stay.
fn worded_dry_run(dry_run: DryRun, compared: Compared, changed: usize) -> DryRun {
    match (dry_run, compared) {
        (DryRun::Accepted { .. }, Compared::ServerResult) => {
            let how = match changed {
                0 => "nothing changes".to_owned(),
                1 => "1 field changes; nothing else moves".to_owned(),
                n => format!("{n} fields change; nothing else moves"),
            };
            DryRun::Accepted {
                summary: format!(
                    "The cluster accepted your edit as field manager kubecortex. Compared with the \
                     object now, {how}."
                ),
            }
        }
        (other, Compared::ServerResult | Compared::YourEdit) => other,
    }
}

/// The Checks panel: validity (only when the server accepted), version, then ownership.
fn checks_for(dry_run: &DryRun, live: &Value, opened: &str, now: &str) -> Vec<ApplyCheck> {
    let mut checks = Vec::new();
    match dry_run {
        DryRun::Accepted { .. } => checks.push(ApplyCheck::SchemaValid),
        // A dry run refused only because the object moved is the conflict, which "Out of date"
        // below already says; it is not a verdict on the text.
        DryRun::Rejected(error) if error.kind != QueryErrorKind::Conflict => {
            checks.push(ApplyCheck::Refused {
                message: error.message.clone(),
            });
        }
        DryRun::Rejected(_) | DryRun::NotOffered { .. } => {}
    }
    checks.push(if now == opened {
        ApplyCheck::UpToDate {
            resource_version: now.to_owned(),
        }
    } else {
        ApplyCheck::OutOfDate {
            opened: opened.to_owned(),
            now: now.to_owned(),
        }
    });
    checks.extend(
        owners(live)
            .into_iter()
            .map(|(kind, name)| ApplyCheck::OwnedBy { kind, name }),
    );
    checks
}

/// The Checks panel for a conflict found when the confirmed replace ran: the plan's verdict on
/// the text (the dry run it was confirmed on), then "Out of date" for the moved version, then
/// the owners of the object as the cluster has it now (none when its copy cannot be read).
fn conflict_checks(
    prior: &[ApplyCheck],
    live: Option<&Value>,
    opened: &str,
    now: &str,
) -> Vec<ApplyCheck> {
    let mut checks: Vec<ApplyCheck> = prior
        .iter()
        .filter(|c| matches!(c, ApplyCheck::SchemaValid | ApplyCheck::Refused { .. }))
        .cloned()
        .collect();
    checks.push(ApplyCheck::OutOfDate {
        opened: opened.to_owned(),
        now: now.to_owned(),
    });
    checks.extend(
        live.into_iter()
            .flat_map(owners)
            .map(|(kind, name)| ApplyCheck::OwnedBy { kind, name }),
    );
    checks
}

/// What the diff is taken against: the server's result when the dry run gave one, else the
/// user's text.
fn compared_with(preview: &ReplacePreview, edited: &str, doc: &Value) -> (Compared, String, Value) {
    let result = match (&preview.dry_run, &preview.server_result) {
        (DryRun::Accepted { .. }, Some(text)) => parse(text).ok().map(|d| (text.clone(), d)),
        (DryRun::Accepted { .. } | DryRun::Rejected(_) | DryRun::NotOffered { .. }, _) => None,
    };
    match result {
        Some((text, parsed)) => (Compared::ServerResult, text, parsed),
        None => (Compared::YourEdit, edited.to_owned(), doc.clone()),
    }
}

/// Words a server conflict as the "Cluster now" / "Your edit" comparison. If either text cannot
/// be read as YAML the comparison is empty but the conflict is still reported.
fn conflict_outcome(
    target: &ObjectRef,
    edited: &str,
    prior: &[ApplyCheck],
    opened: &str,
    cluster_now: String,
    now_version: String,
) -> ApplyOutcome {
    let checks = |live: Option<&Value>| conflict_checks(prior, live, opened, &now_version);
    match (parse(&cluster_now), parse(edited)) {
        (Ok(now), Ok(mine)) => ApplyOutcome::Conflict(ApplyConflict {
            changes_now: field_changes(&now, &mine),
            checks: checks(Some(&now)),
            cluster_now,
            now_version,
        }),
        (Err(_), _) | (_, Err(_)) => {
            tracing::warn!(name = %target.name, "a conflict's texts could not be compared");
            ApplyOutcome::Conflict(ApplyConflict {
                checks: checks(None),
                cluster_now,
                now_version,
                changes_now: Vec::new(),
            })
        }
    }
}

fn refuse_target(target: &ObjectRef) -> Option<QueryError> {
    if target.kind == ResourceKind::Secret {
        return Some(QueryError {
            kind: QueryErrorKind::Unsupported,
            ..failure(
                target,
                "Secrets cannot be edited as YAML: their values would pass through the editor, \
                 the diff and the clipboard. Reveal one key at a time instead",
            )
        });
    }
    if target.kind.is_namespaced() && target.namespace.is_none() {
        return Some(failure(
            target,
            &format!("a {} needs a namespace", target.kind),
        ));
    }
    None
}

fn boxed_failure(target: &ObjectRef, message: &str) -> Box<QueryError> {
    Box::new(failure(target, message))
}

fn failure(target: &ObjectRef, message: &str) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target_of(target),
        message: message.to_owned(),
    }
}
