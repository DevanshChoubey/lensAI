//! The list screens: Namespaces, Pods and, from Wave 3, Deployments, Nodes, Events and Problems.
//! Each draws the freshness line, a filter where the mock
//! has one, and then exactly one of: the table, or the state the result is in (forbidden,
//! partial, empty, connecting, unsupported, failed; see `states`). Rows come from `kubecortex-api`
//! as given; the screens sort and filter them for display but never count, classify or compute
//! cluster state (rule C5).
//!
//! The header (title, scope chips) belongs to the app's content slot; the screens start at the
//! freshness line.

mod applog;
mod best_practice;
mod charts;
mod checks_ui;
mod crds;
mod deployments;
mod events;
mod forwards;
mod helm;
pub(crate) mod history_tab;
mod insights;
pub(crate) mod path_tab;
pub(crate) use events::Target;
pub(crate) use helm::{HelmDetailFeed, HelmRequest, RELEASES_EVERY};
mod kinds;
pub(crate) use kinds::DetailRead;
mod beside_pane;
mod logs;
pub(crate) mod metrics;
mod name_cell;
mod namespaces;
mod nodes;
pub(crate) mod notice;
mod ns_cell;
mod object_details;
mod permissions;
pub(crate) use object_details::read_again;
pub(crate) use permissions::read_again as permissions_read_again;
mod object_pane;
pub(crate) mod ops;
mod overview;
mod pill;
mod pod_detail;
mod pods;
mod problems;
pub(crate) use problems::set_issues as set_problem_issues;
mod compare;
mod secrets;
pub(crate) mod settings;
pub(crate) mod side_pane;
pub(crate) mod sre;
mod states;
pub(crate) mod table;
mod terminals;
mod timeline;
mod toolbox;
mod topology;
mod upgrade;
pub(crate) use terminals::TerminalRequest;
pub use topology::{State as TopologyState, preview as preview_topology};
pub(crate) mod yaml;

pub(crate) use logs::LogsPage;
pub use pill::{PillTone, namespace_label, namespace_tone, pod_tone};
pub use pod_detail::{DetailTab, DetailView, PodDetailEvent, PodDetailScreen};

use crate::confirm::RevealView;
use crate::keymap::Action as Key;
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{Frame, Label, Margin, Response, RichText, Sense, Stroke, TextEdit, Ui};
use kubecortex_api::{Api, PodsUsage, Watch};
use kubecortex_core::{
    Action, ApiGroupKinds, ContextId, CrdKind, CustomList, DeploymentRow, EventRow, ForwardSummary,
    KindList, KindRow, NamespaceRow, NamespaceScope, NodeRow, NodeUsage, ObjectRef, Overview,
    PodRow, Problem, QueryResult, ReleaseList, ResourceKind, SecretRow, TopologyInputs,
    TopologyOutcome,
};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// One watch as a screen sees it: the latest result and when the app started it.
#[allow(
    dead_code,
    reason = "tasks L, M and N read the fields their screens need; the placeholders read some"
)]
pub(crate) struct Feed<'a, T> {
    /// The watch itself, for the derived figures that take one (`Api::pods_per_node`,
    /// `Api::event_reasons`). `None` before the context is open.
    pub watch: Option<&'a Watch<T>>,
    /// Its latest result; `None` until the first answer (the screen says "connecting").
    pub result: Option<&'a QueryResult<Vec<T>>>,
    /// When the app started the watch, for "Connecting for 42s".
    pub started: Option<SystemTime>,
    /// Set while `result` is the last read kept on screen because a refresh has not answered
    /// yet: when those rows were read (Wave 18, "Reading again").
    pub reading_again: Option<SystemTime>,
}

/// The Helm releases read as the Helm releases screen sees it: Helm storage has no watch, so
/// this is one list call, read again every 30 seconds.
#[allow(
    dead_code,
    reason = "the Helm releases screen task reads the fields the placeholder does not"
)]
pub(crate) struct ReleasesFeed<'a> {
    /// The latest answer; `None` until the first one (the screen says "reading").
    pub result: Option<&'a QueryResult<ReleaseList>>,
    /// When the screen was first opened, for "Reading for 4 s".
    pub started: Option<SystemTime>,
    /// When the next read is due, for the snapshot line.
    pub next_read: Option<SystemTime>,
    /// Set from a refresh until its read answers: when the releases on screen were read.
    pub reading_again: Option<SystemTime>,
}

