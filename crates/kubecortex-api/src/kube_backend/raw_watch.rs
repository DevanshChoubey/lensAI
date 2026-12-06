//! A watch over raw objects, for the kinds whose KubeCortex summary lacks what the screen needs
//! (conditions, images, strategy, taints, zone). KubeCortex's own loop is private, so this one
//! follows its reporting rules (rules A1, A2, D4):
//!
//! - Every list is complete: rows are replaced only when a list finishes (`InitDone`) or an
//!   object changes, never while a re-list is half built.
//! - A restarted list (`Init`) marks what is shown as dropped, so it turns stale until the new
//!   list lands. A watcher error does the same once a list has been delivered.
//! - An error before any list was delivered is reported as a failure (an unreachable cluster is
//!   not an empty list) and is replaced by rows when the watcher recovers.
//! - A 403 from the server never heals by itself: it is reported and the watch ends. Other
//!   errors, including 401, are retried with the watcher's backoff, as KubeCortex does.
//! - An object that cannot be converted exactly fails the whole update, naming the object.

use super::convert::RowError;
use super::kube_error::CallError;
use super::watches::row_failure;
use crate::backend::WatchSink;
use futures::StreamExt;
use kubecortex_core::{ResultScope, Target};
use kubecortex_kube::k8s_openapi::serde::de::DeserializeOwned;
use kubecortex_kube::kube::runtime::WatchStreamExt;
use kubecortex_kube::kube::runtime::watcher::{self, Config, Event};
use kubecortex_kube::kube::{self, Api, Resource};
use std::collections::BTreeMap;
use std::fmt::Debug;

/// An object's identity in a list: `(namespace, name)`; the namespace is empty for a
/// cluster-scoped kind. Its order is the order rows are shown in (rule A7).
pub(super) type Key = (String, String);

/// A converted object: its key and either its row or why it has none.
pub(super) type Converted<T> = (Key, Result<T, RowError>);

/// What one watch event means for the sink.
#[derive(Debug, PartialEq)]
pub(super) enum Step<T> {
    /// Nothing to report yet (a list is being built).
    Quiet,
    /// A list is being rebuilt: what is shown may be out of date.
    Dropped,
    /// The current full list.
    Rows(Vec<T>),
    /// An object in the list could not be converted exactly, so the list is not shown.
    Bad(RowError),
}

/// Folds watch events into the full list the sink wants.
pub(super) struct Reducer<T> {
    shown: BTreeMap<Key, Result<T, RowError>>,
    building: Option<BTreeMap<Key, Result<T, RowError>>>,
}

impl<T: Clone> Reducer<T> {
    pub(super) fn new() -> Self {
        Self {
            shown: BTreeMap::new(),
            building: None,
        }
    }

    /// Applies one event; `convert` turns an object into its key and row.
    pub(super) fn apply<K>(
        &mut self,
        event: Event<K>,
        convert: impl Fn(&K) -> Converted<T>,
    ) -> Step<T> {
        match event {
            Event::Init => {
                self.building = Some(BTreeMap::new());
                Step::Dropped
            }
            Event::InitApply(object) => {
                let (key, row) = convert(&object);
                match self.building.as_mut() {
                    Some(building) => building.insert(key, row),
                    None => self.shown.insert(key, row),
                };
                Step::Quiet
            }
            Event::InitDone => {
                if let Some(building) = self.building.take() {
                    self.shown = building;
                }
                self.emit()
            }
            Event::Apply(object) => {
                let (key, row) = convert(&object);
                self.shown.insert(key, row);
                self.emit()
            }
            Event::Delete(object) => {
                let (key, _) = convert(&object);
                self.shown.remove(&key);
                self.emit()
            }
        }
    }

    fn emit(&self) -> Step<T> {
        let mut rows = Vec::with_capacity(self.shown.len());
        for row in self.shown.values() {
            match row {
                Ok(row) => rows.push(row.clone()),
                Err(error) => return Step::Bad(error.clone()),
            }
        }
        Step::Rows(rows)
    }
}

/// A watcher error as a call error (so it is worded and classified like every other kube
/// failure), and whether it is a 403 that retrying will not fix.
pub(super) fn watch_error(error: watcher::Error) -> (CallError, bool) {
    let call = match error {
        watcher::Error::InitialListFailed(e)
        | watcher::Error::WatchStartFailed(e)
        | watcher::Error::WatchFailed(e) => CallError::Kube(e),
        watcher::Error::WatchError(status) => CallError::Kube(kube::Error::Api(status)),
        watcher::Error::NoResourceVersion => {
            return (
                CallError::Kube(kube::Error::Service(
                    "the server returned no resourceVersion for the list".into(),
                )),
                false,
            );
        }
    };
    let permanent = call.status_code() == Some(403);
    (call, permanent)
}

/// Runs the watch until the stream ends, a 403 stops it, or the future is dropped (which drops
/// the connection, rule D4).
pub(super) async fn run<K, T>(
    api: Api<K>,
    convert: fn(&K) -> Converted<T>,
    target: Target,
    sink: WatchSink<T>,
) where
    K: Resource<DynamicType = ()> + Clone + DeserializeOwned + Debug + Send + 'static,
    T: Clone + Send + Sync + 'static,
{
    let stream = watcher::watcher(api, Config::default())
        .default_backoff()
        .boxed();
    pump(stream, convert, target, sink).await;
}

