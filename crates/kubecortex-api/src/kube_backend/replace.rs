//! Edit YAML's transport: a replace (PUT) of the whole object, first as a server dry run and then
//! for real, bound to the resource version the editor opened (rules A4, A5, A9, D7). `Api` builds
//! the plan, the diff and the conflict view; this module only talks to the server.
//!
//! - The edited text is sent as parsed, so no field the user left in is dropped (A9).
//!   `metadata.resourceVersion` is set to the version the editor opened: the server refuses the
//!   PUT with 409 `Conflict` when the stored object is at another version.
//! - Every request carries `fieldManager=kubecortex` and `fieldValidation=Strict`; a dry run adds
//!   `dryRun=All`. `PostParams` of kube-core 4.2.1 has no field-validation setting, so the
//!   parameter is appended to the request's query string.
//! - A 409 is never retried and nothing is forced. After it the object is read again so `Api`
//!   can show what the cluster has now.
//! - The edited text never appears in an error message or a tracing field (D7).

#![expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; these futures are awaited once and the error is returned as is"
)]

use super::classify::query_error;
use super::kube_error::{CallError, call};
use super::patch_actions::FIELD_MANAGER;
use super::reads::{dynamic_api, yaml_text};
use super::write_error::describe;
use crate::actions::target_of;
use crate::apply::{ReplaceOutcome, ReplacePreview};
use crate::backend::BoxFuture;
use kubecortex_core::{DryRun, ObjectRef, QueryError, QueryErrorKind, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json;
use kubecortex_kube::kube::api::PostParams;
use kubecortex_kube::kube::core::{DynamicObject, Request};
use kubecortex_kube::kube::{Api, Client};
use kubecortex_kube::manifest::get_in_server_order;
use std::sync::Arc;

/// The query parameter that makes the server reject unknown and duplicate fields.
const FIELD_VALIDATION: &str = "fieldValidation=Strict";

fn failure(target: &Target, message: impl Into<String>) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target.clone(),
        message: message.into(),
    }
}

/// The options of the PUT: the named field manager, and `dryRun=All` for a dry run.
fn post_params(dry_run: bool) -> PostParams {
    PostParams {
        dry_run,
        field_manager: Some(FIELD_MANAGER.to_owned()),
    }
}

/// The PUT request for `name` under `resource_url`, with strict validation. Used by [`send`] and
/// by the tests, so the tests read the request that is sent. The macro stands in for a function
/// because the request type (`http::Request`) is not re-exported and `kubecortex-api` has no direct
/// `http` dependency. It is an expression of type `Result<_, String>`.
macro_rules! put_request {
    ($resource_url:expr, $name:expr, $body:expr, $dry_run:expr) => {
        (|| -> Result<_, String> {
            let mut request = Request::new($resource_url)
                .replace($name, &post_params($dry_run), $body)
                .map_err(|e| format!("the request could not be built: {e}"))?;
            let uri = format!("{}&{FIELD_VALIDATION}", request.uri());
            *request.uri_mut() = uri
                .parse()
                .map_err(|_| "the request address could not be built".to_owned())?;
            Ok(request)
        })()
    };
}

/// The JSON body of the PUT: the edited text as parsed, in its own key order, with
/// `metadata.resourceVersion` set to `resource_version`. `Err` names what is wrong without
/// quoting the text (D7).
fn body(yaml: &str, resource_version: &str) -> Result<Vec<u8>, String> {
    if resource_version.is_empty() {
        // Without a version the replace would be unconditional (rule A5).
        return Err("no resource version was given, so nothing was sent".to_owned());
    }
    let mut object: serde_yaml::Mapping = serde_yaml::from_str(yaml)
        .map_err(|_| "the edited text is not an object the API can take".to_owned())?;
    let metadata = object
        .get_mut("metadata")
        .and_then(serde_yaml::Value::as_mapping_mut)
        .ok_or_else(|| "the edited object has no metadata".to_owned())?;
    metadata.insert(
        "resourceVersion".into(),
        serde_yaml::Value::String(resource_version.to_owned()),
    );
    serde_json::to_vec(&object).map_err(|_| "the edited object could not be written".to_owned())
}

