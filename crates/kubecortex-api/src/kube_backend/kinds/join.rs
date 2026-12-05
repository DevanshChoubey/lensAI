//! A list whose cells need a second source (Services need `EndpointSlices`, Service accounts need
//! the role bindings). Each source is its own watch; the rows are rebuilt whenever one of them
//! changes (rules A1, A2).
//!
//! - A source that is still loading, or that failed (a 403 is the usual cause), makes the
//!   cells that depend on it `Unknown` with the reason, and the list `Partial` naming it. The
//!   list itself is never hidden because a helper source is missing.
//! - Rows are shown live only while every source is live: when any watch drops, the list turns
//!   stale until that watch delivers a full list again.

use crate::backend::WatchSink;
use crate::kube_backend::convert::RowError;
use crate::kube_backend::kube_error::CallError;
use crate::kube_backend::raw_watch::{Converted, Reducer, Step, watch_error};
use crate::kube_backend::watches::row_failure;
use futures::StreamExt;
use futures::stream::{self, BoxStream};
use kubecortex_core::{ResultScope, Target};
use kubecortex_kube::k8s_openapi::serde::de::DeserializeOwned;
use kubecortex_kube::kube::runtime::WatchStreamExt;
use kubecortex_kube::kube::runtime::watcher::{self, Config, Event};
use kubecortex_kube::kube::{Api, Resource};
use std::fmt::Debug;

/// One report of a source.
pub(super) enum Feed<T> {
    /// The watch dropped and is retrying: what was delivered is out of date.
    Dropped,
    /// The complete current list.
    Rows(Vec<T>),
    /// An object could not be converted exactly.
    Bad(RowError),
    /// The watch failed. `permanent` is a 403, which never heals by itself.
    Failed { error: CallError, permanent: bool },
}

struct FeedState<K, T> {
    stream: BoxStream<'static, Result<Event<K>, watcher::Error>>,
    reducer: Reducer<T>,
    convert: fn(&K) -> Converted<T>,
    delivered: bool,
    done: bool,
}

async fn next_feed<K, T: Clone>(mut st: FeedState<K, T>) -> Option<(Feed<T>, FeedState<K, T>)> {
    if st.done {
        return None;
    }
    loop {
        let item = st.stream.next().await?;
        let feed = match item {
            Ok(event) => match st.reducer.apply(event, st.convert) {
                Step::Quiet => continue,
                Step::Dropped => Feed::Dropped,
                Step::Rows(rows) => {
                    st.delivered = true;
                    Feed::Rows(rows)
                }
                Step::Bad(error) => {
                    st.delivered = true;
                    Feed::Bad(error)
                }
            },
            Err(error) => {
                let (call, permanent) = watch_error(error);
                if permanent {
                    st.done = true;
                    Feed::Failed {
                        error: call,
                        permanent,
                    }
                } else if st.delivered {
                    Feed::Dropped
                } else {
                    Feed::Failed {
                        error: call,
                        permanent,
                    }
                }
            }
        };
        return Some((feed, st));
    }
}

/// Watches `api` and reports its lists as [`Feed`]s, under the reporting rules of `raw_watch`.
pub(super) fn feed<K, T>(
    api: Api<K>,
    convert: fn(&K) -> Converted<T>,
) -> BoxStream<'static, Feed<T>>
where
    K: Resource<DynamicType = ()> + Clone + DeserializeOwned + Debug + Send + 'static,
    T: Clone + Send + Sync + 'static,
{
    let stream = watcher::watcher(api, Config::default())
        .default_backoff()
        .boxed();
    let state = FeedState {
        stream,
        reducer: Reducer::new(),
        convert,
        delivered: false,
        done: false,
    };
    stream::unfold(state, next_feed).boxed()
}

/// What a helper source has said so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Aux<A> {
    /// No list has arrived yet.
    Loading,
    /// The complete current list.
    Ready(Vec<A>),
    /// The source cannot be read; `reason` is the server's or the client's words.
    Unavailable(String),
}

/// A helper source and what to call it in a `Partial` scope.
pub(super) struct AuxSource<A> {
    pub(super) name: &'static str,
    pub(super) feed: BoxStream<'static, Feed<A>>,
}

enum Tagged<P, A> {
    Primary(Feed<P>),
    Aux(usize, Feed<A>),
}

struct Joined<P, A> {
    primary: Option<Vec<P>>,
    aux: Vec<Aux<A>>,
    stale: Vec<bool>,
}

