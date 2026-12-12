//! The app: owns the [`Api`], the list of contexts, which one is open, the namespace scope and
//! the watches that depend on them (rules D1, D4). The shell draws and reports; this reacts.

use crate::confirm::Confirmations;
use crate::palette::Palette;
use crate::screens::{Feed, Feeds, PodDetailEvent, PodDetailScreen, Request, Screens, Target};
use crate::shell::{
    ClockZone, ContextView, NavItem, RailStatus, Shell, ShellEvent, ShellView, rail_status,
};
use crate::theme;
use content::{LoadState, Open, Results, Started, sheet};
use egui::Ui;
use kubecortex_api::{Api, BackendError, ClusterBackend, Repaint, Ticket, TicketPoll, Watch};
use kubecortex_core::{
    Clock, ContextId, ContextInfo, DeploymentRow, EventRow, NamespaceRow, NamespaceScope, NodeRow,
    PodRow, QueryResult,
};
use std::collections::{BTreeMap, BTreeSet};
use std::{sync::Arc, time::SystemTime};

mod ai_handoff;
mod ai_tools;
mod content;
mod demo_open;
mod external_url;
mod forward_entry;
mod helm_values;
mod hints;
mod keys;
mod object_tabs;
mod overlays;
mod problems;
mod rereading;
mod services;
mod session;
mod subject;
mod terminals;
mod title;
mod unavailable;
mod ux;
mod wave11;
mod wave24;
mod wave29;
mod wave4;
mod wave5;
mod wave6;
mod wave7;
mod web_hosts;
pub use services::Services;

use overlays::toggle_theme;
use problems::ProblemsCache;
use unavailable::unavailable_window;

#[cfg(test)]
pub(crate) mod probe;
pub(crate) use helm_values::HelmValuesView;

/// The whole app, or the reason it cannot run.
pub struct App {
    mode: Mode,
}

enum Mode {
    /// The app cannot start; the window says why, in full (rule A1: no fake data).
    Unavailable(String),
    Running(Box<Running>),
}

/// The contexts as listed from the kubeconfig.
enum Contexts {
    /// The listing request is still running on a background thread.
    Loading(Ticket<Result<Vec<ContextInfo>, BackendError>>),
    Loaded(Vec<ContextInfo>),
    Failed(String),
}

