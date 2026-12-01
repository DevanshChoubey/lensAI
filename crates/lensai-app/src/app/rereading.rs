//! What a refresh keeps on screen (Wave 18, owner decision 8): `F5` and Reconnect replace the list
//! watches, which would leave every list with no answer and so, by the skeleton rule, nothing to
//! show. A view that has data keeps it: the last read is held here until the new watch answers,
//! and the freshness line says "Reading again" with the time the rows were read.

use lensai_core::{Freshness, QueryResult};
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

impl<T> Stash<T> {
    /// Holds `latest` when it holds rows. A failure or an unsupported answer is not kept: a
    /// refresh after one of those has nothing to show, so it reads as a first read again.
    /// `now` is when the rows were last known to be current, if they were live.
    pub(super) fn of(latest: Latest<T>, now: SystemTime) -> Self {
        let kept = latest.and_then(|result| {
            let at = match &*result {
                QueryResult::Value(snapshot) => match snapshot.freshness {
                    Freshness::Live => now,
                    Freshness::Stale { since } => since,
                    Freshness::Snapshot { at } => at,
                },
                QueryResult::Unsupported { .. } | QueryResult::Error(_) => return None,
            };
            Some((result, at))
        });
        Self(kept)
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

    /// When the kept rows were read, if any are kept.
    pub(super) fn at(&self) -> Option<SystemTime> {
        self.0.as_ref().map(|(_, at)| *at)
    }
}

/// The lists a refresh reads again.
#[derive(Default)]
pub(super) struct Rereading {
    pub(super) pods: Stash<lensai_core::PodRow>,
    pub(super) deployments: Stash<lensai_core::DeploymentRow>,
    pub(super) nodes: Stash<lensai_core::NodeRow>,
    pub(super) events: Stash<lensai_core::EventRow>,
}
