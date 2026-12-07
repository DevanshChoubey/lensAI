//! The operator screens of Waves 10 and 11 (`SCREENS.delivery`, `argo-apps`, `flux`, `rollout`,
//! `scaling`, `keda`, `vpas`, `karpenter` and `esync` in `design/mock/index.html`).
//!
//! - Reads are the engine's: the delivery watches, the detail reads, the presence read, the
//!   scaling snapshot and the External Secrets snapshot, all held by the app (`app/wave11.rs`)
//!   and handed over in an [`OpsFeed`] each frame. The views are `kubecortex-core`'s (`scaling_home`,
//!   `scaling_chain`, `EsyncView::trace`); this module formats what they return and works out no
//!   figure itself (rule C5). Where the mock draws a figure the engine does not give, the screen
//!   leaves it out and `docs/interface-requests.md` names it.
//! - Every list opens its object in the right side pane ([`super::side_pane`]): a single click
//!   opens it, a double click or the pane's control expands it, Esc collapses, then closes.
//! - Every write is an [`OpsAsk`] for the app, which opens the confirmation (rule A4) through the
//!   Api's prepare and confirm paths. Nothing here sends anything.
//! - Unsupported, not installed, not readable and failed are each drawn as themselves (rule A1).

mod a11;
mod argo;
mod argo_graph;
mod argo_page;
mod argo_page_activity;
mod argo_page_owned;
mod argo_page_tree;
mod argo_tree_items;
mod common;
mod delivery;
mod delivery_lists;
mod esync;
mod filter;
mod flux;
mod gitops_acts;
mod gitops_head;
mod gitops_parts;
mod gitops_sort;
mod issue_line;
mod karpenter;
mod more;
mod rollouts;
mod scaling;
mod scaling_lists;
mod scaling_pane;
mod words;

use super::Request;
use super::side_pane::Pane;
use crate::shell::{ContentCtx, OpsScreen};
use egui::Ui;
use kubecortex_core::esync::EsyncState;
use kubecortex_core::{
    ArgoAppDetail, ArgoAppRow, ArgoAppSetRow, ArgoProjectRow, ContextId, FacetPicks, FluxDetail,
    FluxResourceKind, FluxRow, OperatorStatus, ProtectKind, QueryResult, RolloutDetail, RolloutRow,
    ScalingHome, ScalingInputs, SummaryTile, SyncResource, WorkloadRef,
};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime};

/// How often the scaling and External Secrets snapshots are read again while their screens are
/// shown (the mock's snapshot note: "read again every 30 seconds and with F5").
pub(crate) const SNAPSHOT_EVERY: Duration = Duration::from_secs(30);

/// The Flux kinds the Flux resources screen lists, in the mock's order (`FLUX`: Kustomizations,
/// then `HelmReleases`).
pub(crate) const FLUX_KINDS: [FluxResourceKind; 2] = [
    FluxResourceKind::Kustomization,
    FluxResourceKind::HelmRelease,
];

/// Wave 29: the Flux source kinds the Delivery home's strip and the Sources mode list.
pub(crate) const FLUX_SOURCE_KINDS: [FluxResourceKind; 3] = [
    FluxResourceKind::GitRepository,
    FluxResourceKind::OciRepository,
    FluxResourceKind::HelmRepository,
];

/// One watch as an operator screen sees it.
pub(crate) struct Listing<'a, T> {
    /// The latest answer; `None` until the first.
    pub result: Option<&'a QueryResult<Vec<T>>>,
    /// When the app started the watch.
    pub started: Option<SystemTime>,
    /// Set while `result` is the last read kept on screen because a refresh has not answered
    /// yet: when those rows were read (Wave 18).
    pub reading_again: Option<SystemTime>,
}

/// One snapshot read as a screen sees it.
pub(crate) struct Snap<'a, T> {
    /// The latest answer; `None` until the first.
    pub result: Option<&'a QueryResult<T>>,
    /// When the screen first asked.
    pub started: Option<SystemTime>,
    /// Set from a refresh until its read answers: when the answer on screen was read.
    pub reading_again: Option<SystemTime>,
}

