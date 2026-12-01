//! The watches and reads of the Wave 4 screens, and when they open and close.
//!
//! One rule keeps them honest (rule D4): every frame, [`Running::sync_wave4`] compares what the
//! shown screen needs with what is open, drops what is not needed and opens what is missing.
//! Leaving a screen, switching context or changing the namespace scope therefore needs no hook of
//! its own: the next frame closes the old watch and opens the new one.
//!
//! - A generic list (`Screen::Kind`) watches its [`KindList`]; Overview watches its six extra
//!   lists and Secrets; Secrets watches Secrets; Custom resources watches the kind its screen
//!   asked for with `Request::WatchCustom`.
//! - Discovery is asked once when a context opens.
//! - Node metrics are polled every 15 seconds on the app clock while Overview or Nodes is shown.
//!   Nothing sleeps: the poll is due when the clock says so, and the frame is woken for it with
//!   `request_repaint_after`.
//! - A generic list's detail is one ticket, owned here because a screen's state is `Clone` and a
//!   ticket is not.

use super::Running;
use crate::screens::{DetailRead, Feed};
use crate::shell::Screen;
use egui::Context;
use lensai_api::{Api, KindSource, OverviewSources, Ticket, TicketPoll, Watch};
use lensai_core::{
    ApiGroupKinds, ContextId, CrdKind, CustomList, KindDetail, KindList, KindRow, NamespaceScope,
    NodeUsage, ObjectRef, Overview, QueryResult, SecretRow,
};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// How often node metrics are read while Overview or Nodes is shown.
pub(super) const METRICS_EVERY: Duration = Duration::from_secs(15);

/// The lists the Overview's objects-by-kind table needs beyond pods, deployments and nodes.
pub(super) const OVERVIEW_KINDS: [KindList; 6] = [
    KindList::StatefulSets,
    KindList::DaemonSets,
    KindList::Jobs,
    KindList::Services,
    KindList::Ingresses,
    KindList::ConfigMaps,
];

/// A watch with the scope it was opened with and when.
pub(super) struct Opened<W> {
    pub(super) watch: W,
    pub(super) scope: NamespaceScope,
    pub(super) started: SystemTime,
}

/// A one-shot read that the app polls each frame.
pub(super) struct Read<T> {
    pub(super) ticket: Option<Ticket<T>>,
    pub(super) result: Option<T>,
}

impl<T> Default for Read<T> {
    fn default() -> Self {
        Self {
            ticket: None,
            result: None,
        }
    }
}

impl<T> Read<T> {
    /// Takes the answer when it has arrived. `true` when the ticket was lost.
    pub(super) fn poll(&mut self) -> bool {
        let Some(ticket) = &mut self.ticket else {
            return false;
        };
        match ticket.poll() {
            TicketPoll::Pending => false,
            TicketPoll::Ready(value) => {
                self.ticket = None;
                self.result = Some(value);
                false
            }
            TicketPoll::Lost => {
                self.ticket = None;
                true
            }
        }
    }
}

/// The metrics poll: the latest answer, and when the next read is due.
#[derive(Default)]
struct Metrics {
    read: Read<QueryResult<Vec<NodeUsage>>>,
    next: Option<SystemTime>,
    /// How many reads were started, and how many answered: the Overview is worked out again when
    /// either moves.
    stamp: u64,
}

/// The open detail of a generic list's row, and the ticket still reading it.
struct Detail {
    read: DetailRead,
    ticket: Option<Ticket<QueryResult<KindDetail>>>,
}

/// What the Overview was worked out from, so it is worked out again only when that changes.
type OverviewKey = (u64, u64, bool, u64);

/// Everything the Wave 4 screens read, and the tickets and watches behind it.
#[derive(Default)]
pub(super) struct Wave4 {
    kinds: Vec<(KindList, Opened<Watch<KindRow>>)>,
    secrets: Option<Opened<Watch<SecretRow>>>,
    custom: Option<(CrdKind, Opened<Watch<CustomList>>)>,
    /// The kind the Custom resources screen asked for; opened only while that screen is shown.
    wanted_custom: Option<CrdKind>,
    discovery: Read<QueryResult<Vec<ApiGroupKinds>>>,
    metrics: Metrics,
    version: Read<QueryResult<String>>,
    version_asked: bool,
    overview: Option<(OverviewKey, Option<QueryResult<Overview>>)>,
    detail: Option<Detail>,
}

