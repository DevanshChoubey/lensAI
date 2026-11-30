//! The fixture's Wave 11 Secret sync reads and `ExternalSecret` create. The External Secrets
//! objects themselves are scripted in `Scenario::delivery.objects` (so the Wave 10 version
//! tracking serves the force-sync patch); this file adds the Secret metadata and pod uses, and
//! records creates. Every name is fictional (rule E7). Shapes follow the external-secrets.io API
//! reference read on 2026-11-30; nothing here claims to be observed operator behaviour.

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; the fixture returns it as is"
)]

use super::{FixtureBackend, Scenario, Step, io, scope_namespace, target, unknown_context_error};
use crate::esync::{kind_refusal, refused_error};
use lensai_core::esync::{
    CreateTarget, EsoKind, EsoVersion, EsyncInputs, EsyncRead, GROUP, Listed, PodSecretUses,
    SecretMeta,
};
use lensai_core::{
    ActionOutcome, ContextId, CustomObject, DryRun, NamespaceScope, OperatorFamily,
    OperatorPresence, QueryError, QueryErrorKind, QueryResult,
};
use serde_json::Value;
use std::sync::{Arc, Mutex, PoisonError};

/// An `ExternalSecret` the fixture accepted to create.
#[derive(Debug, Clone, PartialEq)]
pub struct CreatedExternalSecret {
    /// Where.
    pub target: CreateTarget,
    /// The manifest as sent.
    pub body: Value,
}

/// A shared list of creates. Equal when it is the same list (identity), so a `Scenario` can still
/// derive `PartialEq`.
#[derive(Debug, Clone, Default)]
pub struct CreatedLog(Arc<Mutex<Vec<CreatedExternalSecret>>>);

impl PartialEq for CreatedLog {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for CreatedLog {}

/// What one context shows beyond its scripted External Secrets objects.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EsyncScenario {
    /// Secret metadata (names and owners; never data).
    pub secrets: Vec<SecretMeta>,
    /// Pods and the Secrets they use.
    pub pods: Vec<PodSecretUses>,
    /// The creates the fixture accepted.
    pub created: CreatedLog,
}

/// The last full list a script delivers for `kind`, or why there is none.
fn scripted(scenario: &Scenario, kind: EsoKind) -> Listed<Vec<CustomObject>> {
    let key = (GROUP.to_owned(), kind.plural().to_owned());
    let Some(steps) = scenario.delivery.objects.get(&key) else {
        return Listed::Items(Vec::new());
    };
    let last = steps.iter().rev().find_map(|s| match s {
        Step::Rows(rows, _) => Some(Listed::Items(rows.clone())),
        Step::Failed(_, why) | Step::Unsupported(why) => Some(Listed::Unavailable {
            reason: why.clone(),
        }),
        Step::Dropped | Step::Wait(_) | Step::Until(_) | Step::Hang => None,
    });
    last.unwrap_or(Listed::Items(Vec::new()))
}

fn in_scope(namespace: Option<&String>, want: Option<&String>) -> bool {
    match (want, namespace) {
        (Some(w), Some(n)) => w == n,
        (Some(_), None) | (None, _) => true,
    }
}

fn narrowed(list: Listed<Vec<CustomObject>>, want: Option<&String>) -> Listed<Vec<CustomObject>> {
    match list {
        Listed::Items(items) => Listed::Items(
            items
                .into_iter()
                .filter(|o| o.namespace.is_none() || in_scope(o.namespace.as_ref(), want))
                .collect(),
        ),
        Listed::Unavailable { reason } => Listed::Unavailable { reason },
    }
}

impl FixtureBackend {
    fn esync_presence(scenario: &Scenario) -> Option<OperatorPresence> {
        scenario
            .delivery
            .presence
            .as_ref()?
            .iter()
            .find(|s| s.family == OperatorFamily::ExternalSecrets)
            .map(|s| s.presence.clone())
    }