/// Folds a watcher's events into the sink (the loop of [`run`], on any event stream, so a test
/// can feed it events and a dynamic kind can feed it its own watcher).
pub(super) async fn pump<K, T, S>(
    mut stream: S,
    convert: impl Fn(&K) -> Converted<T>,
    target: Target,
    sink: WatchSink<T>,
) where
    S: futures::Stream<Item = Result<Event<K>, watcher::Error>> + Unpin,
    T: Clone + Send + Sync + 'static,
{
    let mut reducer = Reducer::new();
    let mut delivered = false;
    while let Some(item) = stream.next().await {
        match item {
            Ok(event) => match reducer.apply(event, &convert) {
                Step::Quiet => {}
                Step::Dropped => sink.dropped(),
                Step::Rows(rows) => {
                    delivered = true;
                    sink.rows(rows, ResultScope::Complete);
                }
                Step::Bad(error) => {
                    delivered = true;
                    sink.failed(row_failure(&target, &error));
                }
            },
            Err(error) => {
                let (call, permanent) = watch_error(error);
                if permanent || !delivered {
                    sink.failed(call.to_query_error(&target));
                    if permanent {
                        return;
                    }
                } else {
                    sink.dropped();
                }
            }
        }
    }
    sink.dropped();
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_kube::kube::core::Status;

    /// provenance: derived from kube-runtime 4.2.1 `watcher::Event` docs (`Init` starts a list,
    /// `InitApply` carries its objects, `InitDone` ends it; `Apply` and `Delete` follow) and rules A1,
    /// A2, A7. The stand-in object is `(namespace, name, value)`.
    type Obj = (&'static str, &'static str, i64);

    fn convert(o: &Obj) -> Converted<i64> {
        let key = (o.0.to_owned(), o.1.to_owned());
        if o.2 < 0 {
            let error = RowError {
                kind: "Thing",
                name: format!("{}/{}", o.0, o.1),
                problem: "negative".to_owned(),
            };
            return (key, Err(error));
        }
        (key, Ok(o.2))
    }

    fn apply(r: &mut Reducer<i64>, e: Event<Obj>) -> Step<i64> {
        r.apply(e, convert)
    }

    #[test]
    fn a_list_is_shown_only_when_it_is_complete_and_in_key_order() {
        let mut r = Reducer::new();
        assert_eq!(apply(&mut r, Event::Init), Step::Dropped);
        assert_eq!(apply(&mut r, Event::InitApply(("b", "x", 2))), Step::Quiet);
        assert_eq!(apply(&mut r, Event::InitApply(("a", "z", 1))), Step::Quiet);
        assert_eq!(apply(&mut r, Event::InitApply(("a", "y", 0))), Step::Quiet);
        assert_eq!(apply(&mut r, Event::InitDone), Step::Rows(vec![0, 1, 2]));
    }

    #[test]
    fn apply_and_delete_change_one_object_and_a_same_name_in_another_namespace_is_distinct() {
        let mut r = Reducer::new();
        apply(&mut r, Event::Init);
        apply(&mut r, Event::InitApply(("a", "db", 1)));
        apply(&mut r, Event::InitApply(("b", "db", 2)));
        apply(&mut r, Event::InitDone);
        assert_eq!(
            apply(&mut r, Event::Apply(("a", "db", 5))),
            Step::Rows(vec![5, 2])
        );
        assert_eq!(
            apply(&mut r, Event::Delete(("a", "db", 5))),
            Step::Rows(vec![2])
        );
    }

    #[test]
    fn a_relist_keeps_the_old_rows_until_it_finishes_and_drops_objects_that_vanished() {
        let mut r = Reducer::new();
        apply(&mut r, Event::Init);
        apply(&mut r, Event::InitApply(("a", "one", 1)));
        apply(&mut r, Event::InitApply(("a", "two", 2)));
        apply(&mut r, Event::InitDone);
        assert_eq!(apply(&mut r, Event::Init), Step::Dropped);
        apply(&mut r, Event::InitApply(("a", "two", 3)));
        assert_eq!(apply(&mut r, Event::InitDone), Step::Rows(vec![3]));
    }

    #[test]
    fn one_unconvertible_object_fails_the_whole_list_until_it_is_fixed() {
        let mut r = Reducer::new();
        apply(&mut r, Event::Init);
        apply(&mut r, Event::InitApply(("a", "ok", 1)));
        apply(&mut r, Event::InitApply(("a", "bad", -1)));
        let Step::Bad(error) = apply(&mut r, Event::InitDone) else {
            panic!("expected a failure");
        };
        assert_eq!(error.name, "a/bad");
        assert_eq!(
            apply(&mut r, Event::Apply(("a", "bad", 4))),
            Step::Rows(vec![4, 1])
        );
    }

    fn api_error(code: u16) -> kube::Error {
        kube::Error::Api(Box::new(
            Status::failure("denied", "Forbidden").with_code(code),
        ))
    }

    #[test]
    fn only_a_403_ends_the_watch() {
        // provenance: derived from upstream `watch.rs` `is_permanent_watch_error` (only an RBAC
        // denial is stable; 401 refreshes credentials) and the Kubernetes API conventions
        // (403 Forbidden is RBAC).
        let (call, permanent) = watch_error(watcher::Error::InitialListFailed(api_error(403)));
        assert!(permanent);
        assert_eq!(call.status_code(), Some(403));
        let (_, permanent) = watch_error(watcher::Error::WatchFailed(api_error(401)));
        assert!(!permanent);
        let (_, permanent) = watch_error(watcher::Error::WatchError(Box::new(
            Status::failure("too old resource version", "Expired").with_code(410),
        )));
        assert!(!permanent);
        let (_, permanent) = watch_error(watcher::Error::NoResourceVersion);
        assert!(!permanent);
        let (_, permanent) = watch_error(watcher::Error::WatchError(Box::new(
            Status::failure("no", "Forbidden").with_code(403),
        )));
        assert!(permanent);
    }
}