struct Running {
    api: Api,
    clock: Arc<dyn Clock>,
    zone: ClockZone,
    contexts: Contexts,
    shell: Shell,
    /// The open context. `None` until the user opens one: nothing contacts a cluster before that
    /// (rule D6).
    current: Option<ContextId>,
    scope: NamespaceScope,
    namespaces: Option<Watch<NamespaceRow>>,
    /// When the namespaces watch was started, for "Connecting for 42s".
    namespaces_started: Option<SystemTime>,
    /// The pods of the open context in the current scope; restarted when the scope changes.
    pods: Option<Watch<PodRow>>,
    /// When the pods watch was started, for "Connecting for 42s".
    pods_started: Option<SystemTime>,
    /// The lists a refresh is reading again, with the rows they had.
    rereading: rereading::Rereading,
    /// The deployments of the open context in the current scope; restarted with the scope.
    deployments: Option<Watch<DeploymentRow>>,
    deployments_started: Option<SystemTime>,
    /// The nodes of the open context. Cluster-scoped: the namespace scope does not restart it.
    nodes: Option<Watch<NodeRow>>,
    nodes_started: Option<SystemTime>,
    /// The events of the open context in the current scope; restarted with the scope.
    events: Option<Watch<EventRow>>,
    events_started: Option<SystemTime>,
    /// What `Api::problems` made of the watches above, with the inputs it was worked out from
    /// (the watches' generations and the time in 5 s steps). Worked out again only when they
    /// change: a pod becomes a problem by waiting, not only by a new watch event.
    problems: Option<ProblemsCache>,
    /// The Problems screen's grouped content and its reads (Wave 37).
    problem_view: problems::ViewState,
    /// The command palette (`Ctrl+K`).
    palette: Palette,
    /// Whether the keyboard map (`?`) is open.
    keymap_open: bool,
    /// The palette's keys (arrows, Enter, Esc) taken this frame, for it to act on when drawn.
    palette_keys: Vec<crate::keymap::Action>,
    /// Sort, filter and selection of the list screens.
    screens: Screens,
    /// The open pod detail, shown in the Pods slot. Dropping it drops its reads and its events
    /// watch (rule D4): leaving Pods or switching context does.
    detail: Option<PodDetailScreen>,
    /// Which tab the content is drawn for (see [`object_tabs`]).
    object_tabs: object_tabs::ObjectTabs,
    /// What the app last saw of each context it opened, for the switcher's health words.
    last_seen: BTreeMap<ContextId, RailStatus>,
    /// The sessions of the contexts out of view that still watch (Wave 21 X5).
    parked: BTreeMap<ContextId, session::Parked>,
    /// When each context that was paused had its watches dropped.
    paused_since: session::PausedSince,
    /// The confirmation dialog and the toast after it.
    confirm: Confirmations,
    /// Contexts marked protected. There is no settings source yet, so this stays empty unless the
    /// caller used [`App::with_protected`] (the `--demo` run does, as the mock's demo data does).
    protected: BTreeSet<ContextId>,
    /// The Wave 4 screens' watches, reads and polls (see [`wave4`]).
    w4: wave4::Wave4,
    /// The Wave 5 screens' handles: Edit YAML, the dock and the terminals (see [`wave5`]).
    w5: wave5::Wave5,
    /// The Wave 6 screens' read, watch and revealed values (see [`wave6`]).
    w6: wave6::Wave6,
    /// Settings and the lock (see [`wave7`]).
    w7: wave7::Wave7,
    /// The operator screens' watches, reads and snapshots (see [`wave11`]).
    w11: wave11::Wave11,
    /// The dialogs and polls of [`wave24`].
    w24: wave24::Wave24,
    /// The MCP server and AI CLI parts (see [`ai_tools`]).
    ai: ai_tools::AiTools,
}

impl App {
    /// An app over `backend`. Contacts no cluster; lists contexts on a background thread.
    ///
    /// # Errors
    ///
    /// When the background runtime cannot start, the app is returned in its unavailable state so
    /// the window can say so.
    pub fn new(backend: Arc<dyn ClusterBackend>, clock: Arc<dyn Clock>, repaint: Repaint) -> Self {
        Self::with_services(backend, clock, repaint, Services::default())
    }

    /// [`App::new`] with the Wave 7 services: the settings store, and the system sign-in.
    /// A service left out is the API's default: no settings file, no sign-in (the lock is
    /// disabled).
    pub fn with_services(
        backend: Arc<dyn ClusterBackend>,
        clock: Arc<dyn Clock>,
        repaint: Repaint,
        services: Services,
    ) -> Self {
        match Api::new(backend, Arc::clone(&clock), repaint) {
            Ok(api) => {
                let api = services.apply(api);
                let contexts = Contexts::Loading(api.list_contexts());
                let mut running = Box::new(Running {
                    api,
                    clock,
                    zone: ClockZone::Local,
                    contexts,
                    shell: Shell::new(),
                    current: None,
                    scope: NamespaceScope::All,
                    namespaces: None,
                    namespaces_started: None,
                    pods: None,
                    pods_started: None,
                    rereading: rereading::Rereading::default(),
                    deployments: None,
                    deployments_started: None,
                    nodes: None,
                    nodes_started: None,
                    events: None,
                    events_started: None,
                    problems: None,
                    problem_view: problems::ViewState::default(),
                    palette: Palette::new(),
                    keymap_open: false,
                    palette_keys: Vec::new(),
                    screens: Screens::new(),
                    detail: None,
                    object_tabs: object_tabs::ObjectTabs::default(),
                    last_seen: BTreeMap::new(),
                    parked: BTreeMap::new(),
                    paused_since: BTreeMap::new(),
                    confirm: Confirmations::new(),
                    protected: BTreeSet::new(),
                    w4: wave4::Wave4::default(),
                    w5: wave5::Wave5::default(),
                    w6: wave6::Wave6::default(),
                    w7: wave7::Wave7::default(),
                    w11: wave11::Wave11::default(),
                    w24: wave24::Wave24::default(),
                    ai: ai_tools::AiTools::default(),
                });
                running.protect_from_settings();
                Self {
                    mode: Mode::Running(running),
                }
            }
            Err(error) => Self::unavailable(error.to_string()),
        }
    }