/// The detail read of the object whose pane is open.
pub(crate) struct Detail<'a, T> {
    /// What was read.
    pub key: &'a DetailKey,
    /// The answer; `None` while it is being read.
    pub result: Option<&'a QueryResult<T>>,
}

/// What the operator screens read, for the frame. Each part is `None` when its screen is not
/// shown: the app opens a read for the screen on show and drops it when the screen is left.
#[derive(Default)]
pub(crate) struct OpsFeed<'a> {
    /// Which operator families the context serves; read once per context and with F5.
    pub presence: Option<&'a QueryResult<Vec<OperatorStatus>>>,
    /// The Argo CD applications.
    pub argo: Option<Listing<'a, ArgoAppRow>>,
    /// The Flux resources, one watch per kind of [`FLUX_KINDS`].
    pub flux: Vec<(FluxResourceKind, Listing<'a, FluxRow>)>,
    /// The rollouts.
    pub rollouts: Option<Listing<'a, RolloutRow>>,
    /// The open application's detail.
    pub argo_detail: Option<Detail<'a, ArgoAppDetail>>,
    /// The open Flux resource's detail.
    pub flux_detail: Option<Detail<'a, FluxDetail>>,
    /// The open rollout's detail.
    pub rollout_detail: Option<Detail<'a, RolloutDetail>>,
    /// The scaling snapshot.
    pub scaling: Option<Snap<'a, ScalingInputs>>,
    /// What `kubecortex_core::scaling_home` made of the latest scaling snapshot.
    pub scaling_home: Option<&'a ScalingHome>,
    /// The External Secrets snapshot.
    pub esync: Option<Snap<'a, EsyncState>>,
    /// The Api and the open context: the replica history the engine keeps
    /// (`Api::replica_history`) and the production gate (`Api::production_gate`, rule A11).
    pub api: Option<(&'a kubecortex_api::Api, &'a ContextId)>,
    /// Wave 29: the Argo CD `ApplicationSets`.
    pub argo_sets: Option<Listing<'a, ArgoAppSetRow>>,
    /// Wave 29: the Argo CD `AppProjects`.
    pub argo_projects: Option<Listing<'a, ArgoProjectRow>>,
    /// Wave 29: the Flux sources, one watch per kind of [`FLUX_SOURCE_KINDS`].
    pub flux_sources: Vec<(FluxResourceKind, Listing<'a, FluxRow>)>,
    /// Wave 30: the objects the open Application's resources own, and the events, in its
    /// destination namespace; `None` until the page asks ([`OpsRequest::Owned`]).
    pub owned: Option<OwnedFeed<'a>>,
}

/// Wave 30: what the application page reads in its destination namespace.
pub(crate) struct OwnedFeed<'a> {
    /// The namespace read.
    pub namespace: &'a str,
    /// One watch per [`kubecortex_core::OwnedKind`].
    pub kinds: Vec<(
        kubecortex_core::OwnedKind,
        Listing<'a, kubecortex_core::OwnedObject>,
    )>,
    /// The events in the namespace.
    pub events: Listing<'a, kubecortex_core::EventRow>,
}

/// The object a detail read is for, with the resource version the list showed: a new version
/// reads it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DetailKey {
    /// An Argo CD application.
    Argo {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
        /// The version the list showed.
        version: String,
    },
    /// A Flux resource.
    Flux {
        /// Its kind.
        kind: FluxResourceKind,
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
        /// The version the list showed.
        version: String,
    },
    /// An Argo rollout.
    Rollout {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
        /// The version the list showed.
        version: String,
    },
}

