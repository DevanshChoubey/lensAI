//! The reads behind a pane, against a fake API server.
//!
//! Provenance for this module: derived by hand from the Kubernetes API conventions (a list's
//! `metadata.continue`, `410 Gone` for a list that cannot go on, `Status` bodies, the
//! `PartialObjectMetadata` media type) and the rule each test names. All names are fictional.

use super::read::object_details;
use super::tests::{section, text_of};
use kubecortex_core::{
    ContextId, CustomRef, DetailsTarget, ObjectDetails, ObjectRef, QueryErrorKind, QueryResult,
    ResourceKind, ResultScope,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json::{Value, json};
use kubecortex_kube::test_support::{Seen, fake_api_raw};

const REFUSED: (u16, &str) = (403, "Forbidden");
const GONE: (u16, &str) = (410, "Expired");
const NONE: (u16, &str) = (404, "NotFound");

fn status((code, reason): (u16, &str)) -> (u16, Value) {
    let body = json!({"apiVersion": "v1", "kind": "Status", "status": "Failure", "code": code,
        "reason": reason, "message": format!("{reason}: the test says so")});
    (code, body)
}

fn object(body: Value) -> (u16, Value) {
    let mut object = json!({"apiVersion": "v1", "kind": "Example"});
    if let (Some(to), Value::Object(from)) = (object.as_object_mut(), body) {
        to.extend(from);
    }
    (200, object)
}

/// The items have no kind of their own, as in every list the API server sends.
fn list(items: &[Value], next: &str) -> (u16, Value) {
    (
        200,
        json!({"apiVersion": "v1", "kind": "List", "metadata": {"continue": next}, "items": items}),
    )
}

fn built_in(kind: ResourceKind, namespace: Option<&str>, name: &str) -> DetailsTarget {
    DetailsTarget::Object(ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: namespace.map(str::to_owned),
        kind,
        name: name.to_owned(),
    })
}

async fn read(
    of: &DetailsTarget,
    answer: impl Fn(&Seen) -> (u16, Value) + Send + Sync + 'static,
) -> (QueryResult<ObjectDetails>, Vec<Seen>) {
    let (client, seen) = fake_api_raw(answer);
    let cache = ClientCache::new(std::path::PathBuf::from("/nonexistent/kubeconfig"));
    cache.preload("staging-eu", client).await;
    let result = object_details(cache, of).await;
    let seen = seen.lock().expect("seen").clone();
    (result, seen)
}

/// The details, and what they say could not be read.
fn value(result: QueryResult<ObjectDetails>) -> (ObjectDetails, Vec<String>) {
    let QueryResult::Value(snapshot) = result else {
        panic!("{result:?}");
    };
    let missing = match snapshot.scope {
        ResultScope::Partial { missing } => missing,
        ResultScope::Complete | ResultScope::Namespaces { .. } => Vec::new(),
    };
    (snapshot.value, missing)
}

fn on_node(name: &str, namespace: &str) -> Value {
    json!({"metadata": {"name": name, "namespace": namespace, "uid": name},
        "spec": {"containers": [{"name": "c", "resources": {"requests": {"cpu": "500m"}}}]},
        "status": {"phase": "Running"}})
}

fn node(path: &str) -> Option<(u16, Value)> {
    match path {
        "/api/v1/nodes/n1" => Some(object(json!({"metadata": {"name": "n1"},
            "status": {"allocatable": {"cpu": "4", "memory": "8Gi"}}}))),
        "/api/v1/namespaces" => {
            let of = |name: &str| json!({"metadata": {"name": name}});
            Some(list(&[of("shop"), of("payments")], ""))
        }
        _ => None,
    }
}

#[tokio::test]
async fn a_node_whose_pods_are_refused_everywhere_says_they_are_unknown() {
    let of = built_in(ResourceKind::Node, None, "n1");
    let (result, seen) = read(&of, |r| node(&r.path).unwrap_or_else(|| status(REFUSED))).await;
    let (details, missing) = value(result);
    assert_eq!(section(&details, "Requests").gist, "unknown");
    assert_eq!(section(&details, "Pods").gist, "not read");
    assert_ne!(missing, Vec::<String>::new());
    let asked = |path: &str| seen.iter().any(|r| r.path == path);
    assert!(asked("/api/v1/pods") && asked("/api/v1/namespaces/shop/pods"));
}