    /// An app that only shows `message` in the whole window.
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            mode: Mode::Unavailable(message.into()),
        }
    }

    /// Shows times in `zone` (the default is the machine's local zone; tests use UTC).
    #[must_use]
    pub fn with_zone(mut self, zone: ClockZone) -> Self {
        if let Mode::Running(running) = &mut self.mode {
            running.zone = zone;
        }
        self
    }

    /// Marks `contexts` as protected: confirming a destructive action on them needs the object's
    /// name typed (rule A4), and the card and switcher show a lock.
    ///
    /// There is no settings source for this yet, so nothing in the app calls it by itself. The
    /// `--demo` run uses it for `prod-payments`, which the mock's demo data marks protected.
    #[must_use]
    pub fn with_protected(mut self, contexts: impl IntoIterator<Item = ContextId>) -> Self {
        if let Mode::Running(running) = &mut self.mode {
            for id in contexts {
                if running.api.set_protected(&id, true).is_ok() {
                    running.protected.insert(id);
                }
            }
        }
        self
    }

    /// The pod selected in the Pods list, as (namespace, name).
    pub fn selected_pod(&self) -> Option<(&str, &str)> {
        match &self.mode {
            Mode::Unavailable(_) => None,
            Mode::Running(running) => running.screens.selected_pod(),
        }
    }

    /// The Helm release whose side pane is open, by name.
    pub fn open_release(&self) -> Option<String> {
        match &self.mode {
            Mode::Unavailable(_) => None,
            Mode::Running(running) => running.screens.helm_selection().map(|(r, _)| r.name),
        }
    }

    /// The pod whose detail is open, as (namespace, name).
    pub fn open_detail(&self) -> Option<(&str, &str)> {
        match &self.mode {
            Mode::Unavailable(_) => None,
            Mode::Running(running) => running.detail.as_ref().and_then(|d| {
                let target = d.target();
                Some((target.namespace.as_deref()?, target.name.as_str()))
            }),
        }
    }

    /// Draws one frame into `ui`.
    pub fn show(&mut self, ui: &mut Ui) {
        match &mut self.mode {
            Mode::Unavailable(message) => unavailable_window(ui, message),
            Mode::Running(running) => running.show(ui),
        }
        // Last, over everything: the window has no system frame (Wave 22 Y4), and the hand pointer
        // goes by what the frame drew (Y7).
        crate::shell::window_frame::resize_zones(ui.ctx());
        theme::hand_over_clickables(ui.ctx());
    }
}

type Latest<T> = Option<Arc<QueryResult<Vec<T>>>>;
type Lists = (
    Latest<NamespaceRow>,
    Latest<PodRow>,
    Latest<DeploymentRow>,
    Latest<NodeRow>,
    Latest<EventRow>,
);

fn current_theme(ui: &Ui) -> theme::Theme {
    if ui.visuals().dark_mode {
        theme::Theme::dark()
    } else {
        theme::Theme::light()
    }
}

impl Running {
    /// The latest result of each list watch.
    fn latest_lists(&self) -> Lists {
        (
            self.namespaces.as_ref().and_then(Watch::latest),
            self.pods.as_ref().and_then(Watch::latest),
            self.deployments.as_ref().and_then(Watch::latest),
            self.nodes.as_ref().and_then(Watch::latest),
            self.events.as_ref().and_then(Watch::latest),
        )
    }

