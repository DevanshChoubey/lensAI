//! provenance: derived from the Kubernetes API-initiated eviction page
//! (<https://kubernetes.io/docs/concepts/scheduling-eviction/api-eviction/>: `POST
//! .../pods/<name>/eviction`; 200 OK when allowed, 429 Too Many Requests when a
//! `PodDisruptionBudget` would be violated, 500 for a misconfigured budget, 404 for a pod that is
//! gone) and the common `dryRun=All` parameter. This page was not re-fetched when these tests were
//! written (2026-12-09), and the words a real server uses in its 429 are `pending`: the fake
//! server's wording is ours. Objects are fictional.
use super::*;
use kubecortex_core::ContextId;
use kubecortex_kube::test_support::{Seen, fake_api_raw};
use serde_json::{Value, json};
use std::sync::Mutex;

fn target() -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: Some("payments".into()),
        kind: kubecortex_core::ResourceKind::Pod,
        name: "payments-gateway-7d9".into(),
    }
}

fn pod(uid: &str) -> Value {
    json!({"apiVersion": "v1", "kind": "Pod",
           "metadata": {"name": "payments-gateway-7d9", "namespace": "payments",
                        "uid": uid, "resourceVersion": "9001"}})
}

fn status(code: u16, reason: &str, message: &str, budget: bool) -> (u16, Value) {
    let details = if budget {
        json!({"causes": [{"reason": "DisruptionBudget", "message": message}]})
    } else {
        json!({})
    };
    (
        code,
        json!({"apiVersion": "v1", "kind": "Status", "metadata": {}, "status": "Failure",
               "message": message, "reason": reason, "details": details, "code": code}),
    )
}

fn ok_eviction() -> (u16, Value) {
    (
        201,
        json!({"apiVersion": "v1", "kind": "Status", "metadata": {}, "status": "Success", "code": 201}),
    )
}

async fn cache_of(
    respond: impl Fn(&Seen) -> (u16, Value) + Send + Sync + 'static,
) -> (Arc<ClientCache>, Arc<Mutex<Vec<Seen>>>) {
    let (client, seen) = fake_api_raw(respond);
    let cache = ClientCache::new(std::path::PathBuf::from("/nonexistent/kubeconfig"));
    cache.preload("staging-eu", client).await;
    (cache, seen)
}

fn answers(
    uid: &'static str,
    eviction: (u16, Value),
) -> impl Fn(&Seen) -> (u16, Value) + Send + Sync {
    move |seen| {
        if seen.path.ends_with("/eviction") {
            eviction.clone()
        } else {
            (200, pod(uid))
        }
    }
}

#[tokio::test]
async fn the_dry_run_asks_the_eviction_subresource_with_dry_run_all_and_returns_the_uid() {
    let (cache, seen) = cache_of(answers("uid-1", ok_eviction())).await;
    let (version, dry) = prepare(cache, target()).await.unwrap();
    assert_eq!(version, "uid-1");
    let DryRun::Accepted { summary } = dry else {
        panic!("expected Accepted, got {dry:?}");
    };
    assert!(summary.contains("the eviction of pod payments-gateway-7d9 would be allowed"));
    let seen = seen.lock().unwrap();
    let eviction = seen.iter().find(|s| s.path.ends_with("/eviction")).unwrap();
    assert_eq!(
        eviction.path,
        "/api/v1/namespaces/payments/pods/payments-gateway-7d9/eviction"
    );
    assert!(eviction.query.contains("dryRun=All"), "{}", eviction.query);
}

#[tokio::test]
async fn a_budget_refusal_is_a_rejected_dry_run_in_the_servers_words() {
    let message = "Cannot evict pod as it would violate the pod's disruption budget.";
    let (cache, _) = cache_of(answers(
        "uid-1",
        status(429, "TooManyRequests", message, true),
    ))
    .await;
    let (_, dry) = prepare(cache, target()).await.unwrap();
    let DryRun::Rejected(error) = dry else {
        panic!("expected Rejected, got {dry:?}");
    };
    assert!(
        error
            .message
            .contains("would violate a PodDisruptionBudget, so nothing would happen")
    );
    assert!(
        error.message.contains(message),
        "the server's own words are shown"
    );
    assert_eq!(error.target.name.as_deref(), Some("payments-gateway-7d9"));
}

