//! One context's running session, and how long a context out of view keeps it (Wave 21 X5).
//!
//! A [`Session`] is the context's own lists (namespaces, pods, deployments, nodes, events), what
//! is worked out from them and the namespace scope they were started for. Leaving a context parks
//! its session, whole: while it is parked nothing on screen reads it but the switcher's health words. It keeps
//! watching for [`PAUSE_AFTER`]; then it is dropped, which cancels its watches (rule D4): the
//! context is paused. Showing a context takes its session back, or starts a new one when it has
//! none (it was paused, or never opened). A context with no open tab keeps no session.
//!
//! What a single screen reads (the Wave 4, 6 and 11 watches and snapshots, a pod's detail, a
//! revealed value) is never parked: it ends when its screen is left, as it does between two tabs
//! of one context, and is read again on the way back.

use super::problems::ProblemsCache;
use super::rereading::Rereading;
use super::{Running, wave4, wave6, wave11};
use crate::shell::{RailStatus, rail_status};
use kubecortex_api::Watch;
use kubecortex_core::{
    ContextId, DeploymentRow, EventRow, NamespaceRow, NamespaceScope, NodeRow, PodRow,
};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime};

/// How long a context not viewed keeps its watches (the mock's "paused: not viewed for 10 min").
pub(super) const PAUSE_AFTER: Duration = Duration::from_mins(10);

/// The lists of one context.
pub(super) struct Session {
    scope: NamespaceScope,
    pub(super) namespaces: Option<Watch<NamespaceRow>>,
    namespaces_started: Option<SystemTime>,
    pub(super) pods: Option<Watch<PodRow>>,
    pub(super) pods_started: Option<SystemTime>,
    deployments: Option<Watch<DeploymentRow>>,
    deployments_started: Option<SystemTime>,
    nodes: Option<Watch<NodeRow>>,
    nodes_started: Option<SystemTime>,
    events: Option<Watch<EventRow>>,
    events_started: Option<SystemTime>,
    problems: Option<ProblemsCache>,
    rereading: Rereading,
}

/// A session of a context that is not on show, and when it left.
pub(super) struct Parked {
    pub(super) session: Session,
    pub(super) left_at: SystemTime,
}

impl Parked {
    /// When the session is dropped.
    pub(super) fn pauses_at(&self) -> SystemTime {
        self.left_at + PAUSE_AFTER
    }
}

impl Running {
    /// Takes the open context's session out of the app, leaving it with none. What its screens
    /// were reading ends here.
    fn take_session(&mut self) -> Session {
        self.w4 = wave4::Wave4::default();
        self.w6 = wave6::Wave6::default();
        self.w11 = wave11::Wave11::default();
        Session {
            scope: std::mem::replace(&mut self.scope, NamespaceScope::All),
            namespaces: self.namespaces.take(),
            namespaces_started: self.namespaces_started.take(),
            pods: self.pods.take(),
            pods_started: self.pods_started.take(),
            deployments: self.deployments.take(),
            deployments_started: self.deployments_started.take(),
            nodes: self.nodes.take(),
            nodes_started: self.nodes_started.take(),
            events: self.events.take(),
            events_started: self.events_started.take(),
            problems: self.problems.take(),
            rereading: std::mem::take(&mut self.rereading),
        }
    }

    /// Makes `session` the open context's.
    pub(super) fn put_session(&mut self, session: Session) {
        let Session {
            scope,
            namespaces,
            namespaces_started,
            pods,
            pods_started,
            deployments,
            deployments_started,
            nodes,
            nodes_started,
            events,
            events_started,
            problems,
            rereading,
        } = session;
        self.scope = scope;
        self.namespaces = namespaces;
        self.namespaces_started = namespaces_started;
        self.pods = pods;
        self.pods_started = pods_started;
        self.deployments = deployments;
        self.deployments_started = deployments_started;
        self.nodes = nodes;
        self.nodes_started = nodes_started;
        self.events = events;
        self.events_started = events_started;
        self.problems = problems;
        self.rereading = rereading;
    }

    /// Once a frame: keeps the rings of the parked contexts current, drops the sessions that have
    /// not been viewed for [`PAUSE_AFTER`] or whose context has no tab left, and tells the shell
    /// which contexts are still live. Asks for a frame when the next pause is due.
    pub(super) fn tick_sessions(&mut self, ctx: &egui::Context) {
        let now = self.clock.now();
        for (id, parked) in &self.parked {
            let latest = parked.session.namespaces.as_ref().and_then(Watch::latest);
            self.last_seen
                .insert(id.clone(), rail_status(latest.as_deref()));
        }
        let gone: Vec<ContextId> = self
            .parked
            .iter()
            .filter(|(id, parked)| now >= parked.pauses_at() || !self.shell.has_tabs_in(id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            if self.parked.remove(&id).is_some() {
                self.pause(&id, now);
            }
        }
        if let Some(next) = self.parked.values().map(Parked::pauses_at).min()
            && let Ok(wait) = next.duration_since(now)
        {
            ctx.request_repaint_after(wait);
        }
        let live: BTreeSet<ContextId> = self.parked.keys().cloned().collect();
        self.shell.set_background(live, self.paused_since.clone());
    }

    /// Records that the watches of `id` stopped at `at`: its ring is grey and says when it was
    /// last seen, never "live" (rule A2).
    fn pause(&mut self, id: &ContextId, at: SystemTime) {
        if let Some(seen) = self.last_seen.get_mut(id) {
            *seen = seen.paused_at(at, self.zone);
        } else {
            self.last_seen.insert(id.clone(), RailStatus::not_opened());
        }
        self.paused_since.insert(id.clone(), at);
    }

    /// Parks the open context's session, as it leaves view at `now`.
    pub(super) fn park_current(&mut self, now: SystemTime) {
        let Some(old) = self.current.clone() else {
            return;
        };
        self.remember_current_status();
        let session = self.take_session();
        self.parked.insert(
            old,
            Parked {
                session,
                left_at: now,
            },
        );
    }

    /// The context ids whose watches are parked, for tests.
    #[cfg(test)]
    pub(super) fn parked_ids(&self) -> Vec<ContextId> {
        self.parked.keys().cloned().collect()
    }
}

/// When the watches of each paused context stopped.
pub(super) type PausedSince = BTreeMap<ContextId, SystemTime>;