#[tokio::test]
async fn a_node_with_one_refused_namespace_counts_the_others_as_a_lower_bound() {
    let of = built_in(ResourceKind::Node, None, "n1");
    let (result, _) = read(&of, |r| match r.path.as_str() {
        "/api/v1/namespaces/shop/pods" => list(&[on_node("a", "shop")], ""),
        path => node(path).unwrap_or_else(|| status(REFUSED)),
    })
    .await;
    let (details, missing) = value(result);
    assert_eq!(section(&details, "Requests").gist, "partial");
    assert_eq!(section(&details, "Pods").gist, "at least 1");
    assert!(
        missing
            .iter()
            .any(|m| m.contains("namespace payments: forbidden")),
        "{missing:?}"
    );
}

#[tokio::test]
async fn a_deleted_object_is_an_error() {
    let of = built_in(ResourceKind::ConfigMap, Some("shop"), "gone");
    let (result, _) = read(&of, |_| status(NONE)).await;
    let QueryResult::Error(error) = result else {
        panic!("{result:?}");
    };
    assert_eq!(error.target.name.as_deref(), Some("gone"));
    assert_ne!(error.kind, QueryErrorKind::Forbidden);
}

/// A `StatefulSet` and its pods, the list in pages.
fn paged(r: &Seen, second: (u16, Value)) -> (u16, Value) {
    let pod = |name: &str| {
        let mut pod = on_node(name, "shop");
        pod["metadata"]["ownerReferences"] = json!([{"kind": "StatefulSet", "name": "db",
            "uid": "u1", "apiVersion": "apps/v1", "controller": true}]);
        pod
    };
    match r.path.as_str() {
        "/apis/apps/v1/namespaces/shop/statefulsets/db" => object(json!({
            "metadata": {"name": "db", "namespace": "shop", "uid": "u1"},
            "spec": {"selector": {"matchLabels": {"app": "db"}}}})),
        "/api/v1/namespaces/shop/pods" if r.query.contains("continue=next") => second,
        "/api/v1/namespaces/shop/pods" if r.query.contains("limit=") => {
            list(&[pod("db-0")], "next")
        }
        "/api/v1/namespaces/shop/pods" => list(&[pod("db-0"), pod("db-1"), pod("db-2")], ""),
        _ => status(NONE),
    }
}

// Rule A1: a list that comes in pages is read to its end, never cut.
#[tokio::test]
async fn a_list_in_pages_is_read_to_its_end() {
    let of = built_in(ResourceKind::StatefulSet, Some("shop"), "db");
    let last = json!({"metadata": {"name": "db-1", "namespace": "shop", "ownerReferences": [
        {"kind": "StatefulSet", "name": "db", "uid": "u1", "apiVersion": "apps/v1",
            "controller": true}]}});
    let (result, _) = read(&of, move |r| {
        paged(r, list(std::slice::from_ref(&last), ""))
    })
    .await;
    assert_eq!(section(&value(result).0, "Pods").gist, "2");
}

#[tokio::test]
async fn a_list_that_cannot_go_on_is_read_again_in_one_go() {
    let of = built_in(ResourceKind::StatefulSet, Some("shop"), "db");
    let (result, _) = read(&of, |r| paged(r, status(GONE))).await;
    assert_eq!(section(&value(result).0, "Pods").gist, "3");
}