/// The topology as the Topology screen sees it: the inputs watch, and the graph `kubecortex-api` made
/// of its latest value.
pub(crate) struct TopologyFeed<'a> {
    /// The inputs watch (its result is a one-element list).
    pub feed: Feed<'a, TopologyInputs>,
    /// The graph and layout, or why there is none; `None` until the first inputs arrive.
    pub outcome: Option<&'a TopologyOutcome>,
}

/// Everything the Wave 3 screens read, as of this frame. The app builds it once; a screen takes
/// the feeds it needs and ignores the rest.
#[allow(
    dead_code,
    reason = "tasks L, M and N read the feeds their screens need; the placeholders read some"
)]
pub(crate) struct Feeds<'a> {
    /// For figures the engine derives from watches (rule C5).
    pub api: &'a Api,
    /// The pods of the open context in the current scope.
    pub pods: Feed<'a, PodRow>,
    /// The deployments of the open context in the current scope.
    pub deployments: Feed<'a, DeploymentRow>,
    /// The nodes of the open context (cluster-scoped, so the namespace scope does not apply).
    pub nodes: Feed<'a, NodeRow>,
    /// The events of the open context in the current scope.
    pub events: Feed<'a, EventRow>,
    /// What `Api::problems` made of the watches above; `None` until the first lists arrive.
    pub problems: Option<&'a QueryResult<Vec<Problem>>>,
    /// Set while `problems` is the last answer kept on screen because a refresh has not answered
    /// yet: when it was read (Wave 18, "Reading again").
    pub problems_again: Option<SystemTime>,
    /// The Problems screen's grouped content (Wave 37); `None` until it is worked out, when the
    /// screen shows the plain list.
    pub problems_view: Option<&'a QueryResult<kubecortex_api::sre::ProblemsView>>,
    /// The generic list on screen (`StatefulSets` to Roles), with the list the watch is for.
    /// `None` when no such screen is shown: the app opens the watch when the screen is shown
    /// and drops it when it is left or the context changes.
    pub kind: Option<(KindList, Feed<'a, KindRow>)>,
    /// The open detail read of a generic list's row, `None` when none is open.
    pub kind_detail: Option<&'a DetailRead>,
    /// The secrets of the open context in the current scope; open only while Secrets is shown.
    pub secrets: Option<Feed<'a, SecretRow>>,
    /// What the Secrets screen may know of a reveal this frame: the value on screen, if any.
    pub reveal: RevealView<'a>,
    /// The instances of the custom kind the Custom resources screen asked for with
    /// [`Request::WatchCustom`]; open only while that screen is shown.
    pub custom: Option<(&'a CrdKind, Feed<'a, CustomList>)>,
    /// What discovery found, by API group. Asked once when the context opens; `None` until it
    /// answers.
    pub discovery: Option<&'a QueryResult<Vec<ApiGroupKinds>>>,
    /// The latest node metrics, polled every 15 seconds while Overview or Nodes is shown;
    /// `None` until the first answer and when neither is shown.
    pub metrics: Option<&'a QueryResult<Vec<NodeUsage>>>,
    /// What `Api::overview` made of the watches, `None` until something has answered and when
    /// Overview is not shown.
    pub overview: Option<&'a QueryResult<Overview>>,
    /// The port forwards the engine holds, in the order they were started (all contexts).
    pub forwards: &'a [ForwardSummary],
    /// The terminal sessions the app holds, in the order they were opened (all contexts).
    pub terminals: &'a [crate::dock::SessionRow],
    /// The node-shell pods an earlier session left in the open context; `None` until read.
    pub leftover: Option<&'a QueryResult<Vec<kubecortex_core::NodeShellPod>>>,
    /// What became of the debug pods of node shells closed here.
    pub terminal_notes: &'a [crate::dock::CleanupNote],
    /// Whether a closed node shell's pod is still being deleted.
    pub terminal_closing: bool,
    /// The Helm releases read; `Some` only while Helm releases is shown.
    pub releases: Option<ReleasesFeed<'a>>,
    /// The topology inputs and graph; `Some` only while Topology is shown.
    pub topology: Option<TopologyFeed<'a>>,
    /// The revealed Helm values on screen, if any (rule D7: draw, never copy).
    pub helm_values: Option<crate::app::HelmValuesView<'a>>,
    /// What was read for the selected Helm release; `Some` only while Helm releases is shown and
    /// a release is selected.
    pub helm_detail: Option<helm::HelmDetailFeed<'a>>,
    /// What the operator screens read; `Some` only while one of them is shown.
    pub ops: Option<ops::OpsFeed<'a>>,
}