/// The latest results of the open watches, held for the frame so the feeds can borrow them.
pub(super) struct Latest {
    kind: Option<(KindList, Arc<QueryResult<Vec<KindRow>>>)>,
    secrets: Option<Arc<QueryResult<Vec<SecretRow>>>>,
    custom: Option<Arc<QueryResult<Vec<CustomList>>>>,
}

/// The Wave 4 fields of `Feeds`.
pub(super) struct Wave4Feeds<'a> {
    pub(super) kind: Option<(KindList, Feed<'a, KindRow>)>,
    pub(super) kind_detail: Option<&'a DetailRead>,
    pub(super) secrets: Option<Feed<'a, SecretRow>>,
    pub(super) custom: Option<(&'a CrdKind, Feed<'a, CustomList>)>,
    pub(super) discovery: Option<&'a QueryResult<Vec<ApiGroupKinds>>>,
    pub(super) metrics: Option<&'a QueryResult<Vec<NodeUsage>>>,
    pub(super) overview: Option<&'a QueryResult<Overview>>,
}

/// What a sync needs to know about the frame.
struct Env<'a> {
    api: &'a Api,
    egui: &'a Context,
    context: &'a ContextId,
    scope: &'a NamespaceScope,
    now: SystemTime,
}

impl Env<'_> {
    /// The scope a list's watch is opened with: cluster-scoped kinds ignore the namespace.
    fn scope_of(&self, namespaced: bool) -> NamespaceScope {
        if namespaced {
            self.scope.clone()
        } else {
            NamespaceScope::All
        }
    }
}

/// The lists the shown screen watches.
fn wanted_kinds(screen: Screen) -> Vec<KindList> {
    match screen {
        Screen::Kind(list) => vec![list],
        Screen::Overview => OVERVIEW_KINDS.to_vec(),
        Screen::Pods
        | Screen::Namespaces
        | Screen::Deployments
        | Screen::Nodes
        | Screen::Events
        | Screen::Problems
        | Screen::Secrets
        | Screen::CustomResources
        | Screen::PortForwards
        | Screen::Terminals
        | Screen::Helm
        | Screen::Topology
        | Screen::Ops(_)
        | Screen::NotBuilt => Vec::new(),
    }
}

/// Whether the shown screen reads node metrics.
fn wants_metrics(screen: Screen) -> bool {
    matches!(screen, Screen::Overview | Screen::Nodes)
}

impl Wave4 {
    /// A fresh state for a context that was just opened: discovery is asked once.
    pub(super) fn opened(api: &Api, context: &ContextId) -> Self {
        let mut state = Self::default();
        state.discovery.ticket = Some(api.discover(context));
        state
    }

    /// Reads the detail of `target`; asking again for the object being read does nothing.
    /// `true` when a read was started.
    pub(super) fn read_detail(&mut self, api: &Api, target: ObjectRef) -> bool {
        if self
            .detail
            .as_ref()
            .is_some_and(|d| d.read.target == target)
        {
            return false;
        }
        let ticket = api.get_kind_detail(&target);
        self.detail = Some(Detail {
            read: DetailRead {
                target,
                result: None,
                lost: false,
            },
            ticket: Some(ticket),
        });
        true
    }

    /// Drops the open detail read. `true` when there was one.
    pub(super) fn drop_detail(&mut self) -> bool {
        self.detail.take().is_some()
    }

    /// Asks for the instances of `crd` (or none) while Custom resources is shown. `true` when
    /// that changes what was asked.
    pub(super) fn want_custom(&mut self, crd: Option<CrdKind>) -> bool {
        if self.wanted_custom == crd {
            return false;
        }
        self.wanted_custom = crd;
        true
    }

