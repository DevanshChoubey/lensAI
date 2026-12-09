//! Delete pod: a server-side dry run bound to the pod's resource version, then the real delete
//! with the same precondition (rules A4, A5).
//!
//! Both calls send `preconditions.resourceVersion` only. The frozen `ClusterBackend::execute`
//! carries the resource version but not the pod's UID, and a re-read to find the UID would
//! bind the call to a newer version than the one the user confirmed. A resource version is
//! unique across etcd, so a pod deleted and recreated under the same name also fails the
//! precondition.

use super::classify::query_error;
use super::kube_error::{CallError, call};
use super::{drain, patch_actions};
use crate::actions::target_of;
use crate::backend::BoxFuture;
use kubecortex_core::{
    Action, ActionOutcome, Clock, DryRun, ObjectRef, QueryError, QueryErrorKind, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::{DeleteParams, Preconditions};
use std::sync::Arc;

/// The delete options for a call bound to `resource_version`.
fn delete_params(resource_version: &str, dry_run: bool) -> DeleteParams {
    DeleteParams {
        dry_run,
        preconditions: Some(Preconditions {
            resource_version: Some(resource_version.to_owned()),
            uid: None,
        }),
        ..DeleteParams::default()
    }
}

/// What the dry run's summary says. The grace period is the pod's own
/// `spec.terminationGracePeriodSeconds`; with none set the clause is left out rather than
/// assuming the server default.
fn dry_run_summary(name: &str, grace_seconds: Option<i64>) -> String {
    match grace_seconds {
        Some(seconds) => format!(
            "Server dry run accepted: pod {name} would be deleted (grace period {seconds}s)"
        ),
        None => format!("Server dry run accepted: pod {name} would be deleted"),
    }
}

/// Where a pod action is aimed: a namespaced pod, or the reason it cannot be.
fn pod_api(
    client: kubecortex_kube::kube::Client,
    target: &ObjectRef,
) -> Result<Api<Pod>, Box<QueryError>> {
    match &target.namespace {
        Some(namespace) => Ok(Api::namespaced(client, namespace)),
        None => Err(Box::new(QueryError {
            kind: QueryErrorKind::Other,
            target: target_of(target),
            message: "a pod needs a namespace".to_owned(),
        })),
    }
}

/// The dry run as the gate sees it: a refusal from the server is a [`DryRun::Rejected`], not a
/// failure to prepare (rule A4).
fn dry_run_result(
    target: &Target,
    name: &str,
    grace_seconds: Option<i64>,
    result: Result<(), CallError>,
) -> Result<DryRun, Box<QueryError>> {
    match result {
        Ok(()) => Ok(DryRun::Accepted {
            summary: dry_run_summary(name, grace_seconds),
        }),
        Err(error) if error.server_answered() => Ok(DryRun::Rejected(error.to_query_error(target))),
        Err(error) => Err(Box::new(error.to_query_error(target))),
    }
}

/// The real delete's result as an outcome (rule A5): a failed precondition is a conflict that is
/// never retried, a missing pod is a plain failure, and an unanswered request says the outcome
/// is unknown.
fn delete_outcome(
    target: &Target,
    name: &str,
    resource_version: &str,
    result: Result<(), CallError>,
) -> ActionOutcome {
    let error = match result {
        Ok(()) => {
            return ActionOutcome::Done {
                summary: format!(
                    "Delete of pod {name} accepted by the server; the pod is terminating"
                ),
            };
        }
        Err(error) => error,
    };
    match error.status_code() {
        Some(409) => ActionOutcome::Conflict {
            confirmed_version: resource_version.to_owned(),
            message: format!(
                "pod {name} changed after you confirmed (it was at resource version \
                 {resource_version}), so nothing was deleted. Review it and confirm again."
            ),
        },
        Some(404) => {
            let mut failure = error.to_query_error(target);
            failure.message = format!("the pod no longer exists: {name} was not found");
            ActionOutcome::Failed(failure)
        }
        Some(_) => ActionOutcome::Failed(error.to_query_error(target)),
        None => {
            let mut failure = error.to_query_error(target);
            failure.message.push_str(
                ". The server may or may not have received the delete: check the pod before \
                 trying again.",
            );
            ActionOutcome::Failed(failure)
        }
    }
}

pub(super) fn prepare(
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    action: Action,
    target: &ObjectRef,
) -> BoxFuture<Result<(String, DryRun), QueryError>> {
    let target = target.clone();
    match action {
        Action::DeletePod => delete_prepare(cache, target),
        Action::EvictPod => super::evict::prepare(cache, target),
        Action::ScaleDeployment { .. }
        | Action::RestartDeployment
        | Action::CordonNode
        | Action::UncordonNode => Box::pin(async move {
            patch_actions::prepare(&cache, clock.as_ref(), action, &target)
                .await
                .map_err(|e| *e)
        }),
        Action::DrainNode => {
            Box::pin(async move { drain::prepare(&cache, &target).await.map_err(|e| *e) })
        }
    }
}

fn delete_prepare(
    cache: Arc<ClientCache>,
    target: ObjectRef,
) -> BoxFuture<Result<(String, DryRun), QueryError>> {
    Box::pin(async move {
        let shown = target_of(&target);
        let client = cache
            .get(&target.context.0)
            .await
            .map_err(|message| query_error(&shown, &message))?;
        let api = pod_api(client, &target).map_err(|e| *e)?;
        let pod = call(api.get(&target.name))
            .await
            .map_err(|e| e.to_query_error(&shown))?;
        let resource_version = pod
            .metadata
            .resource_version
            .filter(|rv| !rv.is_empty())
            .ok_or_else(|| QueryError {
                kind: QueryErrorKind::Other,
                target: shown.clone(),
                message: "the server returned the pod without a resource version, so the \
                          delete cannot be bound to it"
                    .to_owned(),
            })?;
        let grace = pod
            .spec
            .as_ref()
            .and_then(|spec| spec.termination_grace_period_seconds);
        let answer = call(api.delete(&target.name, &delete_params(&resource_version, true)))
            .await
            .map(|_| ());
        let dry_run = dry_run_result(&shown, &target.name, grace, answer).map_err(|e| *e)?;
        Ok((resource_version, dry_run))
    })
}

pub(super) fn execute(
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    action: Action,
    target: &ObjectRef,
    resource_version: &str,
) -> BoxFuture<ActionOutcome> {
    let target = target.clone();
    let resource_version = resource_version.to_owned();
    match action {
        Action::DeletePod => delete_execute(cache, target, resource_version),
        Action::EvictPod => super::evict::execute(cache, target, resource_version),
        Action::ScaleDeployment { .. }
        | Action::RestartDeployment
        | Action::CordonNode
        | Action::UncordonNode => Box::pin(async move {
            patch_actions::execute(&cache, clock.as_ref(), action, &target, &resource_version).await
        }),
        Action::DrainNode => {
            Box::pin(async move { drain::execute(&cache, &target, &resource_version).await })
        }
    }
}

fn delete_execute(
    cache: Arc<ClientCache>,
    target: ObjectRef,
    resource_version: String,
) -> BoxFuture<ActionOutcome> {
    Box::pin(async move {
        let shown = target_of(&target);
        if resource_version.is_empty() {
            // Without a version the delete would be unconditional (rule A5).
            return ActionOutcome::Failed(QueryError {
                kind: QueryErrorKind::Other,
                target: shown,
                message: "no resource version was confirmed, so nothing was deleted".to_owned(),
            });
        }
        let client = match cache.get(&target.context.0).await {
            Ok(client) => client,
            Err(message) => return ActionOutcome::Failed(query_error(&shown, &message)),
        };
        let api = match pod_api(client, &target) {
            Ok(api) => api,
            Err(error) => return ActionOutcome::Failed(*error),
        };
        let answer = call(api.delete(&target.name, &delete_params(&resource_version, false)))
            .await
            .map(|_| ());
        delete_outcome(&shown, &target.name, &resource_version, answer)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{ContextId, QueryErrorKind};
    use kubecortex_kube::kube;
    use kubecortex_kube::kube::core::Status;

    fn target() -> Target {
        Target {
            context: ContextId("ctx-a".to_owned()),
            namespace: Some("shop".to_owned()),
            kind: "Pod".to_owned(),
            name: Some("checkout-api-x".to_owned()),
        }
    }

    fn status(code: u16, message: &str, reason: &str) -> Result<(), CallError> {
        Err(CallError::Kube(kube::Error::Api(Box::new(
            Status::failure(message, reason).with_code(code),
        ))))
    }

    #[test]
    fn the_delete_is_bound_to_the_version_and_dry_run_is_all() {
        // provenance: derived from the Kubernetes API reference (DeleteOptions.preconditions
        // {resourceVersion, uid}; the `dryRun=All` query parameter), https://kubernetes.io/docs/
        // reference/kubernetes-api/common-parameters/common-parameters/ and
        // .../common-definitions/delete-options/, read 2026-11-29.
        let dry = delete_params("48213", true);
        assert!(dry.dry_run);
        let real = delete_params("48213", false);
        assert!(!real.dry_run);
        for params in [dry, real] {
            let preconditions = params.preconditions.expect("preconditions");
            assert_eq!(preconditions.resource_version.as_deref(), Some("48213"));
            assert_eq!(preconditions.uid, None);
            assert_eq!(params.grace_period_seconds, None);
        }
    }

    #[test]
    fn the_dry_run_summary_names_the_pod_and_its_own_grace_period() {
        // provenance: derived from the wording fixed in the task and Pod v1
        // `spec.terminationGracePeriodSeconds` (read 2026-11-29); with none set nothing is
        // assumed.
        assert_eq!(
            dry_run_summary("checkout-api-x", Some(45)),
            "Server dry run accepted: pod checkout-api-x would be deleted (grace period 45s)"
        );
        assert_eq!(
            dry_run_summary("checkout-api-x", None),
            "Server dry run accepted: pod checkout-api-x would be deleted"
        );
    }

    #[test]
    fn an_accepted_dry_run_is_accepted() {
        // provenance: derived from rule A4 and the `ClusterBackend::prepare` contract.
        let result = dry_run_result(&target(), "checkout-api-x", Some(30), Ok(())).expect("ok");
        assert_eq!(
            result,
            DryRun::Accepted {
                summary: dry_run_summary("checkout-api-x", Some(30))
            }
        );
    }

    fn failed(outcome: &ActionOutcome) -> &QueryError {
        let ActionOutcome::Failed(error) = outcome else {
            panic!("expected Failed, got {outcome:?}");
        };
        error
    }

    #[test]
    fn a_server_refusal_is_a_rejected_dry_run_not_a_failure_to_prepare() {
        // provenance: derived from the `ClusterBackend::prepare` doc: a server that refuses the
        // dry run is `Ok(Rejected)`; Kubernetes answers 403 when RBAC denies delete.
        let refusal = status(403, "pods \"checkout-api-x\" is forbidden", "Forbidden");
        let result = dry_run_result(&target(), "checkout-api-x", None, refusal);
        let Ok(DryRun::Rejected(error)) = result else {
            panic!("expected a rejection, got {result:?}");
        };
        assert_eq!(error.kind, QueryErrorKind::Forbidden);
    }

    #[test]
    fn a_dry_run_that_got_no_answer_is_an_error() {
        // provenance: derived from the `ClusterBackend::prepare` doc: failing to reach the
        // server is the `Err`.
        let error =
            dry_run_result(&target(), "x", None, Err(CallError::TimedOut)).expect_err("err");
        assert_eq!(error.kind, QueryErrorKind::ConnectionFailed);
    }

    #[test]
    fn a_successful_delete_says_accepted_and_terminating_not_gone() {
        // provenance: derived from the Kubernetes pod lifecycle docs ("Termination of Pods":
        // the API object is removed only after the grace period), read 2026-11-29.
        let outcome = delete_outcome(&target(), "checkout-api-x", "48213", Ok(()));
        assert_eq!(
            outcome,
            ActionOutcome::Done {
                summary: "Delete of pod checkout-api-x accepted by the server; the pod is \
                          terminating"
                    .to_owned()
            }
        );
    }

    #[test]
    fn http_409_is_a_conflict_bound_to_the_confirmed_version() {
        // provenance: derived from the DeleteOptions reference: a failed precondition is
        // answered `409 Conflict` (the Status text here is fictional); rule A5: never retried.
        let conflict = status(
            409,
            "Operation cannot be fulfilled on pods \"checkout-api-x\": precondition failed",
            "Conflict",
        );
        let outcome = delete_outcome(&target(), "checkout-api-x", "48213", conflict);
        let ActionOutcome::Conflict {
            confirmed_version,
            message,
        } = outcome
        else {
            panic!("expected a conflict, got {outcome:?}");
        };
        assert_eq!(confirmed_version, "48213");
        assert!(message.contains("checkout-api-x"), "{message}");
        assert!(message.contains("nothing was deleted"), "{message}");
    }

    #[test]
    fn http_404_says_the_pod_no_longer_exists() {
        // provenance: derived from the Kubernetes API conventions: 404 is Not Found.
        let gone = status(404, "pods \"checkout-api-x\" not found", "NotFound");
        let outcome = delete_outcome(&target(), "checkout-api-x", "48213", gone);
        let error = failed(&outcome);
        assert!(
            error.message.starts_with("the pod no longer exists"),
            "{error}"
        );
        assert_eq!(error.target, target());
    }

    #[test]
    fn other_refusals_fail_with_the_servers_kind() {
        // provenance: derived from the Kubernetes API conventions: 403 is RBAC.
        let outcome = delete_outcome(&target(), "x", "1", status(403, "forbidden", "Forbidden"));
        assert_eq!(failed(&outcome).kind, QueryErrorKind::Forbidden);
    }

    #[test]
    fn an_unanswered_delete_says_the_outcome_is_unknown() {
        // provenance: derived from rule A1: after a timeout the server may have acted, so the
        // message must not claim a clean failure.
        let outcome = delete_outcome(&target(), "x", "1", Err(CallError::TimedOut));
        assert!(failed(&outcome).message.contains("may or may not"));
    }
}