/// What a screen asks the app to do. The app is the one that talks to the confirmation gate and
/// owns the open detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Request {
    /// Ask to confirm `action` on `target`: the gate shows the dry run and the typed name where
    /// they are due (rule A4); nothing has changed yet. For `ScaleDeployment { replicas }` the
    /// number is the deployment's CURRENT count: it seeds the replicas field, and the user's
    /// own value is what is prepared and confirmed.
    Confirm {
        /// What to do.
        action: Action,
        /// What to do it to.
        target: ObjectRef,
    },
    /// Open the Edit YAML screen for this object (the detail panels' Edit button). Nothing is
    /// sent: the screen reads the object first.
    Edit(ObjectRef),
    /// Open the New forward dialog for this Service or pod (the detail panels' Forward button).
    /// Nothing is started: the dialog asks for the ports.
    Forward(ObjectRef),
    /// Open Permissions for this subject (a `ServiceAccount` pane's View permissions button).
    Permissions(kubecortex_core::Subject),
    /// Go to an object a row links to: a pod's detail, or the list screen of its kind.
    Open(Target),
    /// Open Compare with `a` on side A, and `b` on side B when it is known (Compare in Pods, and
    /// Compare with... on a pane). Nothing is read until both sides are picked.
    Compare {
        /// Side A.
        a: ObjectRef,
        /// Side B, if already chosen.
        b: Option<ObjectRef>,
    },
    /// Say something short in the toast.
    Notice(String),
    /// Read the detail of a row of a generic list (`Api::get_kind_detail`). The app answers it
    /// through `Feeds::kind_detail`; asking again for the object already being read does
    /// nothing.
    ReadKindDetail(ObjectRef),
    /// The generic list's detail is closed: drop its read.
    DropKindDetail,
    /// Reveal one key of a secret: opens the confirmation (rule A4); nothing is read until the
    /// user confirms it.
    Reveal {
        /// The Secret.
        target: ObjectRef,
        /// The key to reveal.
        key: String,
    },
    /// Hide the revealed value now.
    HideReveal,
    /// Watch the instances of this custom kind (the Custom resources screen), or stop watching
    /// with `None`. The app opens the watch in the current scope and drops it when the screen is
    /// left.
    WatchCustom(Option<CrdKind>),
    /// A terminal asked for from the Terminals screen, a pod's or a node's detail.
    Terminal(terminals::TerminalRequest),
    /// Something the Helm releases screen asks for.
    Helm(helm::HelmRequest),
    /// Something an operator screen (Waves 10 and 11) asks of the app.
    Ops(ops::OpsRequest),
    /// Something a node, workload or claim Metrics tab asks of the app (Wave 17).
    Metrics(metrics::MetricsEvent),
}

/// What the list screens remember between frames: sort order, filter text and the selected row.
#[derive(Debug, Clone, Default)]
pub struct Screens {
    pods: pods::PodsState,
    namespaces: namespaces::NamespacesState,
    deployments: deployments::State,
    nodes: nodes::State,
    events: events::State,
    problems: problems::State,
    kinds: kinds::State,
    secrets: secrets::State,
    crds: crds::State,
    forwards: forwards::State,
    topology: topology::State,
    helm: helm::State,
    ops: ops::State,
    toolbox: toolbox::State,
    upgrade: upgrade::State,
    best_practice: best_practice::State,
    vulns: insights::vulns::State,
    cost: insights::cost::State,
    permissions: permissions::State,
    sre: sre::State,
    timeline: timeline::State,
    compare: compare::State,
    requests: Vec<Request>,
}

impl Screens {
    /// Fresh state: default sorts, no filter, nothing selected.
    pub fn new() -> Self {
        Self::default()
    }