    /// The latest result of the watch the shown screen draws.
    pub(super) fn latest(&self, screen: Screen) -> Latest {
        let kind = match screen {
            Screen::Kind(list) => self
                .kinds
                .iter()
                .find(|(of, _)| *of == list)
                .and_then(|(of, o)| Some((*of, o.watch.latest()?))),
            Screen::Pods
            | Screen::Namespaces
            | Screen::Deployments
            | Screen::Nodes
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::Secrets
            | Screen::CustomResources
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::Helm
            | Screen::Topology
            | Screen::Ops(_)
            | Screen::NotBuilt => None,
        };
        Latest {
            kind,
            secrets: self.secrets.as_ref().and_then(|o| o.watch.latest()),
            custom: self.custom.as_ref().and_then(|(_, o)| o.watch.latest()),
        }
    }

    /// The feeds of this frame.
    pub(super) fn feeds<'a>(&'a self, screen: Screen, latest: &'a Latest) -> Wave4Feeds<'a> {
        let kind = match screen {
            Screen::Kind(list) => self
                .kinds
                .iter()
                .find(|(of, _)| *of == list)
                .map(|(of, o)| {
                    let result = latest.kind.as_ref().map(|(_, r)| &**r);
                    (*of, feed(&o.watch, result, o.started))
                }),
            Screen::Pods
            | Screen::Namespaces
            | Screen::Deployments
            | Screen::Nodes
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::Secrets
            | Screen::CustomResources
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::Helm
            | Screen::Topology
            | Screen::Ops(_)
            | Screen::NotBuilt => None,
        };
        Wave4Feeds {
            kind,
            kind_detail: self.detail.as_ref().map(|d| &d.read),
            secrets: self
                .secrets
                .as_ref()
                .map(|o| feed(&o.watch, latest.secrets.as_deref(), o.started)),
            custom: self
                .custom
                .as_ref()
                .map(|(crd, o)| (crd, feed(&o.watch, latest.custom.as_deref(), o.started))),
            discovery: self.discovery.result.as_ref(),
            metrics: self.metrics.read.result.as_ref(),
            overview: self.overview.as_ref().and_then(|(_, r)| r.as_ref()),
        }
    }

    fn sync_kinds(&mut self, env: &Env<'_>, screen: Screen) {
        let wanted = wanted_kinds(screen);
        self.kinds.retain(|(list, o)| {
            wanted.contains(list) && o.scope == env.scope_of(list.is_namespaced())
        });
        for list in wanted {
            if self.kinds.iter().any(|(of, _)| *of == list) {
                continue;
            }
            let scope = env.scope_of(list.is_namespaced());
            let watch = env.api.watch_kind(env.context, list, scope.clone());
            let opened = Opened {
                watch,
                scope,
                started: env.now,
            };
            self.kinds.push((list, opened));
        }
    }

    fn sync_secrets(&mut self, env: &Env<'_>, screen: Screen) {
        let wanted = matches!(screen, Screen::Secrets | Screen::Overview);
        if !wanted || self.secrets.as_ref().is_some_and(|o| o.scope != *env.scope) {
            self.secrets = None;
        }
        if wanted && self.secrets.is_none() {
            self.secrets = Some(Opened {
                watch: env.api.watch_secrets(env.context, env.scope.clone()),
                scope: env.scope.clone(),
                started: env.now,
            });
        }
    }

    fn sync_custom(&mut self, env: &Env<'_>, screen: Screen) {
        let wanted = match screen {
            Screen::CustomResources => self.wanted_custom.clone(),
            Screen::Pods
            | Screen::Namespaces
            | Screen::Deployments
            | Screen::Nodes
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::Kind(_)
            | Screen::Secrets
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::Helm
            | Screen::Topology
            | Screen::Ops(_)
            | Screen::NotBuilt => None,
        };
        let keep = match (&self.custom, &wanted) {
            (Some((open, o)), Some(crd)) => open == crd && o.scope == env.scope_of(crd.namespaced),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        };
        if keep {
            return;
        }
        self.custom = wanted.map(|crd| {
            let scope = env.scope_of(crd.namespaced);
            let watch = env
                .api
                .watch_custom(env.context, crd.clone(), scope.clone());
            let opened = Opened {
                watch,
                scope,
                started: env.now,
            };
            (crd, opened)
        });
    }