/// Why a PUT did not return an object.
#[derive(Debug)]
enum SendFailure {
    /// The request could not be built, so nothing was sent.
    NotBuilt(String),
    /// It was sent (or tried) and the call failed.
    Call(CallError),
}

/// Sends the PUT and decodes the object the server answers with, in the server's key order.
async fn send(
    client: Client,
    api: &Api<DynamicObject>,
    name: &str,
    body: Vec<u8>,
    dry_run: bool,
) -> Result<serde_yaml::Mapping, SendFailure> {
    let request =
        put_request!(api.resource_url(), name, body, dry_run).map_err(SendFailure::NotBuilt)?;
    call(client.request::<serde_yaml::Mapping>(request))
        .await
        .map_err(SendFailure::Call)
}

fn string_at<'a>(object: &'a serde_yaml::Mapping, path: &[&str]) -> Option<&'a str> {
    let (last, parents) = path.split_last()?;
    let mut node = object;
    for key in parents {
        node = node.get(*key)?.as_mapping()?;
    }
    node.get(*last)?.as_str()
}

/// What the dry run's summary says. `Err` is why the response does not show the object, which
/// makes the dry run `NotOffered` (fail closed, rule A4).
fn dry_run_summary(
    target: &ObjectRef,
    resource_version: &str,
    result: &serde_yaml::Mapping,
) -> Result<String, String> {
    if string_at(result, &["metadata", "name"]) != Some(target.name.as_str()) {
        return Err(format!(
            "the server's dry run response does not show {} {}",
            target.kind, target.name
        ));
    }
    Ok(format!(
        "The cluster accepted your edit as field manager kubecortex. {} {} would be replaced as \
         edited, only if it is still at resourceVersion {resource_version}.",
        target.kind, target.name
    ))
}

/// What the dry run's answer means: the verdict and the object the server would store.
fn dry_run_from(
    answer: Result<serde_yaml::Mapping, SendFailure>,
    target: &ObjectRef,
    resource_version: &str,
    shown: &Target,
) -> Result<(DryRun, Option<String>), QueryError> {
    match answer {
        Ok(result) => Ok(match dry_run_summary(target, resource_version, &result) {
            Ok(summary) => match yaml_text(result) {
                Ok(text) => (DryRun::Accepted { summary }, Some(text)),
                Err(_) => (
                    DryRun::NotOffered {
                        reason: "the server's dry run result could not be written as YAML"
                            .to_owned(),
                    },
                    None,
                ),
            },
            Err(reason) => (DryRun::NotOffered { reason }, None),
        }),
        // The server answered: whatever it said (a conflict, a webhook, a type error) is the
        // dry run's verdict, with its words.
        Err(SendFailure::Call(error)) if error.server_answered() => {
            Ok((DryRun::Rejected(describe(&error, shown)), None))
        }
        Err(SendFailure::Call(error)) => Err(describe(&error, shown)),
        Err(SendFailure::NotBuilt(message)) => Err(failure(shown, message)),
    }
}

async fn preview(
    cache: Arc<ClientCache>,
    target: ObjectRef,
    yaml: String,
    resource_version: String,
) -> Result<ReplacePreview, QueryError> {
    let shown = target_of(&target);
    let body = body(&yaml, &resource_version).map_err(|m| failure(&shown, m))?;
    let client = cache
        .get(&target.context.0)
        .await
        .map_err(|m| query_error(&shown, &m))?;
    let api = dynamic_api(client.clone(), &target).map_err(|e| *e)?;
    let live = call(get_in_server_order(api.clone(), &target.name))
        .await
        .map_err(|e| describe(&e, &shown))?;
    let live =
        yaml_text(live).map_err(|_| failure(&shown, "the object could not be written as YAML"))?;
    let answer = send(client, &api, &target.name, body, true).await;
    let (dry_run, server_result) = dry_run_from(answer, &target, &resource_version, &shown)?;
    Ok(ReplacePreview {
        live,
        dry_run,
        server_result,
    })
}