    /// What the metrics server said about the pods on show; `None` until it answered.
    pub(crate) fn set_pods_usage(&mut self, usage: Option<std::sync::Arc<PodsUsage>>) {
        self.pods.usage = usage;
    }

    /// The Pods list's column widths: takes those of the settings and returns the ones to save.
    pub(crate) fn sync_pods_widths(
        &mut self,
        saved: BTreeMap<String, u16>,
    ) -> Option<BTreeMap<String, u16>> {
        let changed = self.pods.bulk.widths.take();
        if changed.is_none() {
            self.pods.bulk.widths.set(saved);
        }
        changed
    }

    /// The selected pod as (namespace, name), if one is selected.
    pub fn selected_pod(&self) -> Option<(&str, &str)> {
        self.pods
            .selected
            .as_ref()
            .map(|(ns, name)| (ns.as_str(), name.as_str()))
    }

    /// The pod the user asked to open (a click on its row, an arrow key or Enter), once. The app
    /// opens its detail, unless that pod's detail is already shown.
    pub fn take_open_request(&mut self) -> Option<(String, String)> {
        self.pods.open.take()
    }

    /// Selects the pod `namespace`/`name` in the Pods list, as a click on its row does.
    pub fn select_pod(&mut self, namespace: &str, name: &str) {
        self.pods.selected = Some((namespace.to_owned(), name.to_owned()));
    }

    /// The object `Y` edits: the selected row of the list on `screen`, in `context`. `None` when
    /// the screen has no editable rows (Secrets are never edited as YAML, rule D7) or nothing is
    /// selected.
    pub fn selected_object(
        &self,
        screen: crate::shell::Screen,
        context: &ContextId,
    ) -> Option<ObjectRef> {
        use crate::shell::Screen;
        match screen {
            Screen::Pods => self
                .pods
                .selected
                .as_ref()
                .map(|(namespace, name)| ObjectRef {
                    context: context.clone(),
                    namespace: Some(namespace.clone()),
                    kind: ResourceKind::Pod,
                    name: name.clone(),
                }),
            Screen::Deployments => self.deployments.selected_object(),
            Screen::Nodes => self.nodes.selected_object(),
            Screen::Kind(_) => self.kinds.selected_object(),
            Screen::Namespaces
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::Secrets
            | Screen::CustomResources
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::Helm
            | Screen::Topology
            | Screen::Timeline
            | Screen::Compare
            | Screen::Ops(_)
            | Screen::Toolbox
            | Screen::AppLog
            | Screen::SreAgent
            | Screen::UpgradeCheck
            | Screen::BestPractice
            | Screen::Vulnerabilities
            | Screen::Cost
            | Screen::Permissions => None,
        }
    }

    /// Passes a key of a list scope ([`crate::keymap::Scope::Pods`], `Deployments` or `Nodes`)
    /// to the list of `screen`. Moving and filtering happen when the list is drawn, where the
    /// rows as shown are known; opening needs only the selection.
    pub fn list_key(&mut self, screen: crate::shell::Screen, key: Key) {
        match screen {
            crate::shell::Screen::Pods => self.pods_key(key),
            crate::shell::Screen::Deployments => self.deployments.key(key),
            crate::shell::Screen::Nodes => self.nodes.key(key),
            crate::shell::Screen::Kind(_) => self.kinds.key(key),
            crate::shell::Screen::Secrets => self.secrets.key(key),
            crate::shell::Screen::CustomResources => self.crds.key(key),
            crate::shell::Screen::Helm => self.helm.key(key),
            crate::shell::Screen::Ops(screen) => self.ops.key(screen, key),
            crate::shell::Screen::Namespaces => self.namespaces.key(key),
            crate::shell::Screen::SreAgent => self.sre_key(key),
            crate::shell::Screen::Events
            | crate::shell::Screen::Problems
            | crate::shell::Screen::Overview
            | crate::shell::Screen::PortForwards
            | crate::shell::Screen::Terminals
            | crate::shell::Screen::Topology
            | crate::shell::Screen::Timeline
            | crate::shell::Screen::Compare
            | crate::shell::Screen::Toolbox
            | crate::shell::Screen::AppLog
            | crate::shell::Screen::UpgradeCheck
            | crate::shell::Screen::BestPractice
            | crate::shell::Screen::Vulnerabilities
            | crate::shell::Screen::Cost
            | crate::shell::Screen::Permissions => {}
        }
    }