    /// When the namespace and pod lists started, for the loading words.
    fn started(&self) -> Started {
        Started {
            namespaces: self.namespaces_started,
            pods: self.pods_started,
            pods_again: self.rereading.pods.at(),
            namespaces_again: self.rereading.namespaces.at(),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the frame's one place that borrows each watch field by field for the screens"
    )]
    fn show(&mut self, ui: &mut Ui) {
        let now = self.clock.now();
        self.tick_sessions(ui.ctx());
        let (session_rows, terminal_notes) = self.begin_frame(ui, now);
        if self.w7_gate(ui) {
            return;
        }
        let views = self.context_views();
        let (lists, again) = self.kept_lists();
        let kept_problems = self.kept_problems();
        let started = self.started();
        let screen_now = self.shell.current().screen();
        let (latest4, latest6) = (self.w4.latest(screen_now), self.w6.latest());
        let w4 = self.w4.feeds(screen_now, &latest4);
        let w6 = self.w6.feeds(screen_now, now, &latest6);
        let w7_frame = self.w7_frame(ui, &views);
        let mut w7_out = wave7::Out::default();
        let drawn = self.current.clone();
        crate::menu::set_context(ui.ctx(), drawn.as_ref());
        crate::menu::set_scope(ui.ctx(), &self.scope);
        let bar = self.hint_bar(ui, &views);
        let mcp_view = self.mcp_view();
        let screens = &mut self.screens;
        let api = &self.api;
        let detail = self.detail.as_mut();
        let mut detail_events = Vec::new();
        let load_state = LoadState::of(&self.contexts);
        let view = ShellView {
            contexts: &views,
            current: self.current.as_ref(),
            scope: &self.scope,
            namespaces: lists.0.as_deref(),
            now,
            zone: self.zone,
        };
        let watches = rereading::ListWatches {
            pods: (self.pods.as_ref(), self.pods_started),
            deployments: (self.deployments.as_ref(), self.deployments_started),
            nodes: (self.nodes.as_ref(), self.nodes_started),
            events: (self.events.as_ref(), self.events_started),
        };
        let list_feeds = rereading::list_feeds(&watches, &lists, again);
        let feeds = Feeds {
            api,
            pods: list_feeds.pods,
            deployments: list_feeds.deployments,
            nodes: list_feeds.nodes,
            events: list_feeds.events,
            problems: self
                .problems
                .as_ref()
                .and_then(|(_, p)| p.as_ref())
                .or(kept_problems.as_ref().map(|(result, _)| &**result)),
            problems_again: kept_problems.as_ref().map(|(_, at)| *at),
            problems_view: self
                .problem_view
                .view
                .as_ref()
                .and_then(|(_, v)| v.as_ref()),
            kind: w4.kind,
            kind_detail: w4.kind_detail,
            secrets: w4.secrets,
            reveal: self.confirm.reveal_view(now),
            custom: w4.custom,
            discovery: w4.discovery,
            metrics: w4.metrics,
            overview: w4.overview,
            forwards: &self.api.forwards(),
            terminals: &session_rows,
            leftover: self.w5.leftover.view(self.current.as_ref()),
            terminal_notes: &terminal_notes,
            terminal_closing: self.w5.dock.is_closing(),
            releases: w6.releases,
            topology: w6.topology,
            helm_values: w6.helm_values,
            helm_detail: w6.helm_detail,
            ops: self.w11.feeds(screen_now, api, self.current.as_ref()),
        };
        let edit = self.w5.edit.as_mut();
        let mut close_logs = false;
        let logs = self.w24.page();
        let dock = &mut self.w5.dock;
        let w7 = &mut self.w7;
        let events = self.shell.show(ui, &view, |ui, ctx| {
            let results = Results {
                namespaces: lists.0.as_deref(),
                pods: lists.1.as_deref(),
                feeds: &feeds,
            };
            let open = Open {
                detail,
                api,
                events: &mut detail_events,
                edit,
                logs: logs.map(|page| (page, &mut close_logs)),
            };
            dock.show(ui, ctx);
            let theme = ctx.theme;
            crate::shell::sheet(ui, &theme, |ui| {
                crate::shell::mcp_indicator::strip(ui, &theme, &mcp_view);
                w7.draw(ui, &w7_frame, &mut w7_out, |ui| {
                    sheet(ui, ctx, &load_state, &results, started, screens, open);
                });
            });
        });
        self.apply_w7(w7_out);
        if close_logs {
            self.close_workload_logs();
        }
        self.settle(ui, (drawn, events, detail_events), &views, bar);
    }

