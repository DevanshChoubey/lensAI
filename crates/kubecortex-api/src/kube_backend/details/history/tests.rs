//! The History section from what the cluster returned, and against a fake API server.
//!
//! Provenance: `derived` from the Kubernetes docs read 2026-12-09: a Deployment's revision number
//! is the annotation `deployment.kubernetes.io/revision` on the ReplicaSet it owns, and an owned
//! ReplicaSet is the one whose `ownerReferences` names it as controller
//! (<https://kubernetes.io/docs/concepts/workloads/controllers/deployment/>); `metadata.managedFields`
//! entries carry `manager`, `operation` and `time`
//! (<https://kubernetes.io/docs/reference/using-api/server-side-apply/>). That events are kept for
//! one hour by default is `pending` (not read this session), so no test asserts the number.
//! All names are fictional.

#![allow(
    clippy::doc_markdown,
    reason = "provenance text quotes Kubernetes type and field names"
)]

use super::{Reads, has_history, section_of};
use kubecortex_core::{DetailsPart, DetailsValue, ObjectRef, ResourceKind, Tone};
use kubecortex_kube::k8s_openapi::serde_json::{Value, json};

fn of(kind: ResourceKind) -> ObjectRef {
    ObjectRef {
        context: kubecortex_core::ContextId("staging-eu".to_owned()),
        namespace: Some("checkout".to_owned()),
        kind,
        name: "checkout-api".to_owned(),
    }
}

fn set(rev: &str, at: &str, image: &str) -> Value {
    json!({"metadata": {"creationTimestamp": at,
        "annotations": {"deployment.kubernetes.io/revision": rev}},
        "spec": {"template": {"spec": {"containers": [{"name": "api", "image": image}]}}}})
}

fn event(reason: &str, at: &str) -> Value {
    json!({"reason": reason, "message": "m", "lastTimestamp": at, "metadata": {}})
}

fn rows(section: &kubecortex_core::DetailsSection) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for part in &section.parts {
        if let DetailsPart::Table { rows, .. } = part {
            for r in rows {
                out.push(
                    r.iter()
                        .map(|c| {
                            if let DetailsValue::Text(t) = c {
                                t.clone()
                            } else if let DetailsValue::Time(_) = c {
                                "<time>".to_owned()
                            } else {
                                "?".to_owned()
                            }
                        })
                        .collect(),
                );
            }
        }
    }
    out
}

