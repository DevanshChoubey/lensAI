//! Events: KubeCortex event summaries as [`EventRow`]s, filtered to one object and ordered
//! (rules A1, A7).

use super::convert::{RowError, parse_time};
use super::watches::{finish, report_status, row_failure};
use crate::backend::{BoxFuture, WatchSink};
use kubecortex_core::{ContextId, EventRow, EventType, ObjectRef, ReadScope, ResultScope, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::events::EventSummary;
use kubecortex_kube::watch::watch_events as kube_watch_events;
use std::cmp::Reverse;
use std::sync::Arc;
use std::time::SystemTime;

fn event_type(text: &str) -> EventType {
    match text {
        "Normal" => EventType::Normal,
        "Warning" => EventType::Warning,
        other => EventType::Other(other.to_owned()),
    }
}

/// An optional RFC 3339 text as a time; text that is present but unreadable is an error.
fn optional_time(text: Option<&str>) -> Result<Option<SystemTime>, String> {
    match text {
        None | Some("") => Ok(None),
        Some(text) => parse_time(text)
            .map(Some)
            .ok_or_else(|| format!("time {text:?} is not RFC 3339")),
    }
}

/// KubeCortex writes `object` as `{kind}/{name}`. A kind has no `/`, so the first one splits it.
fn involved_of(summary: &EventSummary) -> Option<(String, String)> {
    let (kind, name) = summary.object.split_once('/')?;
    Some((kind.to_owned(), name.to_owned()))
}

fn event_row(summary: &EventSummary) -> Result<EventRow, RowError> {
    let bad = |problem: String| RowError {
        kind: "Event",
        name: summary.name.clone(),
        problem,
    };
    let involved = involved_of(summary).ok_or_else(|| {
        bad(format!(
            "involved object {:?} is not kind/name",
            summary.object
        ))
    })?;
    let count = u32::try_from(summary.count)
        .map_err(|_| bad(format!("count {} is negative", summary.count)))?;
    Ok(EventRow {
        namespace: summary.namespace.clone(),
        involved,
        event_type: event_type(&summary.type_),
        reason: summary.reason.clone(),
        message: summary.message.clone(),
        count,
        first_seen: optional_time(summary.first_created.as_deref()).map_err(&bad)?,
        last_seen: optional_time(summary.created.as_deref()).map_err(&bad)?,
    })
}

/// Whether `summary` is about `involved`: same kind, name and, when the object has one,
/// namespace. An event lives in its object's namespace.
fn is_about(summary: &EventSummary, involved: &ObjectRef) -> bool {
    let kind_and_name = involved_of(summary)
        .is_some_and(|(kind, name)| kind == involved.kind.as_str() && name == involved.name);
    let namespace = involved
        .namespace
        .as_ref()
        .is_none_or(|ns| *ns == summary.namespace);
    kind_and_name && namespace
}

/// One update as rows, only those about `involved` when given, newest `last_seen` first and
/// then by the event's own name, so ties are stable (rule A7). Events without a time go last.
pub(super) fn event_rows(
    summaries: &[EventSummary],
    involved: Option<&ObjectRef>,
) -> Result<Vec<EventRow>, RowError> {
    let mut keyed = summaries
        .iter()
        .filter(|s| involved.is_none_or(|object| is_about(s, object)))
        .map(|s| event_row(s).map(|row| (row, s.name.as_str())))
        .collect::<Result<Vec<_>, _>>()?;
    keyed.sort_by(|(a, a_name), (b, b_name)| {
        (Reverse(a.last_seen), *a_name).cmp(&(Reverse(b.last_seen), *b_name))
    });
    Ok(keyed.into_iter().map(|(row, _)| row).collect())
}

pub(super) fn watch_events(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
    involved: Option<ObjectRef>,
    sink: WatchSink<EventRow>,
) -> BoxFuture {
    let (namespace, target_namespace) = match scope {
        ReadScope::All => (String::new(), None),
        ReadScope::One(ns) => (ns.clone(), Some(ns)),
    };
    let target = Target {
        context: context.clone(),
        namespace: target_namespace,
        kind: "Event".to_owned(),
        name: None,
    };
    Box::pin(async move {
        let update_sink = sink.clone();
        let update_target = target.clone();
        let status_sink = sink.clone();
        let outcome = kube_watch_events(
            cache,
            context.0,
            namespace,
            move |summaries: Vec<EventSummary>| match event_rows(&summaries, involved.as_ref()) {
                Ok(rows) => update_sink.rows(rows, ResultScope::Complete),
                Err(e) => update_sink.failed(row_failure(&update_target, &e)),
            },
            move |status| report_status(status, &status_sink),
        )
        .await;
        finish(outcome, &target, &sink);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::ResourceKind;
    use std::time::{Duration, UNIX_EPOCH};

    // provenance of the fixtures: derived from the Kubernetes API reference (Event v1 core,
    // https://kubernetes.io/docs/reference/kubernetes-api/cluster-resources/event-v1/, read
    // 2026-11-29) and the kubecortex `EventSummary` field meanings (events.rs, rev e46211d0).
    // Everything is fictional. 1970-01-01T00:01:00Z is 60 s after the epoch, :02:00Z is 120 s.
    fn summary(name: &str, namespace: &str, object: &str, last: Option<&str>) -> EventSummary {
        EventSummary {
            name: format!("{namespace}/{name}"),
            namespace: namespace.to_owned(),
            type_: "Warning".to_owned(),
            reason: "BackOff".to_owned(),
            object: object.to_owned(),
            object_api_version: "v1".to_owned(),
            source: "kubelet".to_owned(),
            first_age: String::new(),
            first_created: Some("1970-01-01T00:00:30Z".to_owned()),
            message: "Back-off restarting failed container".to_owned(),
            created: last.map(str::to_owned),
            age: String::new(),
            created_at: last.unwrap_or_default().to_owned(),
            count: 4,
        }
    }

    fn pod(namespace: &str, name: &str) -> ObjectRef {
        ObjectRef {
            context: ContextId("ctx-a".to_owned()),
            namespace: Some(namespace.to_owned()),
            kind: ResourceKind::Pod,
            name: name.to_owned(),
        }
    }

    #[test]
    fn a_summary_becomes_a_row() {
        let row = event_row(&summary(
            "e1",
            "shop",
            "Pod/api-1",
            Some("1970-01-01T00:01:00Z"),
        ))
        .expect("row");
        assert_eq!(row.namespace, "shop");
        assert_eq!(row.involved, ("Pod".to_owned(), "api-1".to_owned()));
        assert_eq!(row.event_type, EventType::Warning);
        assert_eq!(row.reason, "BackOff");
        assert_eq!(row.count, 4);
        assert_eq!(row.first_seen, Some(UNIX_EPOCH + Duration::from_secs(30)));
        assert_eq!(row.last_seen, Some(UNIX_EPOCH + Duration::from_secs(60)));
    }

    #[test]
    fn event_types_keep_unknown_text() {
        // provenance: Event.type is "Normal" or "Warning" in the reference; other text is kept.
        assert_eq!(event_type("Normal"), EventType::Normal);
        assert_eq!(event_type("Warning"), EventType::Warning);
        assert_eq!(event_type("Odd"), EventType::Other("Odd".to_owned()));
        assert_eq!(event_type(""), EventType::Other(String::new()));
    }

    #[test]
    fn only_events_about_the_given_object_remain() {
        // provenance: derived from `involvedObject {kind, name, namespace}` in the Event
        // reference: an event is about an object when kind, name and (for a namespaced object)
        // namespace match. The same pod name in another namespace is another pod.
        let all = [
            summary("e1", "shop", "Pod/api-1", Some("1970-01-01T00:01:00Z")),
            summary("e2", "shop", "Pod/api-2", Some("1970-01-01T00:01:00Z")),
            summary("e3", "other", "Pod/api-1", Some("1970-01-01T00:01:00Z")),
            summary("e4", "shop", "Node/api-1", Some("1970-01-01T00:01:00Z")),
        ];
        let rows = event_rows(&all, Some(&pod("shop", "api-1"))).expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].namespace, "shop");
        assert_eq!(rows[0].involved.1, "api-1");
        assert_eq!(event_rows(&all, None).expect("rows").len(), 4);
    }

    #[test]
    fn rows_are_newest_first_then_by_event_name_and_undated_last() {
        // provenance: derived from rule A7 (stable order) and the task: last_seen descending,
        // then the event's own name ascending. `b` and `a` tie at 120 s; `none` has no time. The
        // message of each fixture is its name, so the result order can be read from the rows.
        let named = |name: &str, last: Option<&str>| {
            let mut s = summary(name, "shop", "Pod/p", last);
            s.message = name.to_owned();
            s
        };
        let all = [
            named("none", None),
            named("old", Some("1970-01-01T00:01:00Z")),
            named("b", Some("1970-01-01T00:02:00Z")),
            named("a", Some("1970-01-01T00:02:00Z")),
        ];
        let order = |input: &[EventSummary]| -> Vec<String> {
            event_rows(input, None)
                .expect("rows")
                .into_iter()
                .map(|r| r.message)
                .collect()
        };
        assert_eq!(order(&all), ["a", "b", "old", "none"]);
        let mut reversed = all.to_vec();
        reversed.reverse();
        assert_eq!(order(&reversed), ["a", "b", "old", "none"]);
    }

    #[test]
    fn an_unreadable_event_fails_the_update() {
        // provenance: derived from rule A1, as for pods: a guessed value is a wrong number.
        let mut bad_count = summary("e", "shop", "Pod/p", None);
        bad_count.count = -1;
        assert!(event_rows(&[bad_count], None).is_err());
        let bad_time = summary("e", "shop", "Pod/p", Some("yesterday"));
        assert!(event_rows(&[bad_time], None).is_err());
        let bad_object = summary("e", "shop", "no-slash", None);
        assert!(event_rows(&[bad_object], None).is_err());
    }
}
