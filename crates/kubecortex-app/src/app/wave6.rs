//! What the Wave 6 screens read: the Helm releases read and the topology watch, and when they
//! open and close, plus the holder of a revealed values text.
//!
//! The same rule as [`super::wave4`] keeps them honest (rule D4): every frame
//! [`Running::sync_wave6`] compares what the shown screen needs with what is open. Leaving a
//! screen, switching context or changing the namespace scope closes the old read or watch and
//! opens the new one. A context switch also drops the whole state (`open_context`).
//!
//! - Helm releases: Helm storage has no watch, so the list is one ticket, read when the screen
//!   opens, again every 30 seconds on the app clock and when the scope changes. The latest
//!   answer stays on screen while the next read runs. F5 and a Refresh button are the screen
//!   task's (they call [`Wave6::refresh`]).
//! - Topology: the merged inputs watch of `Api::watch_topology`; the graph is worked out again
//!   (by `kubecortex_api::topology_view`) when the watch's generation or the scope changes.

use super::Running;
use super::helm_values::{HelmValues, HelmValuesView, Observed};
use super::wave4::{Opened, Read};
use crate::screens::{Feed, HelmDetailFeed, ReleasesFeed, TopologyFeed};
use crate::shell::Screen;
use egui::Context;
use helm_reads::HelmReads;
use kubecortex_api::{Api, Watch};
use kubecortex_core::{
    ContextId, NamespaceScope, QueryResult, ReleaseList, TopologyInputs, TopologyOutcome,
};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

#[path = "helm_reads.rs"]
mod helm_reads;

/// How often the releases are read again while Helm releases is shown (the mock's snapshot
/// note: "read again every 30 seconds and with F5").
pub(super) const RELEASES_EVERY: Duration = crate::screens::RELEASES_EVERY;

/// The releases read: the latest answer, the scope it was asked for and when the next read is due.
#[derive(Default)]
struct Releases {
    read: Read<QueryResult<ReleaseList>>,
    scope: Option<NamespaceScope>,
    started: Option<SystemTime>,
    next: Option<SystemTime>,
    /// Set from a refresh until its read answers: when the rows on screen were read (Wave 18).
    again: Option<SystemTime>,
    /// How many reads have answered, so the reads of the selected release follow the list.
    answers: u64,
}

/// The topology graph and what it was worked out from.
struct Worked {
    generation: u64,
    outcome: Option<TopologyOutcome>,
}

/// Everything the Wave 6 screens read, and the handles behind it.
#[derive(Default)]
pub(super) struct Wave6 {
    releases: Releases,
    topology: Option<Opened<Watch<TopologyInputs>>>,
    worked: Option<Worked>,
    /// The revealed Helm values, if any.
    pub(super) values: HelmValues,
    /// The reads for the selected Helm release.
    pub(super) helm: HelmReads,
}

/// The Wave 6 fields of `Feeds`.
pub(super) struct Wave6Feeds<'a> {
    pub(super) releases: Option<ReleasesFeed<'a>>,
    pub(super) topology: Option<TopologyFeed<'a>>,
    pub(super) helm_values: Option<HelmValuesView<'a>>,
    pub(super) helm_detail: Option<HelmDetailFeed<'a>>,
}

impl Wave6 {
    /// Makes the next releases read due now (F5, the Refresh button).
    pub(super) fn refresh(&mut self, now: SystemTime) {
        self.releases.next = None;
        // The rows on screen stay; the line says they are being read again.
        let was = self
            .releases
            .read
            .result
            .as_ref()
            .and_then(|r| super::rereading::read_at(r, now));
        self.releases.again = self.releases.again.or(was);
    }

    /// The latest topology inputs, held for the frame so the feed can borrow them.
    pub(super) fn latest(&self) -> TopologyLatest {
        TopologyLatest(self.topology.as_ref().and_then(|o| o.watch.latest()))
    }