fn notes(section: &kubecortex_core::DetailsSection) -> Vec<&str> {
    section
        .parts
        .iter()
        .filter_map(|p| {
            if let DetailsPart::Note(n) = p {
                Some(n.as_str())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn revisions_events_and_writes_are_listed_newest_first_with_images_from_the_replica_sets() {
    let object = json!({"metadata": {"managedFields": [
        {"manager": "kubectl-client-side-apply", "operation": "Update", "time": "2026-12-08T09:00:00Z"}]}});
    let reads = Reads {
        revisions: Ok(Some(vec![
            set(
                "3",
                "2026-12-08T10:00:00Z",
                "registry.example.com/checkout-api:1.8.0",
            ),
            set(
                "4",
                "2026-12-09T10:00:00Z",
                "registry.example.com/checkout-api:1.9.0",
            ),
        ])),
        events: Ok(vec![event("ScalingReplicaSet", "2026-12-09T10:00:05Z")]),
    };
    let s = section_of(&of(ResourceKind::Deployment), &object, &reads);
    let got = rows(&s);
    let order: Vec<&str> = got.iter().map(|r| r[2].as_str()).collect();
    assert_eq!(
        order,
        [
            "ScalingReplicaSet",
            "Revision 4",
            "Revision 3",
            "Written by kubectl-client-side-apply"
        ]
    );
    assert_eq!(got[1][3], "api registry.example.com/checkout-api:1.9.0");
    assert_eq!(s.gist, "4 entries");
    // The rollback caveat is said because there is more than one revision.
    assert!(
        notes(&s)
            .iter()
            .any(|n| n.contains("not the time of the rollback"))
    );
    assert!(!s.open);
}

#[test]
fn a_refused_read_is_not_recorded_and_is_not_an_empty_history() {
    let reads = Reads {
        revisions: Ok(Some(Vec::new())),
        events: Err("Forbidden: events is forbidden".to_owned()),
    };
    let s = section_of(
        &of(ResourceKind::Deployment),
        &json!({"metadata": {}}),
        &reads,
    );
    assert_eq!(s.gist, "partial");
    assert_eq!(s.tone, Some(Tone::Warn));
    let n = notes(&s);
    assert!(
        n.iter()
            .any(|n| n.starts_with("Events could not be read (Forbidden")),
        "{n:?}"
    );
    assert!(n.iter().any(|n| n.contains("not the same as none")));
    assert!(!n.iter().any(|n| n.contains("returned no revisions")));
}

#[test]
fn a_read_that_came_back_empty_says_what_the_cluster_keeps_not_that_nothing_happened() {
    let reads = Reads {
        revisions: Ok(None),
        events: Ok(Vec::new()),
    };
    let s = section_of(
        &of(ResourceKind::ConfigMap),
        &json!({"metadata": {}}),
        &reads,
    );
    assert_eq!(s.gist, "none returned");
    assert!(
        notes(&s)
            .iter()
            .any(|n| n.contains("not the same as nothing having happened"))
    );
    assert_eq!(rows(&s), Vec::<Vec<String>>::new());
}

#[test]
fn a_time_the_cluster_did_not_give_is_not_invented() {
    let reads = Reads {
        revisions: Ok(None),
        events: Ok(vec![
            json!({"reason": "Pulled", "message": "", "metadata": {}}),
        ]),
    };
    let s = section_of(&of(ResourceKind::Pod), &json!({"metadata": {}}), &reads);
    assert_eq!(rows(&s)[0][0], "time not recorded");
}

#[test]
fn stateful_sets_list_their_controller_revisions_without_images() {
    let reads = Reads {
        revisions: Ok(Some(vec![
            json!({"revision": 7, "metadata": {"creationTimestamp": "2026-12-01T00:00:00Z"}}),
        ])),
        events: Ok(Vec::new()),
    };
    let s = section_of(
        &of(ResourceKind::StatefulSet),
        &json!({"metadata": {}}),
        &reads,
    );
    let got = rows(&s);
    assert_eq!(got[0][1], "ControllerRevision");
    assert_eq!(got[0][2], "Revision 7");
    assert_eq!(got[0][3], "");
}

#[test]
fn only_kinds_with_a_namespaced_past_have_the_section() {
    assert!(has_history(ResourceKind::Deployment));
    assert!(has_history(ResourceKind::Pod));
    assert!(!has_history(ResourceKind::Node));
    assert!(!has_history(ResourceKind::Secret));
}

mod live {
    use super::*;
    use kubecortex_kube::test_support::fake_api_raw;

    fn list(items: &[Value]) -> (u16, Value) {
        (
            200,
            json!({"apiVersion": "v1", "kind": "List", "metadata": {}, "items": items}),
        )
    }

    #[tokio::test]
    async fn the_events_asked_for_are_only_this_objects_and_a_refusal_is_said() {
        // derived: events carry `involvedObject.kind` and `.name`, which are field selectors
        // (Kubernetes docs, "Field selectors", read 2026-12-09).
        let (client, seen) = fake_api_raw(|s| match s.path.as_str() {
            "/apis/apps/v1/namespaces/checkout/replicasets" => list(&[
                json!({
                    "apiVersion": "apps/v1", "kind": "ReplicaSet",
                    "metadata": {"name": "checkout-api-7d9", "creationTimestamp": "2026-12-09T10:00:00Z",
                        "annotations": {"deployment.kubernetes.io/revision": "4"},
                        "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
                            "name": "checkout-api", "uid": "dep-1", "controller": true}]},
                    "spec": {"template": {"spec": {"containers": [{"name": "api", "image": "r/api:1"}]}}}
                }),
                json!({
                    "apiVersion": "apps/v1", "kind": "ReplicaSet",
                    "metadata": {"name": "someone-elses", "creationTimestamp": "2026-12-09T10:00:00Z",
                        "annotations": {"deployment.kubernetes.io/revision": "9"},
                        "ownerReferences": [{"apiVersion": "apps/v1", "kind": "Deployment",
                            "name": "other", "uid": "dep-2", "controller": true}]}
                }),
            ]),
            "/api/v1/namespaces/checkout/events" => (
                403,
                json!({"apiVersion": "v1", "kind": "Status", "status": "Failure", "code": 403,
                    "reason": "Forbidden", "message": "events is forbidden"}),
            ),
            _ => (
                404,
                json!({"apiVersion": "v1", "kind": "Status", "status": "Failure", "code": 404, "reason": "NotFound", "message": "no"}),
            ),
        });
        let object = json!({"metadata": {"uid": "dep-1"}, "spec": {"selector": {"matchLabels": {"app": "checkout-api"}}}});
        let s = super::super::pane_section(&client, &of(ResourceKind::Deployment), &object)
            .await
            .expect("a Deployment has a History section");
        // Only the ReplicaSet it controls, by uid.
        let got = rows(&s);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0][2], "Revision 4");
        assert_eq!(s.gist, "partial");
        let seen = seen.lock().expect("the log");
        let ask = seen
            .iter()
            .find(|r| r.path.ends_with("/events"))
            .expect("events were asked for");
        assert!(
            ask.query.contains("involvedObject.name%3Dcheckout-api")
                || ask.query.contains("involvedObject.name=checkout-api"),
            "{}",
            ask.query
        );
        assert!(ask.query.contains("involvedObject.kind"), "{}", ask.query);
    }
}
