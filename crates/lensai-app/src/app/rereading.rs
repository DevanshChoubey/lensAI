//! What a refresh keeps on screen (Wave 18, owner decision 8): `F5` and Reconnect replace the list
//! watches, which would leave every list with no answer and so, by the skeleton rule, nothing to
//! show. A view that has data keeps it: the last read is held here until the new watch answers,
//! and the freshness line says "Reading again" with the time the rows were read.

use crate::screens::Feed;
use lensai_api::Watch;
use lensai_core::{
    DeploymentRow, EventRow, Freshness, NamespaceRow, NodeRow, PodRow, Problem, QueryResult,
};
use std::sync::Arc;
use std::time::SystemTime;

type Latest<T> = Option<Arc<QueryResult<Vec<T>>>>;

/// The last read of one list: the result and when it was read.
pub(super) struct Stash<T>(Option<(Arc<QueryResult<Vec<T>>>, SystemTime)>);

impl<T> Default for Stash<T> {
    fn default() -> Self {
        Self(None)
    }
}

/// When a held result's rows were read: `now` for a live one, the time it carries otherwise.
/// `None` for a result with no rows to show (a failure, an unsupported answer).
pub(super) fn read_at<T>(result: &QueryResult<T>, now: SystemTime) -> Option<SystemTime> {
    match result {
        QueryResult::Value(snapshot) => Some(match snapshot.freshness {
            Freshness::Live => now,
            Freshness::Stale { since } => since,
            Freshness::Snapshot { at } => at,
        }),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}

impl<T> Stash<T> {
    /// Holds `latest` when it holds rows. A failure or an unsupported answer is not kept: a
    /// refresh after one of those has nothing to show, so it reads as a first read again. With
    /// no new answer (a second refresh before the first one answered) the rows held before stay.
    /// `now` is when the rows were last known to be current, if they were live.
    pub(super) fn hold(&mut self, latest: Latest<T>, now: SystemTime) {
        let Some(result) = latest else {
            return;
        };
        self.0 = read_at(&*result, now).map(|at| (result, at));
    }

    /// The result to show this frame and, when it is the kept one, when its rows were read. A
    /// new answer replaces the kept rows for good.
    pub(super) fn keep(&mut self, latest: Latest<T>) -> (Latest<T>, Option<SystemTime>) {
        if latest.is_some() {
            self.0 = None;
            return (latest, None);
        }
        match &self.0 {
            Some((result, at)) => (Some(Arc::clone(result)), Some(*at)),
            None => (None, None),
        }
    }

    /// The kept rows and when they were read, if any are kept.
    pub(super) fn kept(&self) -> Option<(Arc<QueryResult<Vec<T>>>, SystemTime)> {
        self.0
            .as_ref()
            .map(|(result, at)| (Arc::clone(result), *at))
    }

    /// When the kept rows were read, if any are kept.
    pub(super) fn at(&self) -> Option<SystemTime> {
        self.0.as_ref().map(|(_, at)| *at)
    }

    /// Forgets the kept rows: they belong to a context or scope that is gone.
    pub(super) fn clear(&mut self) {
        self.0 = None;
    }
}

/// The lists a refresh reads again.
#[derive(Default)]
pub(super) struct Rereading {
    pub(super) namespaces: Stash<NamespaceRow>,
    pub(super) problems: Stash<Problem>,
    pub(super) pods: Stash<PodRow>,
    pub(super) deployments: Stash<DeploymentRow>,
    pub(super) nodes: Stash<NodeRow>,
    pub(super) events: Stash<EventRow>,
}

impl Rereading {
    /// Forgets every kept list: the context changed, so none of the rows are this context's.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Forgets the lists the namespace scope restarts: their kept rows are of the old scope.
    pub(super) fn clear_scoped(&mut self) {
        self.problems.clear();
        self.pods.clear();
        self.deployments.clear();
        self.events.clear();
    }
}

impl super::Running {
    /// The latest result of each list watch, and for each of the four lists a refresh reads again,
    /// when the rows shown were read: those rows stay until the new answer arrives. The
    /// namespaces stay the same way ([`Started::namespaces_again`]).
    pub(super) fn kept_lists(&mut self) -> (super::Lists, [Option<SystemTime>; 4]) {
        let (namespaces, pods, deployments, nodes, events) = self.latest_lists();
        let (namespaces, _) = self.rereading.namespaces.keep(namespaces);
        let (pods, pods_again) = self.rereading.pods.keep(pods);
        let (deployments, deployments_again) = self.rereading.deployments.keep(deployments);
        let (nodes, nodes_again) = self.rereading.nodes.keep(nodes);
        let (events, events_again) = self.rereading.events.keep(events);
        (
            (namespaces, pods, deployments, nodes, events),
            [pods_again, deployments_again, nodes_again, events_again],
        )
    }
}

/// The four list feeds a frame hands the screens.
pub(super) struct ListFeeds<'a> {
    pub(super) pods: Feed<'a, PodRow>,
    pub(super) deployments: Feed<'a, DeploymentRow>,
    pub(super) nodes: Feed<'a, NodeRow>,
    pub(super) events: Feed<'a, EventRow>,
}

/// The list watches of a frame, borrowed field by field so the rest of the app stays free.
pub(super) struct ListWatches<'a> {
    pub(super) pods: (Option<&'a Watch<PodRow>>, Option<SystemTime>),
    pub(super) deployments: (Option<&'a Watch<DeploymentRow>>, Option<SystemTime>),
    pub(super) nodes: (Option<&'a Watch<NodeRow>>, Option<SystemTime>),
    pub(super) events: (Option<&'a Watch<EventRow>>, Option<SystemTime>),
}

/// The pods, deployments, nodes and events feeds over `lists`, with the time their rows were read
/// where a refresh keeps them.
pub(super) fn list_feeds<'a>(
    watches: &ListWatches<'a>,
    lists: &'a super::Lists,
    again: [Option<SystemTime>; 4],
) -> ListFeeds<'a> {
    let (_, pods, deployments, nodes, events) = lists;
    let [pods_again, deployments_again, nodes_again, events_again] = again;
    ListFeeds {
        pods: super::feed_of(
            watches.pods.0,
            pods.as_deref(),
            [watches.pods.1, pods_again],
        ),
        deployments: super::feed_of(
            watches.deployments.0,
            deployments.as_deref(),
            [watches.deployments.1, deployments_again],
        ),
        nodes: super::feed_of(
            watches.nodes.0,
            nodes.as_deref(),
            [watches.nodes.1, nodes_again],
        ),
        events: super::feed_of(
            watches.events.0,
            events.as_deref(),
            [watches.events.1, events_again],
        ),
    }
}