    fn pods_key(&mut self, key: Key) {
        match key {
            Key::Up => self.pods.step -= 1,
            Key::Down => self.pods.step += 1,
            Key::Open if self.pods.selected.is_some() => {
                self.pods.open.clone_from(&self.pods.selected);
                self.pods.mode = side_pane::Mode::Expanded;
            }
            // The list filter in the header takes `/` (`crate::shell::request_filter_focus`).
            Key::Open
            | Key::FocusFilter
            | Key::OpenPalette
            | Key::OpenKeymap
            | Key::ToggleTheme
            | Key::SwitchContext(_)
            | Key::Go(_)
            | Key::OpenLogs
            | Key::ShowYaml
            | Key::DeleteSelected
            | Key::EditYaml
            | Key::ToggleDock
            | Key::Lock
            | Key::OpenSettings
            | Key::Ux(_)
            | Key::CloseEditor
            | Key::OpenShell
            | Key::DryRun
            | Key::ApplyEdit
            | Key::Back
            | Key::CloseDetail
            | Key::Close => {}
        }
    }

    /// What the screens asked of the app since the last call.
    pub(crate) fn take_requests(&mut self) -> Vec<Request> {
        let mut requests = std::mem::take(&mut self.requests);
        requests.extend(
            [self.events.open.take(), self.problems.open.take()]
                .into_iter()
                .flatten()
                .map(Request::Open),
        );
        requests
    }

    /// The selected namespace, if one is selected.
    pub fn selected_namespace(&self) -> Option<&str> {
        self.namespaces.selected.as_deref()
    }

    /// Forgets every selection, and everything the screens asked for that the app has not carried
    /// out yet: they named rows of a context that is no longer open.
    pub fn clear_selection(&mut self) {
        self.pods.selected = None;
        self.pods.open = None;
        self.pods.step = 0;
        self.events.open = None;
        self.problems.open = None;
        self.topology = topology::State::default();
        self.forwards = forwards::State::default();
        self.requests.clear();
        self.pods.bulk.clear();
        self.namespaces.selected = None;
        self.helm.clear();
        self.toolbox.clear();
        self.ops.clear();
    }

    /// The next ticked pod of the Pods list to open a delete confirmation for, after "Delete
    /// selected" was pressed; one at a time.
    pub fn pods_bulk_next(&mut self, context: &ContextId) -> Option<ObjectRef> {
        let (namespace, name) = self.pods.bulk.next()?;
        Some(ObjectRef {
            context: context.clone(),
            namespace: Some(namespace),
            kind: ResourceKind::Pod,
            name,
        })
    }

    /// "Compare" in the Pods list's bulk bar was pressed: the two ticked pods, or how many are
    /// ticked when that is not two.
    pub fn pods_compare_take(
        &mut self,
        context: &ContextId,
    ) -> Option<Result<(ObjectRef, ObjectRef), usize>> {
        let pod = |(namespace, name): (String, String)| ObjectRef {
            context: context.clone(),
            namespace: Some(namespace),
            kind: ResourceKind::Pod,
            name,
        };
        Some(
            self.pods
                .bulk
                .take_compare()?
                .map(|(a, b)| (pod(a), pod(b))),
        )
    }

    /// Opens Compare with `a` on side A and `b` on side B (when given).
    pub(crate) fn start_compare(&mut self, a: &ObjectRef, b: Option<&ObjectRef>) {
        self.compare.start(a, b);
    }

    /// Why the open context does not offer a pod delete (the production gate's words, rule A11),
    /// or `None` when it does: "Delete selected" is drawn off with it and asks nothing.
    pub fn set_pods_bulk_refusal(&mut self, reason: Option<String>) {
        self.pods.bulk.set_refused(reason);
    }

    /// A pod's delete confirmation closed: a confirmed one is unticked, a cancel stops the rest.
    pub fn pods_bulk_ended(&mut self, pod: &ObjectRef, done: bool) {
        if let Some(namespace) = &pod.namespace {
            self.pods
                .bulk
                .ended(&(namespace.clone(), pod.name.clone()), done);
        }
    }

