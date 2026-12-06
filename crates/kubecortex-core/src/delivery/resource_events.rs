//! Wave 30: the recent events of one declared resource and of what it owns, for the Changes tab
//! (`w29ChangesTab` in `design/mock/index.html`: "The last 5 events for the resource and what it
//! owns", then "more"). Events are matched by their `involvedObject` kind and name in the
//! resource's namespace; the walk ([`super::owned_tree`]) says what the resource owns.

use super::owned::OwnedTree;
use crate::events::EventRow;
use std::cmp::{Ordering, Reverse};

/// How many events a resource's row shows before "more" (the mock's `slice(0,5)`).
pub const RESOURCE_EVENTS: usize = 5;

/// The events of one resource: the newest first, at most [`RESOURCE_EVENTS`], and how many more
/// there are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceEvents {
    /// The newest events.
    pub shown: Vec<EventRow>,
    /// How many older ones are left out.
    pub more: usize,
}

/// The events about `kind`/`name` in `namespace`, and about every object `owned` walked under it
/// (its `root` is `Kind/namespace/name`). Newest first by when they last happened, then first
/// happened; events with no time go last; ties fall back to the object, reason and message so the
/// order never depends on the read's (rule A7).
pub fn resource_events(
    events: &[EventRow],
    (kind, namespace, name): (&str, &str, &str),
    owned: Option<&OwnedTree>,
) -> ResourceEvents {
    let root = format!("{kind}/{namespace}/{name}");
    let mut objects: Vec<(String, String)> = vec![(kind.to_owned(), name.to_owned())];
    if let Some(tree) = owned.filter(|t| t.namespace == namespace) {
        objects.extend(
            tree.nodes
                .iter()
                .filter(|n| n.root == root)
                .map(|n| (n.kind.kind_name().to_owned(), n.name.clone())),
        );
    }
    let mut mine: Vec<&EventRow> = events
        .iter()
        .filter(|e| e.namespace == namespace && objects.contains(&e.involved))
        .collect();
    mine.sort_by(|a, b| newest_first(a, b));
    let more = mine.len().saturating_sub(RESOURCE_EVENTS);
    ResourceEvents {
        shown: mine.into_iter().take(RESOURCE_EVENTS).cloned().collect(),
        more,
    }
}

fn newest_first(a: &EventRow, b: &EventRow) -> Ordering {
    let when = |e: &EventRow| e.last_seen.or(e.first_seen);
    match (when(a), when(b)) {
        (Some(x), Some(y)) => Reverse(x).cmp(&Reverse(y)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
    .then_with(|| a.involved.cmp(&b.involved))
    .then_with(|| a.reason.cmp(&b.reason))
    .then_with(|| a.message.cmp(&b.message))
}