    /// Applies what the screens asked for this frame, then draws the dialogs and overlays. `drawn`
    /// is the context the screens were drawn for: once another is open, what they asked for is
    /// dropped, because it named that context's objects (rule A5).
    fn settle(
        &mut self,
        ui: &mut Ui,
        (drawn, events, detail_events): (Option<ContextId>, Vec<ShellEvent>, Vec<PodDetailEvent>),
        views: &[ContextView],
        bar: Option<ShellEvent>,
    ) {
        if !events.is_empty() || bar.is_some() {
            ui.ctx().request_repaint();
        }
        for event in events.into_iter().chain(bar) {
            if self.current == drawn || !event.is_about_open_context() {
                self.apply(ui, event);
            }
        }
        if self.current == drawn {
            for event in detail_events {
                self.apply_detail(&event);
            }
        }
        if let Some((namespace, name)) = self.screens.take_open_request() {
            self.open_pod(&namespace, &name);
        }
        for request in self.screens.take_requests() {
            if self.apply_request(request) {
                ui.ctx().request_repaint();
            }
        }
        self.menu_asks(ui, drawn.as_ref());
        self.editor_requests();
        self.confirmations(ui, views);
        if self.editor_ends() {
            ui.ctx().request_repaint();
        }
        self.overlays(ui, views);
        if self.follow_tab() {
            ui.ctx().request_repaint();
        }
        // After this frame's changes, so the title names the tab now on show (UXR-G2).
        self.send_title(ui, views);
    }

    /// Opens a screen from a key or the palette: selects its tab and drops an open pod detail.
    fn go(&mut self, item: NavItem) {
        self.close_settings();
        self.leave_editor_for(item);
        self.detail = None;
    }

    /// Carries out a screen's request. `true` when it changed something that needs another frame:
    /// the kinds screen repeats its read and drop requests every frame, and those must not keep
    /// the app repainting once they have been answered.
    fn apply_request(&mut self, request: Request) -> bool {
        match request {
            Request::Confirm { action, target } => {
                self.confirm.request(&self.api, action, target);
                true
            }
            Request::Open(Target::Pod { namespace, name }) => {
                self.shell.go(NavItem::Pods);
                self.screens.select_pod(&namespace, &name);
                self.open_pod_page(&namespace, &name);
                true
            }
            Request::Open(Target::Screen(item)) => {
                self.go(item);
                true
            }
            Request::Compare { a, b } => {
                self.shell.go(NavItem::Compare);
                self.screens.start_compare(&a, b.as_ref());
                true
            }
            Request::Notice(text) => {
                self.confirm.toast(text, self.clock.now());
                true
            }
            Request::ReadKindDetail(target) => self.w4.read_detail(&self.api, target),
            Request::DropKindDetail => self.w4.drop_detail(),
            Request::Reveal { target, key } => self.confirm.request_reveal(&self.api, target, key),
            Request::HideReveal => {
                self.confirm.hide_reveal();
                true
            }
            Request::WatchCustom(crd) => self.w4.want_custom(crd),
            Request::Edit(target) => {
                self.open_editor(target);
                true
            }
            Request::Forward(target) => self.open_forward(&target),
            Request::Permissions(subject) => {
                self.screens.show_permissions_for(subject);
                self.go(NavItem::Permissions);
                true
            }
            Request::Terminal(request) => self.terminal_request(request),
            Request::Helm(request) => self.helm_request(request),
            Request::Ops(request) => self.ops_request(request),
            Request::Metrics(event) => {
                self.metrics_event(event);
                true
            }
        }
    }

    fn poll_contexts(&mut self) {
        let Contexts::Loading(ticket) = &mut self.contexts else {
            return;
        };
        match ticket.poll() {
            TicketPoll::Pending => {}
            TicketPoll::Ready(Ok(infos)) => self.contexts = Contexts::Loaded(infos),
            TicketPoll::Ready(Err(error)) => self.contexts = Contexts::Failed(error.to_string()),
            TicketPoll::Lost => {
                self.contexts =
                    Contexts::Failed("the context listing stopped before it answered".to_owned());
            }
        }
    }

