//! The History section of a pane (Wave 37): only what the app was told or the cluster returns now,
//! never a value from the past that nothing kept. Rows are `ReplicaSet` or `ControllerRevision`
//! revisions, the object's events, and the times in its `managedFields`. A read that failed or was
//! refused is said so and is not "nothing happened" (rule A1); a read that came back empty says
//! what the cluster keeps and for how long, so empty is not "nothing happened" either.

use super::{items, obj, read, str_of};
use crate::kube_backend::convert::parse_time;
use crate::kube_backend::kinds::failure_reason;
use kubecortex_core::{DetailsPart, DetailsSection, DetailsValue, ObjectRef, ResourceKind, Tone};
use kubecortex_kube::k8s_openapi::api::apps::v1::{ControllerRevision, ReplicaSet};
use kubecortex_kube::k8s_openapi::api::core::v1::Event;
use kubecortex_kube::k8s_openapi::serde_json::Value;
use kubecortex_kube::kube::Client;
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::core::ApiResource;
use std::time::SystemTime;

/// The kinds with a History section.
pub(crate) const fn has_history(kind: ResourceKind) -> bool {
    matches!(
        kind,
        ResourceKind::Deployment
            | ResourceKind::StatefulSet
            | ResourceKind::DaemonSet
            | ResourceKind::Service
            | ResourceKind::Ingress
            | ResourceKind::ConfigMap
            | ResourceKind::PersistentVolumeClaim
            | ResourceKind::Pod
    )
}

/// What the cluster returned for the two reads, as JSON objects, or why it could not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reads {
    /// `ReplicaSet`s (Deployment) or `ControllerRevision`s (`StatefulSet`, `DaemonSet`) it owns;
    /// `Ok(None)` for a kind that has none.
    pub revisions: Result<Option<Vec<Value>>, String>,
    /// Events whose involved object is this one.
    pub events: Result<Vec<Value>, String>,
}

struct Entry {
    at: Option<SystemTime>,
    source: &'static str,
    what: String,
    detail: String,
}

fn text_at(v: &Value, key: &str) -> String {
    str_of(v, key).unwrap_or_default().to_owned()
}

