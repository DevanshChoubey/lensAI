//! The History recorder's reads and the questions asked of it (Wave 37), and the saved history
//! behind the Timeline and the History tab (Wave 40).

use super::{Api, Ticket};
use crate::changes_log::{ChangeKind, History, Recorded};
use crate::history_store::{HistoryError, HistoryInfo, StoreStatus, StoredChange};
use crate::timeline::{EventsIn, TimelineFilter, TimelineView};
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
        let secrets = self.backend.secret_rows(context, scope.clone());
        let recorder = std::sync::Arc::clone(&self.recorder);
        let store = std::sync::Arc::clone(&self.history);
        let clock = std::sync::Arc::clone(&self.clock);
        let context = context.clone();
        self.spawn_ticket(span, async move {
            // The file is read (and old changes dropped) here, on the runtime, before anything
            // is appended; a file that cannot be read is left as it is.
            store.ensure_loaded(&context, clock.now());
            let QueryResult::Value(found) = read.await else {
                return;
            };
            let now = clock.now();
            let secret_rows = match secrets.await {
                QueryResult::Value(s) => s.value,
                QueryResult::Unsupported { .. } | QueryResult::Error(_) => Vec::new(),
            };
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
            let fresh = match recorder.lock() {
                Ok(mut r) => {
                    r.observe(&context, now, &crate::changes_log::RECORDED_KINDS, objects);
                    r.observe_secrets(&context, now, &secret_rows);
                    r.observe_warnings(&context, now, warnings);
                    r.set_events_note(&context, events_note);
                    r.take_fresh(&context)
                }
                Err(_) => Vec::new(),
            };
            if let Err(error) = store.append(&context, now, fresh) {
                tracing::warn!(%error, "saved history: a change could not be written");
            }
        })
    }

    /// What was recorded about an object; `None` before the recording started on its context.
    /// The spec and status rows are the saved history's (the Timeline's own, from earlier
    /// sessions too) while it can be read; Warning events are this session's. When the saved
    /// history cannot be read the rows are this session's, and [`Api::history_status`] says so.
    pub fn history_of(&self, of: &ObjectRef) -> Option<History> {
        let mut history = self.recorder.lock().ok()?.history(of)?;
        if self
            .history
            .status(&of.context)
            .is_some_and(|s| s.writable())
        {
            let saved = self.history.rows(&of.context, |c| {
                c.kind == of.kind && c.namespace == of.namespace && c.name == of.name
            });
            let mut rows: Vec<Recorded> = saved.iter().map(recorded).collect();
            rows.extend(
                history
                    .rows
                    .iter()
                    .filter(|r| r.kind == ChangeKind::Warning)
                    .cloned(),
            );
            rows.sort_by_key(|r| std::cmp::Reverse(r.at));
            history.rows = rows;
        }
        Some(history)
    }

    /// Spec changes the saved history holds for a context, for "What changed before"; this
    /// session's when the saved history cannot be read.
    pub fn recorded_changes(
        &self,
        context: &ContextId,
    ) -> Option<Vec<kubecortex_core::sre::ChangeEvent>> {
        let session = self.recorder.lock().ok()?.spec_changes(context)?;
        if !self.history.status(context).is_some_and(|s| s.writable()) {
            return Some(session);
        }
        let mut out: Vec<kubecortex_core::sre::ChangeEvent> = self
            .history
            .rows(context, |c| c.change == ChangeKind::Spec)
            .into_iter()
            .map(|c| kubecortex_core::sre::ChangeEvent {
                source: kubecortex_core::sre::ChangeSource::SpecChange,
                subject: c.object(context),
                name: c.name.clone(),
                revision: None,
                at: c.at(),
            })
            .collect();
        out.sort_by_key(|c| c.at);
        Some(out)
    }

    /// The Timeline of `context`: `events` and the saved changes, merged and filtered. Reads
    /// memory only; the saved history is read when the context is recorded.
    #[must_use]
    pub fn timeline(
        &self,
        context: &ContextId,
        events: EventsIn<'_>,
        filter: &TimelineFilter,
    ) -> TimelineView {
        let changes = self.history.rows(context, |_| true);
        let mut view = crate::timeline::build(self.clock.now(), events, &changes, filter);
        view.store = self.history.status(context);
        if let Some(info) = self.history.info(context) {
            view.saved_since = info.since;
            view.store_bytes = info.used_bytes;
            view.store_cap_bytes = info.cap_bytes;
        }
        view
    }

    /// The state of the saved history of `context`; `None` until it has been read.
    #[must_use]
    pub fn history_status(&self, context: &ContextId) -> Option<StoreStatus> {
        self.history.status(context)
    }

    /// What Settings shows about the saved history of `context`; `None` until it has been read.
    #[must_use]
    pub fn history_info(&self, context: &ContextId) -> Option<HistoryInfo> {
        self.history.info(context)
    }

    /// Reads the saved history of `context` if that has not happened (file I/O on the runtime).
    pub fn open_history(&self, context: &ContextId) -> Ticket<()> {
        let span = tracing::info_span!("open_history", context = %context);
        let store = std::sync::Arc::clone(&self.history);
        let clock = std::sync::Arc::clone(&self.clock);
        let context = context.clone();
        self.spawn_ticket(span, async move {
            store.ensure_loaded(&context, clock.now());
        })
    }

    /// Replaces the saved history of `context` with an empty one, whatever the file held. Only
    /// Settings' "Clear history", after its confirmation, calls this.
    pub fn clear_history(&self, context: &ContextId) -> Ticket<Result<(), HistoryError>> {
        let span = tracing::info_span!("clear_history", context = %context);
        let store = std::sync::Arc::clone(&self.history);
        let context = context.clone();
        self.spawn_ticket(span, async move { store.clear(&context) })
    }
}

fn recorded(c: &StoredChange) -> Recorded {
    Recorded {
        at: c.at(),
        kind: c.change,
        what: c.what.clone(),
        diff: c.diff.clone(),
        by: c.by.clone(),
    }
}