    pub(super) fn esync_read_fixture(
        &self,
        context: &ContextId,
        scope: &NamespaceScope,
    ) -> QueryResult<EsyncRead> {
        let shown = target(context, None, "ExternalSecret");
        let Some(scenario) = self.scenario(context) else {
            return QueryResult::Error(unknown_context_error(shown));
        };
        let Some(presence) = Self::esync_presence(scenario) else {
            return QueryResult::Unsupported {
                reason: "the fixture has no script for External Secrets presence".to_owned(),
            };
        };
        let served = match presence {
            OperatorPresence::Installed { served_versions } => served_versions,
            other @ (OperatorPresence::NotInstalled { .. }
            | OperatorPresence::NotReadable { .. }
            | OperatorPresence::UnsupportedVersion { .. }) => {
                return io::snapshot(EsyncRead::Presence(other));
            }
        };
        let Some(version) = EsoVersion::pick(&served) else {
            return QueryResult::Error(QueryError {
                kind: QueryErrorKind::Other,
                target: shown,
                message: "no served version of External Secrets is one the app reads".to_owned(),
            });
        };
        let want = scope_namespace(scope);
        let secrets = scenario
            .esync
            .secrets
            .iter()
            .filter(|s| in_scope(Some(&s.namespace), want.as_ref()))
            .cloned()
            .collect();
        let pods = scenario
            .esync
            .pods
            .iter()
            .filter(|p| in_scope(Some(&p.namespace), want.as_ref()))
            .cloned()
            .collect();
        let list = |kind| narrowed(scripted(scenario, kind), want.as_ref());
        io::snapshot(EsyncRead::Inputs(Box::new(EsyncInputs::new(
            version,
            served,
            list(EsoKind::SecretStore),
            list(EsoKind::ClusterSecretStore),
            list(EsoKind::ExternalSecret),
            list(EsoKind::ClusterExternalSecret),
            Listed::Items(secrets),
            Listed::Items(pods),
        ))))
    }

    fn exists(scenario: &Scenario, target: &CreateTarget) -> bool {
        let scripted_has = match scripted(scenario, EsoKind::ExternalSecret) {
            Listed::Items(items) => items.iter().any(|o| {
                o.name == target.name && o.namespace.as_deref() == Some(target.namespace.as_str())
            }),
            Listed::Unavailable { .. } => false,
        };
        scripted_has
            || scenario
                .esync
                .created
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .any(|c| c.target.name == target.name && c.target.namespace == target.namespace)
    }

    fn esync_check(
        &self,
        target: &CreateTarget,
        body: &Value,
    ) -> Result<(Scenario, Option<QueryError>), QueryError> {
        if let Some(why) = kind_refusal(target, body) {
            return Err(refused_error(target, why));
        }
        let Some(scenario) = self.scenario(&target.context) else {
            return Err(refused_error(target, "unknown context".to_owned()));
        };
        let taken = Self::exists(scenario, target).then(|| {
            let mut e = refused_error(
                target,
                format!(
                    "ExternalSecret {}/{} already exists",
                    target.namespace, target.name
                ),
            );
            e.kind = QueryErrorKind::Conflict;
            e
        });
        Ok((scenario.clone(), taken))
    }

    pub(super) fn esync_create_dry_run_fixture(
        &self,
        target: &CreateTarget,
        body: &Value,
    ) -> Result<DryRun, QueryError> {
        let (_, taken) = self.esync_check(target, body)?;
        Ok(match taken {
            Some(conflict) => DryRun::Rejected(conflict),
            None => DryRun::Accepted {
                summary: format!(
                    "Server dry run accepted: ExternalSecret {}/{} ({}) would be created",
                    target.namespace,
                    target.name,
                    target.version.api_version()
                ),
            },
        })
    }

    pub(super) fn esync_create_fixture(
        &self,
        target: &CreateTarget,
        body: &Value,
    ) -> ActionOutcome {
        match self.esync_check(target, body) {
            Err(e) => ActionOutcome::Failed(e),
            Ok((_, Some(conflict))) => ActionOutcome::Failed(conflict),
            Ok((scenario, None)) => {
                scenario
                    .esync
                    .created
                    .0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(CreatedExternalSecret {
                        target: target.clone(),
                        body: body.clone(),
                    });
                ActionOutcome::Done {
                    summary: format!(
                        "ExternalSecret {}/{} created",
                        target.namespace, target.name
                    ),
                }
            }
        }
    }

    /// The `ExternalSecrets` the fixture accepted to create in `context`, for tests.
    #[must_use]
    pub fn created_external_secrets(&self, context: &ContextId) -> Vec<CreatedExternalSecret> {
        self.scenario(context).map_or_else(Vec::new, |s| {
            s.esync
                .created
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        })
    }
}
