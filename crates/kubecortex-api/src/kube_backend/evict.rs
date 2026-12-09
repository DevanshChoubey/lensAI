//! Evict one pod (Wave 36, rules A1, A4, A5): the Eviction subresource, which a
//! `PodDisruptionBudget` can refuse. Reuses the drain's eviction call and its reading of the
//! answer ([`drain_plan::classify`]).
//!
//! - The dry run is `dryRun=All` on the Eviction. What the server answers is what the dialog
//!   shows: 2xx is "would be allowed"; 429 is the budget refusing, in the server's own words;
//!   anything else is a refusal or an error. Nothing is guessed (no PDB is read or counted).
//! - Eviction has no preconditions (kube-core 4.2.1 writes `deleteOptions` under a key the server
//!   does not read, see `drain.rs`), so the confirmed "version" is the pod's UID: the real
//!   eviction re-reads the pod and refuses when the UID is not the one that was shown (a pod
//!   deleted and recreated under the same name, as a `StatefulSet` does).

use super::classify::query_error;
use super::drain::evict_params;
use super::drain_plan::{self, Answer};
use super::kube_error::call;
use crate::actions::target_of;
use crate::backend::BoxFuture;
use kubecortex_core::{ActionOutcome, DryRun, ObjectRef, QueryError, QueryErrorKind, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::kube::Api;
use std::sync::Arc;

fn pod_api(
    client: kubecortex_kube::kube::Client,
    target: &ObjectRef,
    shown: &Target,
) -> Result<Api<Pod>, Box<QueryError>> {
    match &target.namespace {
        Some(namespace) => Ok(Api::namespaced(client, namespace)),
        None => Err(Box::new(QueryError {
            kind: QueryErrorKind::Other,
            target: shown.clone(),
            message: "a pod needs a namespace".to_owned(),
        })),
    }
}

/// What the dry run's answer means: the dry run, or the error when the preview did not finish.
pub(super) fn dry_run_of(
    shown: &Target,
    name: &str,
    answer: Answer,
) -> Result<DryRun, Box<QueryError>> {
    Ok(match answer {
        Answer::Accepted => DryRun::Accepted {
            summary: format!(
                "Server dry run accepted: the eviction of pod {name} would be allowed. The server \
                 checks again when it runs, so a budget can still refuse it then."
            ),
        },
        Answer::Blocked { by_budget, message } => DryRun::Rejected(QueryError {
            kind: QueryErrorKind::Refused,
            target: shown.clone(),
            message: if by_budget {
                format!(
                    "The eviction of pod {name} would violate a PodDisruptionBudget, so nothing \
                     would happen. The server says: {message}"
                )
            } else {
                format!(
                    "The server refused the eviction of pod {name} with HTTP 429 and did not name \
                     a PodDisruptionBudget. It says: {message}"
                )
            },
        }),
        Answer::Gone => DryRun::NotOffered {
            reason: format!("pod {name} no longer exists, so there is nothing to evict"),
        },
        Answer::Refused { error, .. } => DryRun::Rejected(error),
        Answer::Unanswered(error) => return Err(Box::new(error)),
    })
}

/// How the real eviction ended (rule A1: `Done` only when the server accepted it).
pub(super) fn outcome_of(shown: &Target, name: &str, answer: Answer) -> ActionOutcome {
    match answer {
        Answer::Accepted => ActionOutcome::Done {
            summary: format!(
                "pod {name} was evicted: the server accepted the eviction and the pod is \
                 terminating. Its controller, if any, creates a replacement"
            ),
        },
        Answer::Blocked { by_budget, message } => ActionOutcome::Failed(QueryError {
            kind: QueryErrorKind::Refused,
            target: shown.clone(),
            message: if by_budget {
                format!(
                    "pod {name} was not evicted: it would violate a PodDisruptionBudget. The \
                     server says: {message}"
                )
            } else {
                format!(
                    "pod {name} was not evicted: the server answered HTTP 429 without naming a \
                     PodDisruptionBudget. It says: {message}"
                )
            },
        }),
        Answer::Gone => ActionOutcome::Failed(QueryError {
            kind: QueryErrorKind::Other,
            target: shown.clone(),
            message: format!("the pod no longer exists: {name} was not found"),
        }),
        Answer::Refused { error, .. } => ActionOutcome::Failed(error),
        Answer::Unanswered(mut error) => {
            error.message.push_str(
                ". The server may or may not have received the eviction: check the pod before \
                 trying again.",
            );
            ActionOutcome::Failed(error)
        }
    }
}

/// The pod's UID, which stands for its identity between the dry run and the eviction.
fn uid_of(pod: &Pod, shown: &Target) -> Result<String, Box<QueryError>> {
    pod.metadata
        .uid
        .clone()
        .filter(|u| !u.is_empty())
        .ok_or_else(|| {
            Box::new(QueryError {
                kind: QueryErrorKind::Other,
                target: shown.clone(),
                message: "the server returned the pod without a UID, so the eviction cannot be \
                          bound to it"
                    .to_owned(),
            })
        })
}

/// Reads the pod, then asks the server to dry-run its eviction. The returned version is the UID.
pub(super) fn prepare(
    cache: Arc<ClientCache>,
    target: ObjectRef,
) -> BoxFuture<Result<(String, DryRun), QueryError>> {
    Box::pin(async move {
        let shown = target_of(&target);
        let client = cache
            .get(&target.context.0)
            .await
            .map_err(|message| query_error(&shown, &message))?;
        let api = pod_api(client, &target, &shown).map_err(|e| *e)?;
        let pod = call(api.get(&target.name))
            .await
            .map_err(|e| e.to_query_error(&shown))?;
        let uid = uid_of(&pod, &shown).map_err(|e| *e)?;
        let result = call(api.evict(&target.name, &evict_params(true)))
            .await
            .map(|_| ());
        let answer = drain_plan::classify(result, &shown);
        let dry_run = dry_run_of(&shown, &target.name, answer).map_err(|e| *e)?;
        Ok((uid, dry_run))
    })
}

/// Re-reads the pod, refuses when it is not the one confirmed, then evicts it for real.
pub(super) fn execute(
    cache: Arc<ClientCache>,
    target: ObjectRef,
    confirmed_uid: String,
) -> BoxFuture<ActionOutcome> {
    Box::pin(async move {
        let shown = target_of(&target);
        if confirmed_uid.is_empty() {
            return ActionOutcome::Failed(QueryError {
                kind: QueryErrorKind::Other,
                target: shown,
                message: "no pod identity was confirmed, so nothing was evicted".to_owned(),
            });
        }
        let client = match cache.get(&target.context.0).await {
            Ok(client) => client,
            Err(message) => return ActionOutcome::Failed(query_error(&shown, &message)),
        };
        let api = match pod_api(client, &target, &shown) {
            Ok(api) => api,
            Err(error) => return ActionOutcome::Failed(*error),
        };
        let current = match call(api.get(&target.name)).await {
            Ok(pod) => pod,
            Err(error) => {
                return match error.status_code() {
                    Some(404) => outcome_of(&shown, &target.name, Answer::Gone),
                    Some(_) | None => ActionOutcome::Failed(error.to_query_error(&shown)),
                };
            }
        };
        if current.metadata.uid.as_deref() != Some(confirmed_uid.as_str()) {
            return ActionOutcome::Conflict {
                confirmed_version: confirmed_uid,
                message: format!(
                    "pod {} is not the pod that was shown (it was deleted and created again \
                     under the same name), so nothing was evicted. Review it and confirm again.",
                    target.name
                ),
            };
        }
        let result = call(api.evict(&target.name, &evict_params(false)))
            .await
            .map(|_| ());
        outcome_of(&shown, &target.name, drain_plan::classify(result, &shown))
    })
}

#[cfg(test)]
mod tests;
