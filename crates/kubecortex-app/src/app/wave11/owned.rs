//! Wave 30: what the application page's Tree and Changes read beyond the Application: the
//! objects its declared resources own (`ReplicaSets`, Jobs, Pods) and the events, all in its
//! destination namespace only. The page asks for them every frame it shows Tree or Changes
//! (`OpsRequest::Owned`); a frame without the ask closes them (rule D4), and a new namespace
//! opens new ones.

use super::super::wave4::Opened;
use crate::screens::ops::{Listing, OwnedFeed};
use kubecortex_api::{Api, MappedWatch, Watch};
use kubecortex_core::{
    ContextId, CustomObject, EventRow, NamespaceScope, OwnedKind, OwnedObject, QueryResult,
};
use std::sync::Arc;
use std::time::SystemTime;

type Latest<T> = Option<Arc<QueryResult<Vec<T>>>>;

/// The open reads, for one namespace.
#[derive(Default)]
pub(super) struct Owned {
    namespace: Option<String>,
    kinds: Vec<(OwnedKind, Opened<MappedWatch<CustomObject, OwnedObject>>)>,
    events: Option<Opened<Watch<EventRow>>>,
    /// Whether the page asked since the last sync.
    asked: bool,
    latest_kinds: Vec<(OwnedKind, Latest<OwnedObject>, SystemTime)>,
    latest_events: Latest<EventRow>,
}

impl Owned {
    /// Opens the reads for `namespace` unless they are open; marks them asked for.
    pub(super) fn want(
        &mut self,
        api: &Api,
        context: &ContextId,
        namespace: &str,
        now: SystemTime,
    ) {
        self.asked = true;
        if self.namespace.as_deref() == Some(namespace) {
            return;
        }
        let scope = NamespaceScope::One(namespace.to_owned());
        let open = |watch| Opened {
            watch,
            scope: scope.clone(),
            started: now,
        };
        self.kinds = OwnedKind::ALL
            .iter()
            .map(|kind| (*kind, open(api.watch_owned(context, *kind, namespace))))
            .collect();
        self.events = Some(Opened {
            watch: api.watch_events(context, scope.clone(), None),
            scope: scope.clone(),
            started: now,
        });
        self.namespace = Some(namespace.to_owned());
    }

    /// Drops everything (a refresh, a context switch, leaving the screen).
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Once a frame: closes the reads nobody asked for since the last sync and takes the latest
    /// answers of the rest.
    pub(super) fn sync(&mut self) {
        if !self.asked {
            *self = Self::default();
            return;
        }
        self.asked = false;
        self.latest_kinds = self
            .kinds
            .iter()
            .map(|(kind, o)| (*kind, o.watch.latest(), o.started))
            .collect();
        self.latest_events = self.events.as_ref().and_then(|o| o.watch.latest());
    }

    /// The reads as the page sees them.
    pub(super) fn feed(&self) -> Option<OwnedFeed<'_>> {
        let namespace = self.namespace.as_deref()?;
        Some(OwnedFeed {
            namespace,
            kinds: self
                .latest_kinds
                .iter()
                .map(|(kind, latest, started)| {
                    (
                        *kind,
                        Listing {
                            result: latest.as_deref(),
                            started: Some(*started),
                            reading_again: None,
                        },
                    )
                })
                .collect(),
            events: Listing {
                result: self.latest_events.as_deref(),
                started: self.events.as_ref().map(|o| o.started),
                reading_again: None,
            },
        })
    }
}
