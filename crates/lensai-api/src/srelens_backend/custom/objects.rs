//! The generic custom-kind watcher (Wave 10): a real watch (list, then change events) over
//! `Api<DynamicObject>` through `srelens_kube::kube`, reported as [`CustomObject`]s. Unlike
//! [`super::watch_custom`] (a polled Table), it carries `spec` and `status`, which the delivery
//! screens need for health, sync, ready conditions and rollout steps.
//!
//! Reporting follows `raw_watch` exactly (rules A1, A2, D4): lists are complete, a restarted
//! list or a watcher error makes the value stale, a 403 ends the watch, an object that cannot be
//! converted exactly fails the whole list. Top-level `data`, `stringData` and `binaryData` are
//! dropped (rule D7).

use crate::backend::WatchSink;
use crate::srelens_backend::classify::query_error;
use crate::srelens_backend::convert::RowError;
use crate::srelens_backend::kinds::common::time_of;
use crate::srelens_backend::raw_watch::{Converted, pump};
use futures::StreamExt;
use lensai_core::{CrdKind, CustomObject, NamespaceScope, Target};
use srelens_kube::client_cache::ClientCache;
use srelens_kube::kube::Api;
use srelens_kube::kube::api::{ApiResource, DynamicObject, GroupVersionKind};
use srelens_kube::kube::runtime::WatchStreamExt;
use srelens_kube::kube::runtime::watcher::{self, Config};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Top-level keys that never leave the watcher.
const DROPPED: [&str; 3] = ["data", "stringData", "binaryData"];