fn images(set: &Value) -> String {
    let template = obj(obj(obj(set, "spec"), "template"), "spec");
    items(template, "containers")
        .iter()
        .filter_map(|c| Some(format!("{} {}", str_of(c, "name")?, str_of(c, "image")?)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn revision_entries(kind: ResourceKind, sets: &[Value]) -> Vec<Entry> {
    sets.iter()
        .filter_map(|set| {
            let meta = obj(set, "metadata");
            let at = str_of(meta, "creationTimestamp").and_then(parse_time);
            if kind == ResourceKind::Deployment {
                let n = str_of(
                    obj(meta, "annotations"),
                    "deployment.kubernetes.io/revision",
                )?;
                Some(Entry {
                    at,
                    source: "ReplicaSet",
                    what: format!("Revision {n}"),
                    detail: images(set),
                })
            } else {
                let n = set.get("revision").and_then(Value::as_i64)?;
                Some(Entry {
                    at,
                    source: "ControllerRevision",
                    what: format!("Revision {n}"),
                    detail: String::new(),
                })
            }
        })
        .collect()
}

fn event_entries(events: &[Value]) -> Vec<Entry> {
    events
        .iter()
        .map(|e| {
            let at = ["lastTimestamp", "eventTime", "firstTimestamp"]
                .iter()
                .find_map(|k| str_of(e, k).and_then(parse_time))
                .or_else(|| str_of(obj(e, "metadata"), "creationTimestamp").and_then(parse_time));
            Entry {
                at,
                source: "Event",
                what: text_at(e, "reason"),
                detail: text_at(e, "message"),
            }
        })
        .collect()
}

fn write_entries(object: &Value) -> Vec<Entry> {
    items(obj(object, "metadata"), "managedFields")
        .iter()
        .filter_map(|m| {
            let manager = str_of(m, "manager")?;
            let operation = text_at(m, "operation");
            let sub = str_of(m, "subresource").map_or_else(String::new, |s| format!(" ({s})"));
            Some(Entry {
                at: str_of(m, "time").and_then(parse_time),
                source: "Written",
                what: format!("Written by {manager}"),
                detail: format!("{operation}{sub}"),
            })
        })
        .collect()
}

fn row(e: &Entry) -> Vec<DetailsValue> {
    vec![
        e.at.map_or_else(
            || DetailsValue::Text("time not recorded".to_owned()),
            DetailsValue::Time,
        ),
        DetailsValue::Text(e.source.to_owned()),
        DetailsValue::Text(e.what.clone()),
        DetailsValue::Text(e.detail.clone()),
    ]
}

/// The section, from what was read. Pure.
pub(crate) fn section_of(of: &ObjectRef, object: &Value, reads: &Reads) -> DetailsSection {
    let mut entries = Vec::new();
    let mut notes = Vec::new();
    let mut partial = false;
    let mut revisions = 0;
    match &reads.revisions {
        Ok(Some(sets)) => {
            let found = revision_entries(of.kind, sets);
            revisions = found.len();
            entries.extend(found);
        }
        Ok(None) => {}
        Err(why) => {
            partial = true;
            notes.push(format!(
                "Revisions could not be read ({why}), so they are not recorded here. That is not the same as none."
            ));
        }
    }
    match &reads.events {
        Ok(events) => entries.extend(event_entries(events)),
        Err(why) => {
            partial = true;
            notes.push(format!(
                "Events could not be read ({why}), so they are not recorded here. That is not the same as none."
            ));
        }
    }
    entries.extend(write_entries(object));
    // Newest first; an entry with no time last.
    entries.sort_by_key(|e| std::cmp::Reverse(e.at));
    let mut parts = Vec::new();
    if entries.is_empty() {
        parts.push(DetailsPart::Note(if partial {
            "Nothing could be listed from what was readable.".to_owned()
        } else {
            "The cluster returned no revisions, events or writes for this object. The cluster keeps events only for a limited time, so older ones are gone, which is not the same as nothing having happened.".to_owned()
        }));
    } else {
        parts.push(DetailsPart::Table {
            columns: ["When", "Source", "What", "Detail"]
                .map(str::to_owned)
                .to_vec(),
            rows: entries.iter().map(row).collect(),
        });
    }
    if revisions > 1 && of.kind == ResourceKind::Deployment {
        parts.push(DetailsPart::Note(
            "A rolled-back revision reuses its ReplicaSet, which keeps the time it was first created: the time shown for a revision is not the time of the rollback.".to_owned(),
        ));
    }
    parts.extend(notes.into_iter().map(DetailsPart::Note));
    parts.push(DetailsPart::Note(
        "Only what the cluster keeps is listed: a field's earlier values are not recorded, and each writer's latest write is kept, not every write.".to_owned(),
    ));
    let (gist, tone) = if partial {
        ("partial".to_owned(), Some(Tone::Warn))
    } else if entries.is_empty() {
        ("none returned".to_owned(), None)
    } else {
        (format!("{} entries", entries.len()), None)
    };
    DetailsSection {
        title: "History".to_owned(),
        gist,
        tone,
        open: false,
        parts,
    }
}

/// Reads the revisions and events of `of` and builds its section; `None` for a kind without one.
pub(crate) async fn pane_section(
    client: &Client,
    of: &ObjectRef,
    object: &Value,
) -> Option<DetailsSection> {
    if !has_history(of.kind) {
        return None;
    }
    let ns = of.namespace.as_deref();
    let owner = read::uid(object);
    let revisions = match of.kind {
        ResourceKind::Deployment => read::list(
            client,
            ApiResource::erase::<ReplicaSet>(&()),
            ns,
            read::selector(object),
        )
        .await
        .map(|all| Some(read::owned(all, &[owner])))
        .map_err(|e| failure_reason(&e)),
        ResourceKind::StatefulSet | ResourceKind::DaemonSet => read::list(
            client,
            ApiResource::erase::<ControllerRevision>(&()),
            ns,
            read::selector(object),
        )
        .await
        .map(|all| Some(read::owned(all, &[owner])))
        .map_err(|e| failure_reason(&e)),
        ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Node
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::Secret
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => Ok(None),
    };
    let params = ListParams::default().fields(&format!(
        "involvedObject.name={},involvedObject.kind={}",
        of.name, of.kind
    ));
    let events = read::list(client, ApiResource::erase::<Event>(&()), ns, params)
        .await
        .map_err(|e| failure_reason(&e));
    Some(section_of(of, object, &Reads { revisions, events }))
}

#[cfg(test)]
mod tests;
