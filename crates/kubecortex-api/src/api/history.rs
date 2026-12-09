//! The History recorder's reads and the questions asked of it (Wave 37).

use super::{Api, Ticket};
use crate::changes_log::History;
use kubecortex_core::{ContextId, ObjectRef, QueryResult, ReadScope, ResourceKind};
use serde_json::Value;
use std::time::SystemTime;

fn kind_of(name: &str) -> Option<ResourceKind> {
    Some(match name {
        "Deployment" => ResourceKind::Deployment,
        "StatefulSet" => ResourceKind::StatefulSet,
        "DaemonSet" => ResourceKind::DaemonSet,
        "Service" => ResourceKind::Service,
        "Ingress" => ResourceKind::Ingress,
        "ConfigMap" => ResourceKind::ConfigMap,
        "PersistentVolumeClaim" => ResourceKind::PersistentVolumeClaim,
        "Pod" => ResourceKind::Pod,
        _ => return None,
    })
}

fn text<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut at = v;
    for p in path {
        at = at.get(*p)?;
    }
    at.as_str()
}

fn when(event: &Value) -> Option<SystemTime> {
    ["lastTimestamp", "eventTime", "firstTimestamp"]
        .iter()
        .find_map(|k| event.get(*k).and_then(Value::as_str))
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .and_then(|ts| {
            let secs = u64::try_from(ts.as_second()).ok()?;
            std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(secs))
        })
}

impl Api {
    /// Reads the recorded kinds and the Warning events once and records what changed since the
    /// last read. The first read only starts the recording.
    pub fn record_changes(&self, context: &ContextId, scope: &ReadScope) -> Ticket<()> {
        let span = tracing::info_span!("record_changes", context = %context);
        let read = self.backend.object_snapshots(context, scope.clone());
        let recorder = std::sync::Arc::clone(&self.recorder);
        let clock = std::sync::Arc::clone(&self.clock);
        let context = context.clone();
        self.spawn_ticket(span, async move {
            let QueryResult::Value(found) = read.await else {
                return;
            };
            let now = clock.now();
            let events_note = found
                .scope
                .missing()
                .and_then(|m| m.into_iter().find(|m| m.starts_with("Event: ")));
            let (mut objects, mut warnings) = (Vec::new(), Vec::new());
            for (of, value) in found.value {
                if of.kind != ResourceKind::Event {
                    objects.push((of, value));
                    continue;
                }
                let target = ObjectRef {
                    context: context.clone(),
                    namespace: text(&value, &["involvedObject", "namespace"]).map(str::to_owned),
                    kind: match text(&value, &["involvedObject", "kind"]).and_then(kind_of) {
                        Some(k) => k,
                        None => continue,
                    },
                    name: text(&value, &["involvedObject", "name"])
                        .unwrap_or_default()
                        .to_owned(),
                };
                let key = format!(
                    "{}|{}",
                    text(&value, &["metadata", "uid"]).unwrap_or_default(),
                    text(&value, &["metadata", "name"]).unwrap_or_default()
                );
                warnings.push((
                    target,
                    key,
                    text(&value, &["reason"]).unwrap_or_default().to_owned(),
                    text(&value, &["message"]).unwrap_or_default().to_owned(),
                    when(&value).unwrap_or(now),
                ));
            }
            if let Ok(mut r) = recorder.lock() {
                r.observe(&context, now, &crate::changes_log::RECORDED_KINDS, objects);
                r.observe_warnings(&context, now, warnings);
                r.set_events_note(&context, events_note);
            }
        })
    }

    /// What was recorded about an object; `None` before the recording started on its context.
    pub fn history_of(&self, of: &ObjectRef) -> Option<History> {
        self.recorder.lock().ok()?.history(of)
    }

    /// Spec changes the recorder saw in a context, for "What changed before".
    pub fn recorded_changes(
        &self,
        context: &ContextId,
    ) -> Option<Vec<kubecortex_core::sre::ChangeEvent>> {
        self.recorder.lock().ok()?.spec_changes(context)
    }
}