    /// Keeps the ring of the open context current: what the app last saw of it.
    fn remember_current_status(&mut self) {
        let Some(id) = &self.current else {
            return;
        };
        let latest = self.namespaces.as_ref().and_then(Watch::latest);
        self.last_seen
            .insert(id.clone(), rail_status(latest.as_deref()));
    }

    fn context_views(&self) -> Vec<ContextView> {
        let infos: &[ContextInfo] = match &self.contexts {
            Contexts::Loaded(infos) => infos,
            Contexts::Loading(_) | Contexts::Failed(_) => &[],
        };
        // Names, letters, colour slots and short labels come from kubecortex-core (rule C5). No alias
        // source exists in settings yet, so none is passed. Protected comes from
        // `App::with_protected`.
        crate::shell::context_views_of(infos, |info| {
            let status = self.last_seen.get(&info.id).cloned();
            (
                self.protected.contains(&info.id),
                status.unwrap_or_else(RailStatus::not_opened),
            )
        })
    }

    fn apply(&mut self, ui: &Ui, event: ShellEvent) {
        match event {
            ShellEvent::ContextSelected(id) => self.open_context(id),
            ShellEvent::ScopeChanged(scope) => {
                if let Some(current) = &self.current {
                    self.confirm.switched_from(&self.api, current);
                }
                // The pods watch is for one scope; the old one stops when it is dropped (rule D4).
                self.screens.scope_changed(&scope);
                // A detail of a pod outside the new scope would be a pod the list does not show. A
                // tab of the pod's own is not beside a list.
                if !self.on_object_tab()
                    && let Some(detail) = &self.detail
                    && let Some(namespace) = &detail.target().namespace
                    && !scope.covers(namespace)
                {
                    self.detail = None;
                }
                self.scope = scope;
                // Rows kept for a refresh were read in the old scope (rule A1).
                self.rereading.clear_scoped();
                self.start_pods();
                self.start_deployments();
                self.start_events();
            }
            // Leaving the Pods screen drops the detail and its events watch (rule D4).
            ShellEvent::NavSelected(_) | ShellEvent::TabClosed(_) => {
                self.detail = None;
                self.object_tabs.show_again();
                self.w5.edit = None;
                self.close_settings();
            }
            ShellEvent::Reconnect => self.reconnect(),
            ShellEvent::SettingsRequested => self.open_settings(),
            ShellEvent::ThemeToggled => toggle_theme(ui),
            ShellEvent::DockToggled => self.toggle_dock(),
            ShellEvent::PaletteRequested if !self.confirm.is_open() => {
                self.keymap_open = false;
                self.palette.open();
            }
            ShellEvent::PaletteRequested => {}
        }
    }

    /// Opens `id`. The old context's session is parked, which keeps its lists for ten minutes
    /// (X5; rule D4 holds from then on). A context with a parked session takes it back; any other
    /// starts its watches at the scope "all namespaces". The shell follows at once, so what the
    /// caller opens next opens in this context's tabs.
    fn open_context(&mut self, id: ContextId) {
        self.close_settings();
        if self.current.as_ref() == Some(&id) {
            return;
        }
        // A pending confirmation was for the context being left (rule A5).
        if let Some(old) = &self.current {
            self.confirm.switched_from(&self.api, old);
        }
        let now = self.clock.now();
        self.park_current(now);
        self.detail = None;
        self.w5.context_changed();
        self.w24.context_changed();
        // The palette's lists and the keys' targets were the old context's.
        self.palette.close();
        self.keymap_open = false;
        self.screens.clear_selection();
        self.paused_since.remove(&id);
        // What the screens read is asked again; discovery is asked once per opening.
        self.w4 = wave4::Wave4::opened(&self.api, &id);
        let parked = self.parked.remove(&id);
        let id = self.current.insert(id).clone();
        if let Some(parked) = parked {
            // Back within the ten minutes: the watches never stopped.
            self.put_session(parked.session);
        } else {
            self.namespaces = Some(self.api.watch_namespaces(&id));
            self.namespaces_started = Some(now);
            self.start_pods();
            self.start_deployments();
            self.start_nodes();
            self.start_events();
        }
        self.shell.follow(&id);
    }

