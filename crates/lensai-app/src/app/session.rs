//! One context's running session, and how long a context out of view keeps it (Wave 21 X5).
//!
//! Everything [`Running::open_context`] used to drop when it left a context is one [`Session`]: the
//! lists' watches, what a refresh keeps on screen, the Wave 4, 6 and 11 screens' reads and the
//! namespace scope the watches were started for. Leaving a context now parks its session. A
//! parked session keeps watching for [`PAUSE_AFTER`]; then it is dropped, which cancels its
//! watches (rule D4): the context is paused. Showing a context takes its session back, or starts
//! a new one when it has none (it was paused, or never opened). A context with no open tab keeps
//! no session.
//!
//! Revealed secret values never wait in a parked session: leaving drops them.

use super::problems::ProblemsCache;
use super::rereading::Rereading;
use super::{Running, wave4, wave6, wave11};
use crate::shell::{RailStatus, rail_status};
use lensai_api::Watch;
use lensai_core::{
    ContextId, DeploymentRow, EventRow, NamespaceRow, NamespaceScope, NodeRow, PodRow,
};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime};

/// How long a context not viewed keeps its watches (the mock's "paused: not viewed for 10 min").
pub(super) const PAUSE_AFTER: Duration = Duration::from_secs(10 * 60);

/// The state that belongs to the open context and nothing else.
#[derive(Default)]
pub(super) struct Session {
    pub(super) scope: Option<NamespaceScope>,
    pub(super) namespaces: Option<Watch<NamespaceRow>>,
    pub(super) namespaces_started: Option<SystemTime>,
    pub(super) pods: Option<Watch<PodRow>>,
    pub(super) pods_started: Option<SystemTime>,
    pub(super) deployments: Option<Watch<DeploymentRow>>,
    pub(super) deployments_started: Option<SystemTime>,
    pub(super) nodes: Option<Watch<NodeRow>>,
    pub(super) nodes_started: Option<SystemTime>,
    pub(super) events: Option<Watch<EventRow>>,
    pub(super) events_started: Option<SystemTime>,
    pub(super) problems: Option<ProblemsCache>,
    pub(super) rereading: Rereading,
    pub(super) w4: wave4::Wave4,
    pub(super) w6: wave6::Wave6,
    pub(super) w11: wave11::Wave11,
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
    /// Takes the open context's session out of the app, leaving it with none.
    pub(super) fn take_session(&mut self) -> Session {
        let mut w6 = std::mem::take(&mut self.w6);
        // A revealed value is hidden when its context is left, not kept for a return.
        w6.values = super::helm_values::HelmValues::default();
        Session {
            scope: Some(std::mem::replace(&mut self.scope, NamespaceScope::All)),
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
            w4: std::mem::take(&mut self.w4),
            w6,
            w11: std::mem::take(&mut self.w11),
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
            w4,
            w6,
            w11,
        } = session;
        self.scope = scope.unwrap_or(NamespaceScope::All);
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
        self.w4 = w4;
        self.w6 = w6;
        self.w11 = w11;
    }

    /// Once a frame: keeps the rings of the parked contexts current, drops the sessions that have
    /// not been viewed for [`PAUSE_AFTER`] or whose context has no tab left, and tells the shell
    /// which contexts are still live. Asks for a frame when the next pause is due.
    pub(super) fn tick_sessions(&mut self, ctx: &egui::Context) {
        let now = self.clock.now();
        for (id, parked) in &self.parked {
            let latest = parked.session.namespaces.as_ref().and_then(Watch::latest);
            self.last_seen.insert(id.clone(), rail_status(latest.as_deref()));
        }
        let gone: Vec<ContextId> = self
            .parked
            .iter()
            .filter(|(id, parked)| {
                // A clock that went back leaves the session alone: it is not shown as paused on a
                // guess.
                let due = now >= parked.pauses_at();
                due || !self.shell.has_tabs_in(id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            if let Some(parked) = self.parked.remove(&id) {
                let paused_at = parked.pauses_at().min(now);
                self.pause(&id, paused_at);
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

    /// Records that `id` was paused at `at`: its ring keeps its colour but says when it was last
    /// seen, never "live".
    fn pause(&mut self, id: &ContextId, at: SystemTime) {
        let seen = self
            .last_seen
            .get(id)
            .cloned()
            .unwrap_or_else(RailStatus::not_opened);
        self.last_seen.insert(id.clone(), seen.left_at(at, self.zone));
        self.paused_since.insert(id.clone(), at);
    }

    /// Parks the open context's session, as it leaves view at `now`.
    pub(super) fn park_current(&mut self, now: SystemTime) {
        let Some(old) = self.current.clone() else {
            return;
        };
        self.remember_current_status();
        let session = self.take_session();
        self.paused_since.remove(&old);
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

/// What the app remembers of when each context was paused.
pub(super) type PausedSince = BTreeMap<ContextId, SystemTime>;