/// The scope of a joined list: `Partial` naming each helper source that is unavailable.
pub(super) fn scope_of<A>(names: &[&'static str], aux: &[Aux<A>]) -> ResultScope {
    let mut missing: Vec<String> = names
        .iter()
        .zip(aux)
        .filter_map(|(name, state)| match state {
            Aux::Unavailable(reason) => Some(format!("{name}: {reason}")),
            Aux::Loading | Aux::Ready(_) => None,
        })
        .collect();
    missing.sort();
    if missing.is_empty() {
        ResultScope::Complete
    } else {
        ResultScope::Partial { missing }
    }
}

fn unavailable(error: &CallError, target: &Target) -> String {
    if error.status_code() == Some(403) {
        "forbidden by RBAC".to_owned()
    } else {
        error.to_query_error(target).message
    }
}

/// Runs the primary watch and its helpers until the primary ends or fails for good, or the
/// future is dropped (which drops every connection, rule D4). `build` makes every row from the
/// primary list and the helper states.
pub(super) async fn run_joined<P, A, T>(
    primary: BoxStream<'static, Feed<P>>,
    sources: Vec<AuxSource<A>>,
    build: impl Fn(&[P], &[Aux<A>]) -> Result<Vec<T>, RowError>,
    target: Target,
    sink: WatchSink<T>,
) where
    P: Send + 'static,
    A: Send + 'static,
    T: Clone + Send + Sync + 'static,
{
    let names: Vec<&'static str> = sources.iter().map(|s| s.name).collect();
    let mut streams = vec![primary.map(Tagged::Primary).boxed()];
    for (i, source) in sources.into_iter().enumerate() {
        streams.push(source.feed.map(move |f| Tagged::Aux(i, f)).boxed());
    }
    let mut state = Joined {
        primary: None,
        aux: names.iter().map(|_| Aux::Loading).collect(),
        stale: names.iter().map(|_| false).collect(),
    };
    let mut merged = stream::select_all(streams);
    while let Some(tagged) = merged.next().await {
        match tagged {
            Tagged::Primary(Feed::Rows(rows)) => state.primary = Some(rows),
            Tagged::Primary(Feed::Dropped) => {
                sink.dropped();
                continue;
            }
            Tagged::Primary(Feed::Bad(error)) => {
                sink.failed(row_failure(&target, &error));
                continue;
            }
            Tagged::Primary(Feed::Failed { error, permanent }) => {
                sink.failed(error.to_query_error(&target));
                if permanent {
                    return;
                }
                continue;
            }
            Tagged::Aux(i, feed) => {
                if !apply_aux(&mut state, i, feed, &target) {
                    sink.dropped();
                    continue;
                }
            }
        }
        report(&state, &names, &build, &target, &sink);
    }
    sink.dropped();
}

/// Records a helper's report. `false` when it means the list may be out of date (the helper
/// dropped); the helper is then waited for.
fn apply_aux<P, A>(state: &mut Joined<P, A>, i: usize, feed: Feed<A>, target: &Target) -> bool {
    let (Some(slot), Some(behind)) = (state.aux.get_mut(i), state.stale.get_mut(i)) else {
        return true;
    };
    match feed {
        Feed::Rows(rows) => {
            *slot = Aux::Ready(rows);
            *behind = false;
        }
        Feed::Dropped => {
            *behind = true;
            return false;
        }
        Feed::Bad(error) => {
            *slot = Aux::Unavailable(error.to_string());
            *behind = false;
        }
        Feed::Failed { error, .. } => {
            *slot = Aux::Unavailable(unavailable(&error, target));
            *behind = false;
        }
    }
    true
}

fn report<P, A, T: Clone>(
    state: &Joined<P, A>,
    names: &[&'static str],
    build: &impl Fn(&[P], &[Aux<A>]) -> Result<Vec<T>, RowError>,
    target: &Target,
    sink: &WatchSink<T>,
) {
    let Some(primary) = state.primary.as_ref() else {
        return;
    };
    if state.stale.iter().any(|s| *s) {
        sink.dropped();
        return;
    }
    match build(primary, &state.aux) {
        Ok(rows) => sink.rows(rows, scope_of(names, &state.aux)),
        Err(error) => sink.failed(row_failure(target, &error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scope_names_each_unavailable_helper_and_only_those() {
        // provenance: derived from rule A1 (a partial result says what is missing, sorted by A7):
        // one helper forbidden and one ready gives Partial naming only the forbidden one.
        let aux: Vec<Aux<u8>> = vec![
            Aux::Ready(vec![1]),
            Aux::Unavailable("forbidden by RBAC".to_owned()),
            Aux::Loading,
        ];
        let scope = scope_of(&["EndpointSlices", "RoleBindings", "Other"], &aux);
        assert_eq!(
            scope,
            ResultScope::Partial {
                missing: vec!["RoleBindings: forbidden by RBAC".to_owned()]
            }
        );
        let ok: Vec<Aux<u8>> = vec![Aux::Ready(vec![]), Aux::Loading];
        assert_eq!(scope_of(&["a", "b"], &ok), ResultScope::Complete);
    }
}