/// A write the user asked to confirm. Nothing has been sent: the app prepares it through the Api
/// (dry run, bound to the version shown) and opens the confirmation (rules A4, A5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OpsAsk {
    /// Sync an Argo CD application (`Api::prepare_argo_sync`). The dialog offers the sync
    /// options and prepares again when one changes.
    ArgoSync {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
    },
    /// Wave 29: sync only the ticked resources (`Api::prepare_argo_sync_selected`).
    ArgoSyncSelected {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
        /// The ticked resources.
        resources: Vec<SyncResource>,
    },
    /// Wave 29: refresh (`hard`: drop the manifest cache first; `Api::prepare_argo_refresh`).
    ArgoRefresh {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
        /// Hard refresh.
        hard: bool,
    },
    /// Wave 29: stop the running operation (`Api::prepare_argo_terminate`).
    ArgoTerminate {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
    },
    /// Wave 29: turn automated sync on or off (`Api::prepare_argo_auto_sync`).
    ArgoAutoSync {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
        /// On or off.
        on: bool,
    },
    /// Wave 29: sync the revision of history entry `id` again (`Api::prepare_argo_rollback`).
    ArgoRollback {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
        /// The history entry.
        id: i64,
    },
    /// Ask Flux to reconcile now (`Api::prepare_flux_reconcile`).
    FluxReconcile {
        /// The kind.
        kind: FluxResourceKind,
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
    },
    /// Promote a paused rollout one step (`Api::prepare_rollout` with `Promote`).
    RolloutPromote {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
    },
    /// Pin a workload's replicas; the dialog asks for the number first.
    PinReplicas {
        /// The workload.
        workload: WorkloadRef,
        /// What the workload runs now, to seed the field.
        current: u32,
    },
    /// Pause or resume a KEDA `ScaledObject`.
    KedaPause {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
        /// `true` pauses, `false` resumes.
        pause: bool,
    },
    /// Mark a node or `NodeClaim` do-not-disrupt, or clear the mark.
    Protect {
        /// What carries the mark.
        what: ProtectKind,
        /// Its name.
        name: String,
        /// `true` protects, `false` allows disruption again.
        on: bool,
    },
    /// Ask External Secrets to fetch an `ExternalSecret` now.
    ForceRefresh {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
    },
}

/// What the operator screens ask of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OpsRequest {
    /// Read the snapshots and the presence again now (F5, Refresh, Look again).
    Refresh,
    /// Read this object's detail (asked every frame its pane is open; the app reads once per
    /// key).
    Read(DetailKey),
    /// Confirm a write.
    Confirm(OpsAsk),
    /// Wave 30: read what the open Application's resources own, and the events, in this
    /// namespace (asked every frame the Tree or Changes is shown; unasked, the reads close).
    Owned(String),
    /// Sync several Argo CD applications, each `(namespace, name)` prepared and confirmed on its
    /// own (`Api::prepare_argo_sync_many`); the confirmation lists each one.
    SyncMany(Vec<(String, String)>),
}

/// What the keymap asked of the next frame, which knows the rows as shown.
#[derive(Debug, Clone, Copy, Default)]
struct Keys {
    step: i32,
    open: bool,
    close: bool,
}

/// One screen's memory: the open pane, the keys for the next frame and the open tab.
#[derive(Debug, Clone, Default)]
struct Sub {
    pane: Pane<String>,
    keys: Keys,
    tab: usize,
    /// The ticked rows' keys (Argo CD applications), kept while the filter hides them.
    ticks: BTreeSet<String>,
    /// Wave 29: the summary tile picked on the `GitOps` list (a second click clears it).
    tile: Option<SummaryTile>,
    /// Wave 29: the facet values picked on the `GitOps` list.
    picks: FacetPicks,
    /// Wave 29: Applications, Sources or Projects.
    mode: ListMode,
    /// Wave 29: the card view instead of the table.
    cards: bool,
    /// Wave 30: the `GitOps` list's order (most urgent first, or a column picked by its header).
    sort: kubecortex_core::GitOpsSort,
    /// Wave 30: the column header that shows the sort arrow, and the header clicked this frame
    /// (by title). Lists that do not sort by header leave both empty.
    header: Header,
    /// Wave 30: the key of the row whose action button was clicked this frame.
    pressed: Option<String>,
    /// Wave 30: the Rollouts card number the Rollouts screen was opened from (the mock's
    /// `rfilt`); the chip clears it.
    rollout_pick: Option<kubecortex_core::RolloutPick>,
    /// Wave 29: the application page's own memory (Tree view, ticks, open issue).
    page: PageState,
}