    fn sync_metrics(&mut self, env: &Env<'_>, screen: Screen) {
        if !wants_metrics(screen) {
            self.metrics = Metrics::default();
            return;
        }
        let was_reading = self.metrics.read.ticket.is_some();
        self.metrics.read.poll();
        if was_reading && self.metrics.read.ticket.is_none() {
            // An answer (or a lost ticket) arrived: the Overview is worked out again.
            self.metrics.stamp = self.metrics.stamp.saturating_add(1);
        }
        let due = self.metrics.next.is_none_or(|next| env.now >= next);
        if self.metrics.read.ticket.is_none() && due {
            self.metrics.read.ticket = Some(env.api.node_metrics(env.context));
            self.metrics.next = Some(env.now + METRICS_EVERY);
            self.metrics.stamp = self.metrics.stamp.saturating_add(1);
        }
        if let Some(next) = self.metrics.next {
            let wait = next.duration_since(env.now).unwrap_or_default();
            env.egui
                .request_repaint_after(wait.max(Duration::from_millis(100)));
        }
    }

    fn sync_version(&mut self, env: &Env<'_>, screen: Screen) {
        if !matches!(screen, Screen::Overview) {
            self.version = Read::default();
            self.version_asked = false;
            return;
        }
        if !self.version_asked {
            self.version.ticket = Some(env.api.server_version(env.context));
            self.version_asked = true;
        }
        self.version.poll();
    }

    fn poll_reads(&mut self, screen: Screen) {
        self.discovery.poll();
        if !matches!(screen, Screen::Kind(_)) {
            self.detail = None;
        }
        if let Some(detail) = &mut self.detail
            && let Some(ticket) = &mut detail.ticket
        {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(value) => {
                    detail.read.result = Some(value);
                    detail.ticket = None;
                }
                TicketPoll::Lost => {
                    detail.read.lost = true;
                    detail.ticket = None;
                }
            }
        }
    }
}

fn feed<'a, T>(
    watch: &'a Watch<T>,
    result: Option<&'a QueryResult<Vec<T>>>,
    started: SystemTime,
) -> Feed<'a, T> {
    Feed {
        watch: Some(watch),
        result,
        started: Some(started),
        reading_again: None,
    }
}

impl Running {
    /// Opens and drops the Wave 4 watches and reads to match the shown screen, the scope and the
    /// open context, and polls their tickets. Called at the start of every frame.
    pub(super) fn sync_wave4(&mut self, egui: &Context) {
        let Some(context) = self.current.clone() else {
            self.w4 = Wave4::default();
            return;
        };
        let screen = self.shell.current().screen();
        let env = Env {
            api: &self.api,
            egui,
            context: &context,
            scope: &self.scope,
            now: self.clock.now(),
        };
        let w4 = &mut self.w4;
        w4.sync_kinds(&env, screen);
        w4.sync_secrets(&env, screen);
        w4.sync_custom(&env, screen);
        w4.sync_metrics(&env, screen);
        w4.sync_version(&env, screen);
        w4.poll_reads(screen);
        self.refresh_overview(&context, screen);
    }

    /// Works out the Overview again when a watch, the metrics or the version changed, or time
    /// moved on by 5 seconds (ages and freshness change by waiting).
    fn refresh_overview(&mut self, context: &ContextId, screen: Screen) {
        if !matches!(screen, Screen::Overview) {
            self.w4.overview = None;
            return;
        }
        let kinds: Vec<KindSource<'_>> = self
            .w4
            .kinds
            .iter()
            .map(|(list, o)| KindSource {
                list: *list,
                watch: &o.watch,
                scope: &o.scope,
            })
            .collect();
        let sources = OverviewSources {
            pods: self.pods.as_ref().map(|w| (w, &self.scope)),
            deployments: self.deployments.as_ref().map(|w| (w, &self.scope)),
            nodes: self.nodes.as_ref(),
            events: self.events.as_ref(),
            kinds: &kinds,
            secrets: self.w4.secrets.as_ref().map(|o| (&o.watch, &o.scope)),
            metrics: self.w4.metrics.read.result.as_ref(),
            version: self.w4.version.result.as_ref(),
        };
        let seconds = self
            .clock
            .now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() / 5);
        let key = (
            sources.generation(),
            self.w4.metrics.stamp,
            self.w4.version.result.is_some(),
            seconds,
        );
        if self.w4.overview.as_ref().map(|(k, _)| *k) == Some(key) {
            return;
        }
        let result = self.api.overview(context, &sources);
        drop(kinds);
        self.w4.overview = Some((key, result));
    }
}