/// A converted object, or why it has no exact form.
pub(in crate::srelens_backend) fn convert(object: &DynamicObject) -> Converted<CustomObject> {
    let meta = &object.metadata;
    let namespace = meta.namespace.clone().filter(|n| !n.is_empty());
    let name = meta.name.clone().unwrap_or_default();
    let key = (namespace.clone().unwrap_or_default(), name.clone());
    let bad = |problem: String| RowError {
        kind: "CustomObject",
        name: format!("{}/{name}", namespace.as_deref().unwrap_or("")),
        problem,
    };
    if name.is_empty() {
        return (key, Err(bad("it has no name".to_owned())));
    }
    let Some(resource_version) = meta.resource_version.clone().filter(|v| !v.is_empty()) else {
        return (
            key,
            Err(bad(
                "it has no resource version, so a change cannot be bound to it".to_owned(),
            )),
        );
    };
    let created = match time_of(meta.creation_timestamp.as_ref(), "creation time") {
        Ok(created) => created,
        Err(problem) => return (key, Err(bad(problem))),
    };
    let fields: BTreeMap<String, srelens_kube::k8s_openapi::serde_json::Value> =
        if let srelens_kube::k8s_openapi::serde_json::Value::Object(map) = &object.data {
            map.iter()
                .filter(|(k, _)| !DROPPED.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        } else {
            BTreeMap::new()
        };
    let row = CustomObject {
        namespace,
        name,
        resource_version,
        created,
        labels: meta.labels.clone().unwrap_or_default(),
        annotations: meta.annotations.clone().unwrap_or_default(),
        fields,
    };
    (key, Ok(row))
}

fn target_of(context: &lensai_core::ContextId, crd: &CrdKind, scope: &NamespaceScope) -> Target {
    Target {
        context: context.clone(),
        namespace: match (scope, crd.namespaced) {
            (NamespaceScope::One(ns), true) => Some(ns.clone()),
            (NamespaceScope::One(_) | NamespaceScope::All, _) => None,
        },
        kind: crd.kind.clone(),
        name: None,
    }
}

/// Keeps `sink` current with the instances of `crd` until the sink is dropped or RBAC refuses.
pub(in crate::srelens_backend) fn watch_objects(
    cache: Arc<ClientCache>,
    context: lensai_core::ContextId,
    crd: CrdKind,
    scope: NamespaceScope,
    sink: WatchSink<CustomObject>,
) -> crate::backend::BoxFuture {
    Box::pin(async move {
        let target = target_of(&context, &crd, &scope);
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => {
                sink.failed(query_error(&target, &message));
                return;
            }
        };
        let resource = ApiResource::from_gvk_with_plural(
            &GroupVersionKind::gvk(&crd.group, &crd.version, &crd.kind),
            &crd.plural,
        );
        let api: Api<DynamicObject> = match (&scope, crd.namespaced) {
            (NamespaceScope::One(ns), true) => Api::namespaced_with(client, ns, &resource),
            (NamespaceScope::One(_) | NamespaceScope::All, _) => Api::all_with(client, &resource),
        };
        let stream = watcher::watcher(api, Config::default())
            .default_backoff()
            .boxed();
        pump(stream, convert, target, sink).await;
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::srelens_backend::test_support::sink;
    use futures::stream;
    use lensai_core::{Freshness, QueryErrorKind, QueryResult};
    use srelens_kube::k8s_openapi::serde_json::{Value, json};
    use srelens_kube::kube;
    use srelens_kube::kube::core::Status;
    use srelens_kube::kube::runtime::watcher::Event;

    fn object(ns: &str, name: &str, rv: &str, extra: Value) -> DynamicObject {
        let mut v = json!({
            "apiVersion": "argoproj.io/v1alpha1", "kind": "Application",
            "metadata": {"name": name, "namespace": ns, "resourceVersion": rv,
                         "labels": {"team": "shop"},
                         "creationTimestamp": "2026-11-30T00:00:00Z"},
        });
        if let (Some(base), Value::Object(add)) = (v.as_object_mut(), extra) {
            base.extend(add);
        }
        serde_json::from_value(v).unwrap()
    }

    fn rows_of(slot: &crate::backend::Slot<CustomObject>) -> Vec<CustomObject> {
        match slot.latest().as_deref() {
            Some(QueryResult::Value(s)) => s.value.clone(),
            other => panic!("expected rows, got {other:?}"),
        }
    }

    #[test]
    fn spec_and_status_are_kept_and_secret_payloads_dropped() {
        // derived: the object shape of argo-cd.readthedocs.io/en/stable/operator-manual/
        // declarative-setup (read 2026-11-30): spec and status at the top level next to
        // metadata; and rule D7 (data, stringData, binaryData never leave the watcher).
        let (key, row) = convert(&object(
            "argocd",
            "checkout",
            "812",
            json!({"spec": {"project": "default"}, "status": {"health": {"status": "Healthy"}},
                   "data": {"password": "x"}, "stringData": {"k": "v"}, "binaryData": {"b": "c"}}),
        ));
        assert_eq!(key, ("argocd".to_owned(), "checkout".to_owned()));
        let row = row.unwrap();
        assert_eq!(row.resource_version, "812");
        assert_eq!(row.labels.get("team").map(String::as_str), Some("shop"));
        assert_eq!(
            row.fields.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["spec", "status"]
        );
        assert_eq!(row.fields["status"]["health"]["status"], json!("Healthy"));
    }

    #[test]
    fn an_object_without_a_resource_version_cannot_be_shown() {
        // derived: rule A5: a change must be bindable to the object's version; and A1: not
        // shown rather than shown wrong.
        let mut o = object("a", "x", "1", json!({}));
        o.metadata.resource_version = None;
        let (_, row) = convert(&o);
        assert!(row.is_err());
        let mut o = object("a", "x", "1", json!({}));
        o.metadata.name = None;
        assert!(convert(&o).1.is_err());
    }

    fn target() -> Target {
        Target {
            context: lensai_core::ContextId("staging-eu".into()),
            namespace: None,
            kind: "Application".into(),
            name: None,
        }
    }

    #[tokio::test]
    async fn a_list_then_a_status_change_reach_the_sink_live() {
        // derived: kube-runtime 4.2.1 watcher::Event docs (Init, InitApply, InitDone, Apply);
        // wave-10.md "Done when": custom kinds are watched, not polled.
        let (sink, slot) = sink::<CustomObject>();
        let events = vec![
            Ok(Event::Init),
            Ok(Event::InitApply(object(
                "a",
                "one",
                "1",
                json!({"status": {"phase": "Progressing"}}),
            ))),
            Ok(Event::InitDone),
            Ok(Event::Apply(object(
                "a",
                "one",
                "2",
                json!({"status": {"phase": "Healthy"}}),
            ))),
        ];
        pump(stream::iter(events), convert, target(), sink).await;
        // The stream ended, so the value is stale now (rule A2): the rows are the last seen.
        let rows = rows_of(&slot);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].resource_version, "2");
        assert_eq!(rows[0].fields["status"]["phase"], json!("Healthy"));
        assert!(matches!(
            slot.latest().as_deref(),
            Some(QueryResult::Value(s)) if matches!(s.freshness, Freshness::Stale { .. })
        ));
    }

    #[tokio::test]
    async fn a_forbidden_list_is_a_failure_that_ends_the_watch() {
        // derived: srelens watch.rs is_permanent_watch_error (only 403 is permanent) and rule A1:
        // forbidden is not an empty list.
        let (sink, slot) = sink::<CustomObject>();
        let denied = kube::Error::Api(Box::new(Status::failure("no", "Forbidden").with_code(403)));
        let events: Vec<Result<Event<DynamicObject>, watcher::Error>> = vec![
            Err(watcher::Error::InitialListFailed(denied)),
            Ok(Event::Init),
        ];
        pump(stream::iter(events), convert, target(), sink).await;
        assert!(matches!(
            slot.latest().as_deref(),
            Some(QueryResult::Error(e)) if e.kind == QueryErrorKind::Forbidden
        ));
    }
}