/// A list's sortable headers: which one carries the arrow, and which one was clicked.
#[derive(Debug, Clone, Copy, Default)]
struct Header {
    /// The title of the column the list is sorted by.
    arrow: Option<&'static str>,
    /// The title of the header clicked this frame.
    clicked: Option<&'static str>,
}

/// What the `GitOps` applications list shows (the mock's `amode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ListMode {
    /// Argo CD Applications and `ApplicationSets`, Flux Kustomizations and `HelmReleases`.
    #[default]
    Applications,
    /// The Flux sources.
    Sources,
    /// The Argo CD `AppProjects`.
    Projects,
}

/// The application page's memory between frames. Owned by `argo_page`.
#[derive(Debug, Clone, Default)]
pub(super) struct PageState {
    /// Free for the page's own use: which Tree view, which mode, whether the table is shown.
    pub(super) tree: TreeView,
    /// The declared resources ticked for a selective sync, by `Kind/namespace/name`.
    pub(super) ticks: BTreeSet<String>,
    /// The issue whose details are open, by index.
    pub(super) issue: Option<usize>,
    /// Whether every issue is listed (after "+N more").
    pub(super) all_issues: bool,
    /// Whether the controller's text of the open issue is unfolded.
    pub(super) raw: bool,
    /// The declared resource an issue's "Review changes" named (`Kind name`): Changes shows it
    /// first.
    pub(super) focus: Option<String>,
    /// Wave 30: the Tree's filter picks (the expanded page's Filters column).
    pub(super) picks: argo_tree_items::TreePicks,
}

/// The Tree tab's switches (the mock's `atview` and `atmode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct TreeView {
    /// The table instead of the graph.
    pub(super) table: bool,
    /// Declared, Workloads or Everything.
    pub(super) scope: TreeScope,
    /// Wave 30: the graph's zoom.
    pub(super) zoom: argo_graph::GraphZoom,
}

/// Which objects the Tree shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum TreeScope {
    /// What the Application declares (`status.resources`).
    Declared,
    /// The workload kinds declared, and what they own.
    Workloads,
    /// Everything declared, and what it owns.
    #[default]
    Everything,
}

/// What a click on the Delivery home asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum HomePick {
    /// Open this row's side pane on that screen.
    Open(OpsScreen, String),
    /// Open that screen's list filtered by a summary tile and facet picks.
    Filter(OpsScreen, Option<SummaryTile>, FacetPicks),
    /// Open the Rollouts screen narrowed to what a Rollouts card number counts (or everything).
    Rollouts(Option<kubecortex_core::RolloutPick>),
}

/// What the operator screens remember between frames. No value and no ticket.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    subs: BTreeMap<OpsScreen, Sub>,
    context: Option<ContextId>,
}

impl State {
    /// Forgets every pane: they were another context's.
    pub(crate) fn clear(&mut self) {
        self.subs.clear();
    }

    /// Takes a key of the keymap's `Scope::Kinds` for `screen`.
    pub(crate) fn key(&mut self, screen: OpsScreen, key: crate::keymap::Action) {
        use crate::keymap::Action;
        let keys = &mut self.subs.entry(screen).or_default().keys;
        match key {
            Action::Up => keys.step -= 1,
            Action::Down => keys.step += 1,
            Action::Open => keys.open = true,
            Action::CloseDetail => keys.close = true,
            Action::FocusFilter
            | Action::OpenPalette
            | Action::OpenKeymap
            | Action::ToggleTheme
            | Action::SwitchContext(_)
            | Action::Go(_)
            | Action::OpenLogs
            | Action::ShowYaml
            | Action::EditYaml
            | Action::ToggleDock
            | Action::ToggleAssistant
            | Action::Lock
            | Action::OpenSettings
            | Action::Ux(_)
            | Action::CloseEditor
            | Action::OpenShell
            | Action::DryRun
            | Action::ApplyEdit
            | Action::DeleteSelected
            | Action::Back
            | Action::Close => {}
        }
    }