#[tokio::test]
async fn a_429_that_names_no_budget_is_not_called_one() {
    // derived: rule A1: say what the server said, not what we expect it meant.
    let (cache, _) = cache_of(answers(
        "uid-1",
        status(
            429,
            "TooManyRequests",
            "too many requests, slow down",
            false,
        ),
    ))
    .await;
    let (_, dry) = prepare(cache, target()).await.unwrap();
    let DryRun::Rejected(error) = dry else {
        panic!("expected Rejected");
    };
    assert!(error.message.contains("did not name a PodDisruptionBudget"));
    assert!(!error.message.contains("would violate"));
}

#[tokio::test]
async fn forbidden_is_a_refusal_and_no_answer_is_an_error() {
    let (cache, _) = cache_of(answers(
        "uid-1",
        status(403, "Forbidden", "pods/eviction is forbidden", false),
    ))
    .await;
    let (_, dry) = prepare(cache, target()).await.unwrap();
    let DryRun::Rejected(error) = dry else {
        panic!("expected Rejected");
    };
    assert_eq!(error.kind, QueryErrorKind::Forbidden);
}

#[tokio::test]
async fn a_pod_with_no_uid_cannot_be_bound() {
    let (cache, _) = cache_of(|_| {
        (200, json!({"apiVersion": "v1", "kind": "Pod", "metadata": {"name": "x", "namespace": "payments"}}))
    })
    .await;
    let error = prepare(cache, target()).await.unwrap_err();
    assert!(error.message.contains("without a UID"));
}

#[tokio::test]
async fn the_real_eviction_is_sent_without_dry_run_after_the_uid_matches() {
    let (cache, seen) = cache_of(answers("uid-1", ok_eviction())).await;
    let outcome = execute(cache, target(), "uid-1".to_owned()).await;
    let ActionOutcome::Done { summary } = outcome else {
        panic!("expected Done, got {outcome:?}");
    };
    assert!(summary.starts_with("pod payments-gateway-7d9 was evicted"));
    let seen = seen.lock().unwrap();
    let eviction = seen.iter().find(|s| s.path.ends_with("/eviction")).unwrap();
    assert!(!eviction.query.contains("dryRun"), "{}", eviction.query);
}

#[tokio::test]
async fn a_pod_created_again_under_the_name_is_a_conflict_and_nothing_is_evicted() {
    let (cache, seen) = cache_of(answers("uid-2", ok_eviction())).await;
    let outcome = execute(cache, target(), "uid-1".to_owned()).await;
    let ActionOutcome::Conflict {
        confirmed_version,
        message,
    } = outcome
    else {
        panic!("expected Conflict, got {outcome:?}");
    };
    assert_eq!(confirmed_version, "uid-1");
    assert!(message.contains("nothing was evicted"));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .all(|s| !s.path.ends_with("/eviction"))
    );
}

#[tokio::test]
async fn a_real_budget_refusal_is_a_failure_that_says_nothing_was_evicted() {
    let (cache, _) = cache_of(answers(
        "uid-1",
        status(
            429,
            "TooManyRequests",
            "Cannot evict pod as it would violate the pod's disruption budget.",
            true,
        ),
    ))
    .await;
    let outcome = execute(cache, target(), "uid-1".to_owned()).await;
    let ActionOutcome::Failed(error) = outcome else {
        panic!("expected Failed, got {outcome:?}");
    };
    assert!(error.message.starts_with(
        "pod payments-gateway-7d9 was not evicted: it would violate a PodDisruptionBudget"
    ));
}

#[tokio::test]
async fn a_pod_that_is_gone_is_a_failure_not_a_success() {
    let (cache, _) = cache_of(|_| {
        status(
            404,
            "NotFound",
            "pods \"payments-gateway-7d9\" not found",
            false,
        )
    })
    .await;
    let outcome = execute(cache, target(), "uid-1".to_owned()).await;
    let ActionOutcome::Failed(error) = outcome else {
        panic!("expected Failed, got {outcome:?}");
    };
    assert!(error.message.contains("the pod no longer exists"));
}

#[tokio::test]
async fn no_confirmed_identity_evicts_nothing() {
    let (cache, seen) = cache_of(answers("uid-1", ok_eviction())).await;
    let outcome = execute(cache, target(), String::new()).await;
    assert!(matches!(outcome, ActionOutcome::Failed(_)));
    assert!(seen.lock().unwrap().is_empty());
}