/// Reads the object and asks the server for a strict dry run of replacing it with `yaml`.
pub(super) fn replace_dry_run(
    cache: Arc<ClientCache>,
    target: &ObjectRef,
    yaml: &str,
    resource_version: &str,
) -> BoxFuture<Result<ReplacePreview, QueryError>> {
    Box::pin(preview(
        cache,
        target.clone(),
        yaml.to_owned(),
        resource_version.to_owned(),
    ))
}

/// The object as the cluster has it now, after a 409.
async fn reread(
    api: Api<DynamicObject>,
    target: &ObjectRef,
    shown: &Target,
    opened: &str,
) -> ReplaceOutcome {
    let conflict_failure = |why: String| {
        ReplaceOutcome::Failed(QueryError {
            kind: QueryErrorKind::Conflict,
            target: shown.clone(),
            message: format!(
                "{} {} changed after the editor opened it (resource version {opened}), so \
                 nothing was changed. It could not be read again: {why}",
                target.kind, target.name
            ),
        })
    };
    let now = match call(get_in_server_order(api, &target.name)).await {
        Ok(now) => now,
        Err(error) => return conflict_failure(describe(&error, shown).message),
    };
    let Some(version) = string_at(&now, &["metadata", "resourceVersion"]).map(str::to_owned) else {
        return conflict_failure("the server returned it without a resource version".to_owned());
    };
    match yaml_text(now) {
        Ok(cluster_now) => ReplaceOutcome::Conflict {
            cluster_now,
            now_version: version,
        },
        Err(_) => conflict_failure("it could not be written as YAML".to_owned()),
    }
}

/// What the real PUT's answer means, before any re-read.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// The server stored the replacement.
    Done(String),
    /// 409 `Conflict`: the object moved. Read it again; never retry.
    Reread,
    /// It failed, and `QueryError` says how.
    Failed(QueryError),
}

fn step_from(
    answer: Result<serde_yaml::Mapping, SendFailure>,
    target: &ObjectRef,
    resource_version: &str,
    shown: &Target,
) -> Step {
    let error = match answer {
        Ok(stored) => {
            let now = string_at(&stored, &["metadata", "resourceVersion"]);
            return Step::Done(match now {
                Some(now) => format!(
                    "{} {} replaced (resource version {resource_version} to {now})",
                    target.kind, target.name
                ),
                None => format!("{} {} replaced", target.kind, target.name),
            });
        }
        Err(SendFailure::NotBuilt(message)) => return Step::Failed(failure(shown, message)),
        Err(SendFailure::Call(error)) => error,
    };
    let described = describe(&error, shown);
    if error.status_code() == Some(409) && described.kind == QueryErrorKind::Conflict {
        Step::Reread
    } else if error.server_answered() {
        Step::Failed(described)
    } else {
        // No answer: the server may have stored the change.
        Step::Failed(QueryError {
            message: format!(
                "{}. The server may or may not have stored the change: read {} {} again before \
                 trying again.",
                described.message, target.kind, target.name
            ),
            ..described
        })
    }
}

async fn real(
    cache: Arc<ClientCache>,
    target: ObjectRef,
    yaml: String,
    resource_version: String,
) -> ReplaceOutcome {
    let shown = target_of(&target);
    let body = match body(&yaml, &resource_version) {
        Ok(body) => body,
        Err(message) => return ReplaceOutcome::Failed(failure(&shown, message)),
    };
    let client = match cache.get(&target.context.0).await {
        Ok(client) => client,
        Err(message) => return ReplaceOutcome::Failed(query_error(&shown, &message)),
    };
    let api = match dynamic_api(client.clone(), &target) {
        Ok(api) => api,
        Err(error) => return ReplaceOutcome::Failed(*error),
    };
    let answer = send(client, &api, &target.name, body, false).await;
    match step_from(answer, &target, &resource_version, &shown) {
        Step::Done(summary) => ReplaceOutcome::Done { summary },
        Step::Reread => reread(api, &target, &shown, &resource_version).await,
        Step::Failed(error) => ReplaceOutcome::Failed(error),
    }
}