// Rule D7: the pane asks for a Secret's metadata alone, so its values never leave the server. The
// fake server would send them to any other request.
#[tokio::test]
async fn a_secret_is_asked_for_as_metadata_only() {
    const PATH: &str = "/api/v1/namespaces/shop/secrets/db";
    let of = built_in(ResourceKind::Secret, Some("shop"), "db");
    let (result, seen) = read(&of, |r| match r.path.as_str() {
        PATH if r.accept.contains("as=PartialObjectMetadata;") => (
            200,
            json!({"apiVersion": "meta.k8s.io/v1", "kind": "PartialObjectMetadata",
                "metadata": {"name": "db", "namespace": "shop", "labels": {"app": "shop"}}}),
        ),
        PATH => object(json!({"metadata": {"name": "db"}, "data": {"password": "aHVudGVyMg=="}})),
        "/apis/apps/v1/namespaces/shop/deployments" => list(
            &[
                json!({"metadata": {"name": "web"}, "spec": {"template": {"spec": {"containers": [
                {"name": "c", "envFrom": [{"secretRef": {"name": "db"}}]}]}}}}),
            ],
            "",
        ),
        "/apis/batch/v1/namespaces/shop/cronjobs" => status(REFUSED),
        _ => list(&[], ""),
    })
    .await;
    let (details, missing) = value(result);
    let asked: Vec<&Seen> = seen
        .iter()
        .filter(|r| r.path.contains("/secrets"))
        .collect();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].accept.contains("as=PartialObjectMetadata;"));
    let shown = text_of(&details);
    assert!(
        !shown.contains("aHVudGVyMg") && !shown.contains("password"),
        "{shown}"
    );
    // One kind was refused, so the users are a lower bound, and the pane says which.
    assert_eq!(section(&details, "Used by").gist, "at least 1");
    assert_eq!(missing, ["Used by: CronJobs: forbidden"]);
}

// Rule D7: a custom kind may keep a password in its spec, so the pane shows what every object has.
#[tokio::test]
async fn a_custom_object_is_found_by_its_group_and_shows_no_spec() {
    let of = DetailsTarget::Custom(CustomRef {
        context: ContextId("staging-eu".to_owned()),
        group: "example.com".to_owned(),
        kind: "Widget".to_owned(),
        namespace: Some("shop".to_owned()),
        name: "w1".to_owned(),
    });
    let answer = |r: &Seen| match r.path.as_str() {
        "/apis" => {
            let v = |v: &str| json!({"groupVersion": format!("example.com/{v}"), "version": v});
            (
                200,
                json!({"kind": "APIGroupList", "apiVersion": "v1", "groups": [{"name": "example.com",
                    "versions": [v("v1alpha1"), v("v1")], "preferredVersion": v("v1")}]}),
            )
        }
        "/apis/example.com/v1" => (
            200,
            json!({"kind": "APIResourceList", "apiVersion": "v1", "groupVersion": "example.com/v1",
                "resources": [
                    {"name": "widgets/status", "singularName": "", "namespaced": true,
                        "kind": "Widget", "verbs": ["get"]},
                    {"name": "widgets", "singularName": "widget", "namespaced": true,
                        "kind": "Widget", "verbs": ["get"]}]}),
        ),
        "/apis/example.com/v1/namespaces/shop/widgets/w1" => object(json!({
            "metadata": {"name": "w1", "namespace": "shop", "labels": {"team": "platform"}},
            "spec": {"password": "hunter2"}, "data": {"token": "hunter2"},
            "status": {"conditions": [{"type": "Ready", "status": "False", "reason": "Broken"}],
                "lastPassword": "hunter2"}})),
        _ => status(NONE),
    };
    let (result, _) = read(&of, answer).await;
    let (details, _) = value(result);
    assert_eq!(section(&details, "Labels").gist, "1");
    assert_eq!(section(&details, "Conditions").gist, "1, 1 failing");
    let shown = text_of(&details);
    assert!(
        shown.contains("platform") && !shown.contains("hunter2"),
        "{shown}"
    );
}

#[tokio::test]
async fn a_custom_kind_the_cluster_does_not_serve_is_unsupported() {
    let of = DetailsTarget::Custom(CustomRef {
        context: ContextId("staging-eu".to_owned()),
        group: "example.com".to_owned(),
        kind: "Widget".to_owned(),
        namespace: None,
        name: "w1".to_owned(),
    });
    let groups = || json!({"kind": "APIGroupList", "apiVersion": "v1", "groups": []});
    let (result, _) = read(&of, move |_| (200, groups())).await;
    assert!(
        matches!(result, QueryResult::Unsupported { .. }),
        "{result:?}"
    );
}