    /// After the scope changed: forgets a selected pod that the new scope does not list.
    pub fn scope_changed(&mut self, scope: &NamespaceScope) {
        let selected = self.pods.selected.as_ref();
        if selected.is_some_and(|(namespace, _)| !scope.covers(namespace)) {
            self.pods.selected = None;
        }
    }

    /// Draws the Pods screen's body: freshness line, filter, then the table or the state.
    pub fn show_pods(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        result: Option<&QueryResult<Vec<PodRow>>>,
        connecting_since: Option<SystemTime>,
    ) {
        pods::show(ui, ctx, &mut self.pods, result, connecting_since, false);
    }

    /// Draws the Pods screen's body beside the open pod's side pane: whole columns go until the
    /// rest fit, and the widths the user gave them wait.
    pub(crate) fn show_pods_beside_pane(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        result: Option<&QueryResult<Vec<PodRow>>>,
        connecting_since: Option<SystemTime>,
    ) {
        pods::show(ui, ctx, &mut self.pods, result, connecting_since, true);
    }

    /// The number of pods the Pods list shows (filter and scope applied), or `None` when the
    /// list is not a complete answer. The pod pane's back link names it.
    pub(crate) fn pods_visible_count(
        &self,
        ctx: &ContentCtx<'_>,
        result: Option<&QueryResult<Vec<PodRow>>>,
    ) -> Option<usize> {
        pods::visible_count(result, (ctx.filter(), ctx.view.scope), self.pods.sort)
    }

    /// No pod detail is open: the next one opens beside the list.
    pub(crate) fn pods_pane_closed(&mut self) {
        self.pods.mode = side_pane::Mode::Open;
        // The row is deselected with the pane (the mock).
        self.pods.selected = None;
    }

    /// Whether the open pod's detail is expanded over the list.
    pub(crate) fn pods_expanded(&self) -> bool {
        self.pods.mode == side_pane::Mode::Expanded
    }

    /// The pane's expand and collapse buttons (the close button is the detail's own event).
    pub(crate) fn pods_pane_event(&mut self, event: side_pane::Event) {
        match event {
            side_pane::Event::Expand => self.pods.mode = side_pane::Mode::Expanded,
            side_pane::Event::Collapse | side_pane::Event::Close => {
                self.pods.mode = side_pane::Mode::Open;
            }
        }
    }

    /// Esc on the pod detail: an expanded detail goes back beside the list. `true` when the
    /// detail should close.
    pub(crate) fn pods_step_back(&mut self) -> bool {
        let expanded = self.pods_expanded();
        self.pods.mode = side_pane::Mode::Open;
        !expanded
    }

    /// Draws the Deployments screen's body.
    pub(crate) fn show_deployments(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        ctx.set_reading_again(feeds.deployments.reading_again);
        deployments::show(ui, ctx, &mut self.deployments, feeds, &mut self.requests);
    }

    /// Draws the Nodes screen's body.
    pub(crate) fn show_nodes(&mut self, ui: &mut Ui, ctx: &mut ContentCtx<'_>, feeds: &Feeds<'_>) {
        ctx.set_reading_again(feeds.nodes.reading_again);
        nodes::show(ui, ctx, &mut self.nodes, feeds, &mut self.requests);
    }

    /// Draws the body of one of the fourteen generic lists, `StatefulSets` to Roles.
    pub(crate) fn show_kind(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        list: KindList,
        feeds: &Feeds<'_>,
    ) {
        kinds::show(ui, ctx, &mut self.kinds, list, feeds, &mut self.requests);
    }

    /// Draws the Overview screen's body.
    pub(crate) fn show_overview(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        overview::show(ui, ctx, feeds, &mut self.requests);
    }

    /// Draws the Secrets screen's body.
    pub(crate) fn show_secrets(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        secrets::show(ui, ctx, &mut self.secrets, feeds, &mut self.requests);
    }

    /// Draws the Custom resources screen's body: the discovered kinds and an opened kind's panel.
    pub(crate) fn show_custom(&mut self, ui: &mut Ui, ctx: &mut ContentCtx<'_>, feeds: &Feeds<'_>) {
        crds::show(ui, ctx, &mut self.crds, feeds, &mut self.requests);
    }