/// Replaces `target` with `yaml`, bound to `resource_version`. No retry, never forced.
pub(super) fn replace(
    cache: Arc<ClientCache>,
    target: &ObjectRef,
    yaml: &str,
    resource_version: &str,
) -> BoxFuture<ReplaceOutcome> {
    Box::pin(real(
        cache,
        target.clone(),
        yaml.to_owned(),
        resource_version.to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{ContextId, ResourceKind};

    fn target() -> ObjectRef {
        ObjectRef {
            context: ContextId("ctx-a".to_owned()),
            namespace: Some("shop".to_owned()),
            kind: ResourceKind::Deployment,
            name: "api".to_owned(),
        }
    }

    fn uri(dry_run: bool) -> String {
        put_request!(
            "/apis/apps/v1/namespaces/shop/deployments",
            "api",
            Vec::new(),
            dry_run
        )
        .expect("request")
        .uri()
        .to_string()
    }

    #[test]
    fn a_replace_is_a_put_with_strict_validation_and_the_field_manager() {
        // provenance: derived from the Kubernetes API reference, "Replace the specified
        // Deployment": `PUT /apis/apps/v1/namespaces/{namespace}/deployments/{name}` with query
        // parameters `dryRun` (`All`), `fieldManager` and `fieldValidation` (`Strict`)
        // (https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/deployment-v1/
        // #replace-replace-the-specified-deployment, page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it), and from kube-core 4.2.1
        // `Request::replace` (method PUT, JSON content type). The request is built, not sent.
        let real = uri(false);
        assert!(
            real.starts_with("/apis/apps/v1/namespaces/shop/deployments/api?"),
            "{real}"
        );
        assert!(real.contains("fieldManager=kubecortex"), "{real}");
        assert!(real.contains("fieldValidation=Strict"), "{real}");
        assert!(!real.contains("dryRun"), "{real}");
        let dry = uri(true);
        assert!(dry.contains("dryRun=All"), "{dry}");
        assert!(dry.contains("fieldValidation=Strict"), "{dry}");
        assert!(dry.contains("fieldManager=kubecortex"), "{dry}");
    }

    #[test]
    fn the_request_is_a_put_of_json() {
        // provenance: derived from the same API reference entry (PUT, `application/json`).
        let request =
            put_request!("/api/v1/namespaces/shop/pods", "web", vec![1], false).expect("request");
        assert_eq!(request.method().as_str(), "PUT");
        assert_eq!(
            request
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
    }

    #[test]
    fn the_body_carries_the_opened_version_and_keeps_unknown_fields() {
        // provenance: derived from the API concepts page, "Resource versions": an update that
        // carries `metadata.resourceVersion` is refused with 409 when the stored object is at
        // another version (https://kubernetes.io/docs/reference/using-api/api-concepts/
        // #resource-versions, page not re-read offline; checked against k8s-openapi 0.28.0 doc comments where they carry it), and from rule A9 (unknown fields are kept).
        // The names and `futureField` are fictional.
        let text = "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: api\n  \
                    resourceVersion: \"1\"\nspec:\n  replicas: 3\nfutureField: {keep: [1, 2]}\n";
        let sent = body(text, "884213").expect("body");
        // The keys stay in the order the user wrote them (plan: "field order kept").
        let raw = String::from_utf8(sent.clone()).expect("utf8");
        let at = |key: &str| raw.find(key).expect(key);
        assert!(at("\"apiVersion\"") < at("\"kind\"") && at("\"kind\"") < at("\"metadata\""));
        assert!(at("\"spec\"") < at("\"futureField\""), "{raw}");
        let sent: serde_json::Value = serde_json::from_slice(&sent).expect("json");
        assert_eq!(sent["metadata"]["resourceVersion"], "884213");
        assert_eq!(sent["metadata"]["name"], "api");
        assert_eq!(sent["spec"]["replicas"], 3);
        assert_eq!(sent["futureField"]["keep"], serde_json::json!([1, 2]));
    }

    #[test]
    fn a_body_without_a_version_or_without_metadata_is_refused_before_anything_is_sent() {
        // provenance: derived from rule A5 (a replace is bound to the opened version) and D7
        // (the message never quotes the text).
        let text = "kind: Deployment\nmetadata:\n  name: api\n";
        assert!(body(text, "").is_err());
        let error = body("kind: Deployment\nsecretish: hunter2\n", "5").expect_err("no metadata");
        assert!(!error.contains("hunter2"), "{error}");
        let error = body("- not\n- an object\n", "5").expect_err("a list");
        assert!(error.contains("not an object"), "{error}");
        let error = body("a: [unclosed\n", "5").expect_err("bad yaml");
        assert!(!error.contains("unclosed"), "{error}");
    }

    #[test]
    fn a_dry_run_response_for_another_object_is_not_a_dry_run() {
        // provenance: derived from rule A4 (fail closed): the summary is built only from a
        // response that shows the object that was asked about.
        let result: serde_yaml::Mapping =
            serde_yaml::from_str("metadata: {name: api}\n").expect("yaml");
        let summary = dry_run_summary(&target(), "7", &result).expect("shown");
        assert!(summary.contains("resourceVersion 7"), "{summary}");
        let other: serde_yaml::Mapping =
            serde_yaml::from_str("metadata: {name: web}\n").expect("yaml");
        assert!(dry_run_summary(&target(), "7", &other).is_err());
        assert!(dry_run_summary(&target(), "7", &serde_yaml::Mapping::new()).is_err());
    }

    #[test]
    fn string_at_walks_nested_mappings_only() {
        // provenance: derived from the YAML data model (a path through mappings).
        let map: serde_yaml::Mapping =
            serde_yaml::from_str("metadata: {resourceVersion: \"9\", labels: [a]}\n")
                .expect("yaml");
        assert_eq!(string_at(&map, &["metadata", "resourceVersion"]), Some("9"));
        assert_eq!(string_at(&map, &["metadata", "labels", "x"]), None);
        assert_eq!(string_at(&map, &[]), None);
    }

    fn answered(code: u16, reason: &str, message: &str) -> SendFailure {
        use kubecortex_kube::kube::core::Status;
        SendFailure::Call(CallError::Kube(kubecortex_kube::kube::Error::Api(
            Box::new(Status::failure(message, reason).with_code(code)),
        )))
    }

    fn shown() -> Target {
        target_of(&target())
    }

    #[test]
    fn a_dry_run_that_the_server_refuses_with_a_conflict_is_rejected_as_a_conflict() {
        // provenance: derived from the plan (docs/plans/wave-5.md: "A moved object fails with
        // 409 and is shown as a conflict") and the `ClusterBackend::replace_dry_run` contract
        // (a refusal, including a conflict, is `Ok` with `DryRun::Rejected`). The 409 body is
        // kube-core's `StatusReasons::CONFLICT` shape; the message text is fictional.
        let (dry_run, result) = dry_run_from(
            Err(answered(409, "Conflict", "the object has been modified")),
            &target(),
            "7",
            &shown(),
        )
        .expect("a refusal is not an error");
        assert_eq!(result, None);
        let DryRun::Rejected(error) = dry_run else {
            panic!("expected Rejected");
        };
        assert_eq!(error.kind, QueryErrorKind::Conflict);
        assert_eq!(error.message, "the object has been modified");
        // A webhook's refusal keeps the server's words and its status.
        let (dry_run, _) = dry_run_from(
            Err(answered(
                403,
                "Forbidden",
                "admission webhook \"policy.example.com\" denied the request",
            )),
            &target(),
            "7",
            &shown(),
        )
        .expect("a refusal is not an error");
        let DryRun::Rejected(error) = dry_run else {
            panic!("expected Rejected");
        };
        assert_eq!(error.kind, QueryErrorKind::Forbidden);
        assert!(
            error.message.contains("policy.example.com"),
            "{}",
            error.message
        );
    }

    #[test]
    fn a_dry_run_with_no_answer_is_an_error_not_a_verdict() {
        // provenance: derived from rule A1 and the `replace_dry_run` contract: "a failure to
        // read or reach the server is the `Err`".
        let answer = Err(SendFailure::Call(CallError::TimedOut));
        let error = dry_run_from(answer, &target(), "7", &shown()).expect_err("no verdict");
        assert_eq!(error.kind, QueryErrorKind::ConnectionFailed);
    }

    #[test]
    fn an_accepted_dry_run_returns_what_the_server_would_store() {
        // provenance: derived from the contract of `ReplacePreview::server_result` (the object
        // the server would store, `managedFields` removed). Fictional names.
        let stored: serde_yaml::Mapping = serde_yaml::from_str(
            "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: api\n  \
             managedFields: [{manager: kubectl}]\nspec: {replicas: 4}\n",
        )
        .expect("yaml");
        let (dry_run, result) = dry_run_from(Ok(stored), &target(), "7", &shown()).expect("ok");
        assert!(matches!(dry_run, DryRun::Accepted { .. }));
        let text = result.expect("result");
        assert!(text.contains("replicas: 4"), "{text}");
        assert!(!text.contains("managedFields"), "{text}");
    }

    #[test]
    fn the_real_put_is_never_retried_and_a_409_conflict_is_re_read() {
        // provenance: derived from rule A5 and the plan ("On a 409 the backend reads the
        // object again ... A conflict is never retried"): only 409 with reason `Conflict`
        // asks for a re-read; every other answer is a failure with the server's words, and an
        // unanswered call says the change may have been stored.
        let moved = answered(409, "Conflict", "the object has been modified");
        assert_eq!(
            step_from(Err(moved), &target(), "7", &shown()),
            Step::Reread
        );
        let exists = answered(409, "AlreadyExists", "already exists");
        let Step::Failed(error) = step_from(Err(exists), &target(), "7", &shown()) else {
            panic!("expected Failed");
        };
        assert_eq!(error.kind, QueryErrorKind::Other);
        assert!(
            !error.message.contains("may or may not"),
            "{}",
            error.message
        );
        let denied = answered(403, "Forbidden", "deployments.apps \"api\" is forbidden");
        let Step::Failed(error) = step_from(Err(denied), &target(), "7", &shown()) else {
            panic!("expected Failed");
        };
        assert_eq!(error.kind, QueryErrorKind::Forbidden);
        let Step::Failed(error) = step_from(
            Err(SendFailure::Call(CallError::TimedOut)),
            &target(),
            "7",
            &shown(),
        ) else {
            panic!("expected Failed");
        };
        assert!(
            error.message.contains("may or may not have stored"),
            "{}",
            error.message
        );
        let Step::Failed(error) = step_from(
            Err(SendFailure::NotBuilt("bad".to_owned())),
            &target(),
            "7",
            &shown(),
        ) else {
            panic!("expected Failed");
        };
        assert_eq!(error.message, "bad");
    }

    #[test]
    fn a_stored_object_is_reported_with_both_versions() {
        // provenance: derived from the `ReplaceOutcome::Done` contract (what happened).
        let stored: serde_yaml::Mapping =
            serde_yaml::from_str("metadata: {name: api, resourceVersion: \"9\"}\n").expect("yaml");
        let step = step_from(Ok(stored), &target(), "7", &shown());
        assert_eq!(
            step,
            Step::Done("Deployment api replaced (resource version 7 to 9)".to_owned())
        );
    }
}