    /// (Re)starts the pods watch for the open context and the current scope. Replacing the old
    /// watch drops it, which cancels it.
    fn start_pods(&mut self) {
        let Some(id) = &self.current else {
            return;
        };
        self.pods = Some(self.api.watch_pods(id, self.scope.clone()));
        self.pods_started = Some(self.clock.now());
    }

    /// (Re)starts the deployments watch for the open context and the current scope.
    fn start_deployments(&mut self) {
        let Some(id) = &self.current else {
            return;
        };
        self.deployments = Some(self.api.watch_deployments(id, self.scope.clone()));
        self.deployments_started = Some(self.clock.now());
    }

    /// Starts the nodes watch for the open context. Nodes belong to no namespace, so a scope
    /// change leaves it running.
    fn start_nodes(&mut self) {
        let Some(id) = &self.current else {
            return;
        };
        self.nodes = Some(self.api.watch_nodes(id));
        self.nodes_started = Some(self.clock.now());
    }

    /// (Re)starts the events watch for the open context and the current scope: every event, not
    /// only those about one object.
    fn start_events(&mut self) {
        let Some(id) = &self.current else {
            return;
        };
        self.events = Some(self.api.watch_events(id, self.scope.clone(), None));
        self.events_started = Some(self.clock.now());
    }
}

/// One watch as a screen sees it.
fn feed_of<'a, T>(
    watch: Option<&'a Watch<T>>,
    result: Option<&'a QueryResult<Vec<T>>>,
    [started, reading_again]: [Option<SystemTime>; 2],
) -> Feed<'a, T> {
    Feed {
        watch,
        result,
        started,
        reading_again,
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
mod test_access;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_h7_found;
#[cfg(test)]
mod tests_support;
#[cfg(test)]
mod tests_terminals;
#[cfg(test)]
mod tests_ux;
#[cfg(test)]
mod tests_ux_tabs;
#[cfg(test)]
mod tests_w14_header;
#[cfg(test)]
mod tests_w15_bulk;
#[cfg(test)]
mod tests_w15_filter;
#[cfg(test)]
mod tests_w17_filter;
#[cfg(test)]
mod tests_w17_filter_ops;
#[cfg(test)]
mod tests_w17_keys;
#[cfg(test)]
mod tests_w18_motion;
#[cfg(test)]
mod tests_w18_third;
#[cfg(test)]
mod tests_w19_counts;
#[cfg(test)]
mod tests_w21;
#[cfg(test)]
mod tests_w21_isolation;
#[cfg(test)]
mod tests_w22_bar;
#[cfg(all(test, not(target_os = "macos")))]
mod tests_w22_frame;
#[cfg(test)]
mod tests_w22_menus;
#[cfg(test)]
mod tests_w23;
#[cfg(test)]
mod tests_w24;
#[cfg(test)]
mod tests_w26;
#[cfg(test)]
mod tests_w27;
#[cfg(test)]
mod tests_w28;
#[cfg(test)]
mod tests_w29_home;
#[cfg(test)]
mod tests_w29_list;
#[cfg(test)]
mod tests_w29_page;
#[cfg(test)]
mod tests_w30;
#[cfg(test)]
mod tests_w36_f7;
#[cfg(test)]
mod tests_w39;
#[cfg(test)]
mod tests_w39b;
#[cfg(test)]
mod tests_w40_actions;
#[cfg(test)]
mod tests_w40_insights;
#[cfg(test)]
mod tests_w40_perms;
#[cfg(test)]
mod tests_wave11;
#[cfg(test)]
mod tests_wave5;
#[cfg(test)]
mod tests_wave6;
#[cfg(test)]
mod tests_wave7;
#[cfg(test)]
mod tests_x2;
#[cfg(test)]
mod tests_yaml;