    /// Draws the Events screen's body.
    pub(crate) fn show_events(&mut self, ui: &mut Ui, ctx: &mut ContentCtx<'_>, feeds: &Feeds<'_>) {
        ctx.set_reading_again(feeds.events.reading_again);
        events::show(ui, ctx, &mut self.events, feeds, &mut self.requests);
    }

    /// Draws the Timeline screen's body (Wave 40).
    pub(crate) fn show_timeline(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        ctx.set_reading_again(feeds.events.reading_again);
        timeline::show(ui, ctx, &mut self.timeline, feeds, &mut self.requests);
    }

    /// Draws the Compare screen's body (Wave 40).
    pub(crate) fn show_compare(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        compare::show(ui, ctx, &mut self.compare, feeds);
    }

    /// Draws the Problems screen's body.
    pub(crate) fn show_problems(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        problems::show(ui, ctx, &mut self.problems, feeds, &mut self.requests);
    }

    /// Opens the New forward dialog for `target` (the detail panels' Forward buttons).
    pub(crate) fn open_forward_dialog(&mut self, target: &kubecortex_core::ObjectRef) -> bool {
        self.forwards.open_for(target)
    }

    /// Draws the Port forwards screen's body.
    pub(crate) fn show_forwards(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        forwards::show(ui, ctx, &mut self.forwards, feeds);
    }

    /// Whether a dialog of the screen on show is open, so the keys of the screens behind it wait.
    pub(crate) fn modal_open(&self, screen: crate::shell::Screen) -> bool {
        (matches!(screen, crate::shell::Screen::PortForwards) && self.forwards.modal_open())
            || (matches!(screen, crate::shell::Screen::SreAgent) && self.sre_modal_open())
    }

    /// The release and revision the Helm releases screen is showing, which a revealed values text
    /// must match to stay on screen. `None` until the screen has drawn a release.
    pub(crate) fn helm_selection(&self) -> Option<(kubecortex_core::ReleaseRef, i64)> {
        self.helm.selection()
    }

    /// Puts what a rollback or uninstall left on the Helm screen as its banner. A run the gate
    /// refused leaves none: it stayed in the dialog.
    pub(crate) fn helm_ran(&mut self, ran: &crate::confirm::HelmRan) {
        if let Some(banner) = helm::Banner::of(ran) {
            self.helm.set_banner(Some(banner));
        }
    }

    /// Draws the Helm releases screen's body.
    pub(crate) fn show_helm(&mut self, ui: &mut Ui, ctx: &mut ContentCtx<'_>, feeds: &Feeds<'_>) {
        helm::show(ui, ctx, &mut self.helm, feeds, &mut self.requests);
    }

    /// Draws the body of an operator screen (Waves 10 and 11).
    pub(crate) fn show_ops(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        screen: crate::shell::OpsScreen,
        feeds: &Feeds<'_>,
    ) {
        ops::show(
            ui,
            ctx,
            screen,
            &mut self.ops,
            feeds.ops.as_ref(),
            &mut self.requests,
        );
    }

    /// Draws the Topology screen's body.
    pub(crate) fn show_topology(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        topology::show(ui, ctx, &mut self.topology, feeds, &mut self.requests);
    }

    /// Draws the Toolbox screen's body (Wave 36).
    pub(crate) fn show_toolbox(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        toolbox::show(ui, ctx, &mut self.toolbox, feeds);
    }

    /// Draws the Best practice screen's body (Wave 39).
    pub(crate) fn show_best_practice(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        best_practice::show(ui, ctx, &mut self.best_practice, feeds);
    }

    /// Draws the Vulnerabilities screen's body (Wave 40).
    pub(crate) fn show_vulns(&mut self, ui: &mut Ui, ctx: &mut ContentCtx<'_>, feeds: &Feeds<'_>) {
        insights::vulns::show(ui, ctx, &mut self.vulns, feeds, &mut self.requests);
    }

    /// Draws the Cost screen's body (Wave 40).
    pub(crate) fn show_cost(&mut self, ui: &mut Ui, ctx: &mut ContentCtx<'_>, feeds: &Feeds<'_>) {
        insights::cost::show(ui, ctx, &mut self.cost, feeds, &mut self.requests);
    }

    /// Draws the Permissions screen's body (Wave 40).
    pub(crate) fn show_permissions(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        permissions::show(ui, ctx, &mut self.permissions, feeds);
    }