    /// The feeds of this frame.
    pub(super) fn feeds<'a>(
        &'a self,
        screen: Screen,
        now: SystemTime,
        latest: &'a TopologyLatest,
    ) -> Wave6Feeds<'a> {
        let releases = matches!(screen, Screen::Helm).then(|| ReleasesFeed {
            result: self.releases.read.result.as_ref(),
            started: self.releases.started,
            next_read: self.releases.next,
            reading_again: self.releases.again,
        });
        let topology = match (&self.topology, matches!(screen, Screen::Topology)) {
            (Some(open), true) => Some(TopologyFeed {
                feed: Feed {
                    watch: Some(&open.watch),
                    result: latest.0.as_deref(),
                    started: Some(open.started),
                    reading_again: None,
                },
                outcome: self.worked.as_ref().and_then(|w| w.outcome.as_ref()),
            }),
            (Some(_) | None, _) => None,
        };
        Wave6Feeds {
            releases,
            topology,
            helm_values: self.values.view(now),
            helm_detail: matches!(screen, Screen::Helm)
                .then(|| self.helm.feed(&self.values))
                .flatten(),
        }
    }

    fn sync_releases(&mut self, api: &Api, egui: &Context, context: &ContextId, run: &Frame<'_>) {
        if !matches!(run.screen, Screen::Helm) {
            self.releases = Releases::default();
            return;
        }
        if self.releases.scope.as_ref() != Some(run.scope) {
            // Another scope: the old answer is for other namespaces. Read at once.
            self.releases = Releases {
                scope: Some(run.scope.clone()),
                ..Releases::default()
            };
        }
        let reading = self.releases.read.ticket.is_some();
        self.releases.read.poll();
        if reading && self.releases.read.ticket.is_none() {
            self.releases.answers += 1;
            self.releases.again = None;
        }
        let due = self.releases.next.is_none_or(|next| run.now >= next);
        if self.releases.read.ticket.is_none() && due {
            self.releases.read.ticket = Some(api.releases(context, run.scope.clone()));
            self.releases.started.get_or_insert(run.now);
            self.releases.next = Some(run.now + RELEASES_EVERY);
        }
        if let Some(next) = self.releases.next {
            let wait = next.duration_since(run.now).unwrap_or_default();
            egui.request_repaint_after(wait.max(Duration::from_millis(100)));
        }
    }

    fn sync_topology(&mut self, api: &Api, context: &ContextId, run: &Frame<'_>) {
        let wanted = matches!(run.screen, Screen::Topology);
        if !wanted
            || self
                .topology
                .as_ref()
                .is_some_and(|o| o.scope != *run.scope)
        {
            self.topology = None;
            self.worked = None;
        }
        if wanted && self.topology.is_none() {
            self.topology = Some(Opened {
                watch: api.watch_topology(context, run.scope.clone()),
                scope: run.scope.clone(),
                started: run.now,
            });
        }
        let Some(open) = &self.topology else {
            return;
        };
        let generation = open.watch.generation();
        if self
            .worked
            .as_ref()
            .is_some_and(|w| w.generation == generation)
        {
            return;
        }
        let latest = open.watch.latest();
        self.worked = Some(Worked {
            generation,
            outcome: latest
                .as_deref()
                .and_then(|result| outcome_of(result, run.scope)),
        });
    }
}

/// The graph of the latest inputs, when there are any. Computed by `kubecortex-api` (rule C5).
fn outcome_of(
    result: &QueryResult<Vec<TopologyInputs>>,
    scope: &NamespaceScope,
) -> Option<TopologyOutcome> {
    match result {
        QueryResult::Value(snapshot) => snapshot
            .value
            .first()
            // A namespace that did not answer is not searched, so it cannot have "no workloads".
            .map(|inputs| {
                kubecortex_api::topology_view(inputs, &snapshot.scope.answered_of(scope))
            }),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}

/// What a sync needs to know about the frame.
struct Frame<'a> {
    screen: Screen,
    scope: &'a NamespaceScope,
    now: SystemTime,
}

impl Running {
    /// Opens and drops the Wave 6 read and watch to match the shown screen, the scope and the
    /// open context, polls them, and drops a revealed values text whose reason to be on screen
    /// has gone. Called at the start of every frame.
    pub(super) fn sync_wave6(&mut self, egui: &Context) {
        let now = self.clock.now();
        let screen = self.shell.current().screen();
        let selection = self.screens.helm_selection();
        self.w6.values.observe(&Observed {
            context: self.current.as_ref(),
            scope: &self.scope,
            on_helm: matches!(screen, Screen::Helm),
            selection: selection.as_ref().map(|(r, n)| (r, *n)),
            now,
        });
        if let Some(wait) = self.w6.values.next_tick(now) {
            egui.request_repaint_after(wait);
        }
        let Some(context) = self.current.clone() else {
            return;
        };
        let run = Frame {
            screen,
            scope: &self.scope,
            now,
        };
        self.w6.sync_releases(&self.api, egui, &context, &run);
        let shown = selection.filter(|_| matches!(screen, Screen::Helm));
        self.w6
            .helm
            .sync(&self.api, egui, shown, self.w6.releases.answers);
        self.w6.sync_topology(&self.api, &context, &run);
    }
}

/// The latest topology result, held for the frame so the feed can borrow it.
pub(super) struct TopologyLatest(pub(super) Option<Arc<QueryResult<Vec<TopologyInputs>>>>);