    fn enter(&mut self, current: Option<&ContextId>) {
        if self.context.as_ref() != current {
            self.clear();
            self.context = current.cloned();
        }
    }
}

/// Draws the body of `screen`.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    screen: OpsScreen,
    state: &mut State,
    feed: Option<&OpsFeed<'_>>,
    out: &mut Vec<Request>,
) {
    state.enter(ctx.view.current);
    let empty = OpsFeed::default();
    let feed = feed.unwrap_or(&empty);
    let mut asks = Vec::new();
    a11::banner(ui, ctx, feed);
    if screen == OpsScreen::DeliveryHome
        && let Some(pick) = delivery::show(ui, ctx, feed, &mut asks)
    {
        let target = match pick {
            HomePick::Open(target, key) => {
                state.subs.entry(target).or_default().pane.select(key);
                target
            }
            HomePick::Filter(target, tile, picks) => {
                let sub = state.subs.entry(target).or_default();
                sub.tile = tile;
                sub.picks = picks;
                sub.mode = ListMode::Applications;
                target
            }
            HomePick::Rollouts(pick) => {
                state
                    .subs
                    .entry(OpsScreen::Rollouts)
                    .or_default()
                    .rollout_pick = pick;
                OpsScreen::Rollouts
            }
        };
        asks.push(Out::Go(nav_of(target)));
    }
    let sub = state.subs.entry(screen).or_default();
    match screen {
        OpsScreen::DeliveryHome => {}
        OpsScreen::ArgoApps => argo::show(ui, ctx, sub, feed, &mut asks),
        OpsScreen::Flux => flux::show(ui, ctx, sub, feed, &mut asks),
        OpsScreen::Rollouts => rollouts::show(ui, ctx, sub, feed, &mut asks),
        OpsScreen::ScalingHome => scaling::show(ui, ctx, sub, feed, &mut asks),
        OpsScreen::Keda => scaling_lists::keda(ui, ctx, sub, feed, &mut asks),
        OpsScreen::Vpa => scaling_lists::vpa(ui, ctx, sub, feed, &mut asks),
        OpsScreen::Karpenter => karpenter::show(ui, ctx, sub, feed, &mut asks),
        OpsScreen::SecretSync => esync::show(ui, ctx, sub, feed, &mut asks),
    }
    out.extend(asks.into_iter().map(|ask| match ask {
        Out::Ops(request) => Request::Ops(request),
        Out::Go(item) => Request::Open(super::Target::Screen(item)),
    }));
}

/// The sidebar entry of `screen`.
fn nav_of(screen: OpsScreen) -> crate::shell::NavItem {
    use crate::shell::NavItem;
    match screen {
        OpsScreen::DeliveryHome => NavItem::DeliveryHome,
        OpsScreen::ArgoApps => NavItem::ArgoApps,
        OpsScreen::Flux => NavItem::FluxResources,
        OpsScreen::Rollouts => NavItem::Rollouts,
        OpsScreen::ScalingHome => NavItem::ScalingHome,
        OpsScreen::Keda => NavItem::KedaScalers,
        OpsScreen::Vpa => NavItem::VerticalRecommendations,
        OpsScreen::Karpenter => NavItem::Karpenter,
        OpsScreen::SecretSync => NavItem::SecretSync,
    }
}

/// What a screen asks for this frame: an operator request, or another screen.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Out {
    Ops(OpsRequest),
    Go(crate::shell::NavItem),
}