    /// The Permissions screen is not on show: its reads are forgotten, so the next open reads again.
    pub(crate) fn leave_permissions(&mut self) {
        self.permissions.leave();
    }

    /// Opens Who has access for `subject` (View permissions on a `ServiceAccount`'s pane).
    pub(crate) fn show_permissions_for(&mut self, subject: kubecortex_core::Subject) {
        self.permissions.show_subject(subject);
    }

    /// Draws the Upgrade check screen's body (Wave 39).
    pub(crate) fn show_upgrade(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        upgrade::show(ui, ctx, &mut self.upgrade, feeds);
    }

    /// Draws the App log screen's body (Wave 36).
    pub(crate) fn show_applog(ui: &mut Ui, ctx: &mut ContentCtx<'_>, feeds: &Feeds<'_>) {
        applog::show(ui, ctx, feeds);
    }

    /// Draws the Terminals screen's body.
    pub(crate) fn show_terminals(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        feeds: &Feeds<'_>,
    ) {
        terminals::show(ui, ctx, feeds, &mut self.requests);
    }

    /// Draws the Namespaces screen's body: freshness line, then the table or the state.
    pub fn show_namespaces(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        result: Option<&QueryResult<Vec<NamespaceRow>>>,
        connecting_since: Option<SystemTime>,
    ) {
        namespaces::show(ui, ctx, &mut self.namespaces, result, connecting_since);
    }
}

/// The open context's name, for the words of a state.
fn context_name<'a>(ctx: &'a ContentCtx<'_>) -> &'a str {
    ctx.context().map_or("this context", |c| c.name.as_str())
}

/// Where a list was asked for, in words: "this cluster", or the namespaces by name.
fn scope_words(scope: &NamespaceScope) -> String {
    match scope {
        NamespaceScope::All => "this cluster".to_owned(),
        NamespaceScope::One(_) | NamespaceScope::Several(_) => crate::shell::scope_label(scope),
    }
}

/// A plain table cell: one line, clipped at the cell edge.
fn text_cell(ui: &mut Ui, text: RichText) {
    text_cell_response(ui, text);
}

/// Like [`text_cell`], returning the label's response (for a tooltip).
fn text_cell_response(ui: &mut Ui, text: RichText) -> Response {
    ui.add(Label::new(text).selectable(false).truncate())
}

/// A link to `target`, with its menu and its new-tab shortcuts (Y6). True when it should open here.
fn target_link(ui: &mut Ui, theme: &Theme, text: &str, target: &Target) -> bool {
    let response = link_cell(ui, theme, text);
    match target {
        Target::Pod { namespace, name } => crate::menu::pod_link(&response, namespace, name),
        Target::Screen(item) => crate::menu::screen_link(&response, *item),
    }
}

/// A link cell (`.cite` in the mock: the info colour, underlined on hover).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn link_cell(ui: &mut Ui, theme: &Theme, text: &str) -> Response {
    let font = name_cell::body(ui);
    let shown = crate::shell::mid_fit(ui.painter(), text, &font, ui.available_width());
    let response = ui.add(
        Label::new(RichText::new(&shown).color(theme.palette.info))
            .selectable(false)
            .extend()
            .sense(Sense::click()),
    );
    let response = name_cell::whole_name(response, text, &shown);
    if response.hovered() {
        ui.painter().hline(
            response.rect.x_range(),
            response.rect.bottom() - 1.0,
            Stroke::new(1.0, theme.palette.info),
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// The filter box (`.search`): a magnifier and a text field. Returns the field's response (the
/// `/` key focuses it).
fn search_box(ui: &mut Ui, theme: &Theme, text: &mut String, hint: &str) -> Response {
    let p = &theme.palette;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(egui::CornerRadius::same(theme.radii.m))
        .inner_margin(Margin {
            left: 10,
            right: 6,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(theme::icons::MAGNIFYING_GLASS).color(p.ink_3));
                ui.add(
                    TextEdit::singleline(text)
                        .hint_text(hint)
                        .frame(egui::Frame::NONE)
                        .desired_width(230.0),
                )
            })
            .inner
        })
        .inner
}

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_w18;
#[cfg(test)]
mod tests_w18_more;
