//! The app: owns the [`Api`], the list of contexts, which one is open, the namespace scope and
//! the watches that depend on them (rules D1, D4). The shell draws and reports; this reacts.

use crate::confirm::Confirmations;
use crate::keymap::{self, Action as Key, HintOn, Scope};
use crate::palette::Palette;
use crate::screens::{
    DetailTab, Feed, Feeds, PodDetailEvent, PodDetailScreen, Request, Screens, Target,
};
use crate::shell::{
    ClockZone, ContextView, NavItem, RailStatus, Screen, Shell, ShellEvent, ShellView, rail_status,
    scope_label,
};
use crate::theme;
use content::{LoadState, Open, Results, Started, screen};
use egui::{RichText, Ui};
use lens_api::{
    Api, BackendError, ClusterBackend, ProblemSources, Repaint, Ticket, TicketPoll, Watch,
};
use lens_core::{
    Action as CoreAction, Clock, ContextId, ContextInfo, DeploymentRow, EventRow, Freshness,
    NamespaceRow, NamespaceScope, NodeRow, ObjectRef, PodRow, Problem, QueryResult, ResourceKind,
    ResultScope,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::SystemTime;

mod content;
mod overlays;
mod wave4;

use overlays::toggle_theme;

#[cfg(test)]
pub(crate) mod probe;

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
    /// The command palette (`Ctrl+K`).
    palette: Palette,
    /// Whether the keyboard map (`?`) is open.
    keymap_open: bool,
    /// The palette's keys (arrows, Enter, Esc) taken this frame, for it to act on when drawn.
    palette_keys: Vec<Key>,
    /// Sort, filter and selection of the list screens.
    screens: Screens,
    /// The open pod detail, shown in the Pods slot. Dropping it drops its reads and its events
    /// watch (rule D4): leaving Pods or switching context does.
    detail: Option<PodDetailScreen>,
    /// What the app last saw of each context it opened, for the rail's rings.
    last_seen: BTreeMap<ContextId, RailStatus>,
    /// The confirmation dialog and the toast after it.
    confirm: Confirmations,
    /// Contexts marked protected. There is no settings source yet, so this stays empty unless the
    /// caller used [`App::with_protected`] (the `--demo` run does, as the mock's demo data does).
    protected: BTreeSet<ContextId>,
    /// The Wave 4 screens' watches, reads and polls (see [`wave4`]).
    w4: wave4::Wave4,
}

impl App {
    /// An app over `backend`. Contacts no cluster; lists contexts on a background thread.
    ///
    /// # Errors
    ///
    /// When the background runtime cannot start, the app is returned in its unavailable state so
    /// the window can say so.
    pub fn new(backend: Arc<dyn ClusterBackend>, clock: Arc<dyn Clock>, repaint: Repaint) -> Self {
        match Api::new(backend, Arc::clone(&clock), repaint) {
            Ok(api) => {
                let contexts = Contexts::Loading(api.list_contexts());
                Self {
                    mode: Mode::Running(Box::new(Running {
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
                        deployments: None,
                        deployments_started: None,
                        nodes: None,
                        nodes_started: None,
                        events: None,
                        events_started: None,
                        problems: None,
                        palette: Palette::new(),
                        keymap_open: false,
                        palette_keys: Vec::new(),
                        screens: Screens::new(),
                        detail: None,
                        last_seen: BTreeMap::new(),
                        confirm: Confirmations::new(),
                        protected: BTreeSet::new(),
                        w4: wave4::Wave4::default(),
                    })),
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
    /// name typed (rule A4), and the rail shows a lock.
    ///
    /// There is no settings source for this yet, so nothing in the app calls it by itself. The
    /// `--demo` run uses it for `prod-payments`, which the mock's demo data marks protected.
    #[must_use]
    pub fn with_protected(mut self, contexts: impl IntoIterator<Item = ContextId>) -> Self {
        if let Mode::Running(running) = &mut self.mode {
            for id in contexts {
                running.api.set_protected(&id, true);
                running.protected.insert(id);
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

    /// Asks for the instances of `crd` as the Custom resources screen will (tests only: that
    /// screen is a placeholder until its task lands).
    #[cfg(test)]
    pub(crate) fn watch_custom_for_test(&mut self, crd: lens_core::CrdKind) {
        if let Mode::Running(running) = &mut self.mode {
            running.w4.want_custom(Some(crd));
        }
    }

    /// What the screens and the confirmations remember, as `Debug` prints it (tests only: it
    /// must never hold a secret value, rule D7).
    #[cfg(test)]
    pub(crate) fn state_debug(&self) -> String {
        match &self.mode {
            Mode::Unavailable(message) => message.clone(),
            Mode::Running(r) => format!("{:?} {:?}", r.screens, r.confirm),
        }
    }

    /// Draws one frame into `ui`.
    pub fn show(&mut self, ui: &mut Ui) {
        match &mut self.mode {
            Mode::Unavailable(message) => unavailable_window(ui, message),
            Mode::Running(running) => running.show(ui),
        }
    }
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn unavailable_window(ui: &mut Ui, message: &str) {
    let theme = current_theme(ui);
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme.palette.sheet))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() / 3.0);
                ui.label(
                    RichText::new("lens-oss cannot reach a cluster backend")
                        .font(theme::semibold_font(20.0))
                        .color(theme.palette.ink),
                );
                ui.add_space(8.0);
                ui.label(RichText::new(message).color(theme.palette.ink_2));
            });
        });
}

fn current_theme(ui: &Ui) -> theme::Theme {
    if ui.visuals().dark_mode {
        theme::Theme::dark()
    } else {
        theme::Theme::light()
    }
}

/// The problems and what they were worked out from.
type ProblemsCache = ((u64, u64), Option<QueryResult<Vec<Problem>>>);

impl Running {
    fn show(&mut self, ui: &mut Ui) {
        self.poll_contexts();
        self.sync_wave4(ui.ctx());
        let now = self.clock.now();
        self.observe_reveals(now);
        self.remember_current_status();
        self.refresh_problems();
        self.keys(ui);

        let infos: &[ContextInfo] = match &self.contexts {
            Contexts::Loaded(infos) => infos,
            Contexts::Loading(_) | Contexts::Failed(_) => &[],
        };
        let views = self.context_views(infos);
        let namespaces = self.namespaces.as_ref().and_then(Watch::latest);
        let pods = self.pods.as_ref().and_then(Watch::latest);
        let deployments = self.deployments.as_ref().and_then(Watch::latest);
        let nodes = self.nodes.as_ref().and_then(Watch::latest);
        let events = self.events.as_ref().and_then(Watch::latest);
        let started = Started {
            namespaces: self.namespaces_started,
            pods: self.pods_started,
        };
        let screen_now = self.shell.current().screen();
        let latest4 = self.w4.latest(screen_now);
        let w4 = self.w4.feeds(screen_now, &latest4);
        let hint = self.hint_context();
        let right = self.hint_right(&views);
        let screens = &mut self.screens;
        let api = &self.api;
        let detail = self.detail.as_mut();
        let mut detail_events = Vec::new();
        let load_state = LoadState::of(&self.contexts);
        let view = ShellView {
            contexts: &views,
            current: self.current.as_ref(),
            scope: &self.scope,
            namespaces: namespaces.as_deref(),
            now,
            zone: self.zone,
        };
        let feeds = Feeds {
            api,
            pods: feed_of(self.pods.as_ref(), pods.as_deref(), self.pods_started),
            deployments: feed_of(
                self.deployments.as_ref(),
                deployments.as_deref(),
                self.deployments_started,
            ),
            nodes: feed_of(self.nodes.as_ref(), nodes.as_deref(), self.nodes_started),
            events: feed_of(self.events.as_ref(), events.as_deref(), self.events_started),
            problems: self.problems.as_ref().and_then(|(_, p)| p.as_ref()),
            kind: w4.kind,
            kind_detail: w4.kind_detail,
            secrets: w4.secrets,
            reveal: self.confirm.reveal_view(now),
            custom: w4.custom,
            discovery: w4.discovery,
            metrics: w4.metrics,
            overview: w4.overview,
        };
        keymap::view::hint_bar(ui, &current_theme(ui), hint, &right);
        let events = self.shell.show(ui, &view, |ui, ctx| {
            let results = Results {
                namespaces: namespaces.as_deref(),
                pods: pods.as_deref(),
                feeds: &feeds,
            };
            let open = Open {
                detail,
                api,
                events: &mut detail_events,
            };
            screen(ui, ctx, &load_state, &results, started, screens, open);
        });
        self.settle(ui, events, detail_events, &views);
    }

    /// Applies what the screens asked for this frame, then draws the dialogs and overlays.
    fn settle(
        &mut self,
        ui: &mut Ui,
        events: Vec<ShellEvent>,
        detail_events: Vec<PodDetailEvent>,
        views: &[ContextView],
    ) {
        if !events.is_empty() {
            ui.ctx().request_repaint();
        }
        for event in events {
            self.apply(ui, event);
        }
        for event in detail_events {
            self.apply_detail(&event);
        }
        if let Some((namespace, name)) = self.screens.take_open_request() {
            self.open_pod(&namespace, &name);
        }
        for request in self.screens.take_requests() {
            if self.apply_request(request) {
                ui.ctx().request_repaint();
            }
        }
        self.confirmations(ui, views);
        self.overlays(ui, views);
    }

    /// What the bottom bar lists keys for: the pod detail, the Pods list, or any other screen.
    fn hint_context(&self) -> HintOn {
        match (self.shell.current().screen(), self.detail.is_some()) {
            (Screen::Pods, true) => HintOn::Detail,
            (Screen::Pods, false) => HintOn::Pods,
            (Screen::Deployments, _) => HintOn::Deployments,
            (Screen::Nodes, _) => HintOn::Nodes,
            (Screen::Kind(_) | Screen::Secrets | Screen::CustomResources, _) => HintOn::Kinds,
            (
                Screen::Namespaces
                | Screen::Events
                | Screen::Problems
                | Screen::Overview
                | Screen::NotBuilt,
                _,
            ) => HintOn::Home,
        }
    }

    /// The bottom bar's right side: the namespace scope and the open context's name, as the mock.
    fn hint_right(&self, views: &[ContextView]) -> Vec<String> {
        let Some(context) = self
            .current
            .as_ref()
            .and_then(|id| views.iter().find(|view| &view.id == id))
        else {
            return Vec::new();
        };
        vec![scope_label(&self.scope).to_owned(), context.name.clone()]
    }

    /// Works out the problems again when a watch changed or time moved on, and gives the
    /// sidebar its badge: the engine's count when it has a complete, live answer, nothing
    /// otherwise (rules A1, A2, C5).
    fn refresh_problems(&mut self) {
        let Some(context) = self.current.clone() else {
            self.problems = None;
            self.shell.set_problem_count(None);
            return;
        };
        let sources = ProblemSources {
            pods: self.pods.as_ref().map(|w| (w, &self.scope)),
            deployments: self.deployments.as_ref().map(|w| (w, &self.scope)),
            nodes: self.nodes.as_ref(),
            events: self.events.as_ref(),
        };
        let seconds = self
            .clock
            .now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() / 5);
        let key = (sources.generation(), seconds);
        if self.problems.as_ref().map(|(k, _)| *k) != Some(key) {
            let result = self.api.problems(&context, &sources);
            self.problems = Some((key, result));
        }
        let count = self
            .problems
            .as_ref()
            .and_then(|(_, result)| result.as_ref())
            .and_then(|result| match result {
                QueryResult::Value(snapshot)
                    if snapshot.scope == ResultScope::Complete
                        && snapshot.freshness == Freshness::Live =>
                {
                    Some(snapshot.value.len())
                }
                QueryResult::Value(_) | QueryResult::Unsupported { .. } | QueryResult::Error(_) => {
                    None
                }
            });
        self.shell.set_problem_count(count);
    }

    /// Takes this frame's global keys and carries them out. The keys are in [`crate::keymap`];
    /// this only says what each action does. A modal (the palette, the keyboard map, the
    /// confirmation) makes the keys of the screens behind it wait.
    fn keys(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        let confirm_open = self.confirm.is_open();
        keymap::set_modal(
            ctx,
            self.palette.is_open() || self.keymap_open || confirm_open,
        );
        let mut scopes = vec![Scope::Anywhere, Scope::Go];
        match self.shell.current().screen() {
            Screen::Pods if self.detail.is_none() => scopes.push(Scope::Pods),
            Screen::Deployments => scopes.push(Scope::Deployments),
            Screen::Nodes => scopes.push(Scope::Nodes),
            Screen::Kind(_) | Screen::Secrets | Screen::CustomResources => {
                scopes.push(Scope::Kinds);
            }
            Screen::Pods
            | Screen::Namespaces
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::NotBuilt => {}
        }
        if self.palette.is_open() {
            scopes.push(Scope::Palette);
        }
        if self.keymap_open {
            scopes.push(Scope::Overlay);
        }
        let mut palette_keys = Vec::new();
        for action in keymap::take(ctx, &scopes) {
            match action {
                Key::OpenPalette if !confirm_open => {
                    self.keymap_open = false;
                    self.palette.open();
                }
                Key::OpenKeymap if !confirm_open && !self.palette.is_open() => {
                    self.keymap_open = true;
                }
                Key::ToggleTheme => toggle_theme(ui),
                Key::Go(item) => self.go(item),
                Key::Up | Key::Down | Key::Open if self.palette.is_open() => {
                    palette_keys.push(action);
                }
                Key::Up | Key::Down | Key::Open | Key::FocusFilter | Key::CloseDetail => {
                    self.screens.list_key(self.shell.current().screen(), action);
                }
                Key::OpenLogs => self.open_logs_of_subject(),
                Key::DeleteSelected => self.delete_subject(),
                Key::Close if self.palette.is_open() => palette_keys.push(action),
                Key::Close => self.keymap_open = false,
                // The pod detail takes these for itself (`Scope::PodDetail`); Alt+1 to Alt+9 are
                // the shell's (`Scope::Contexts`).
                Key::OpenPalette
                | Key::OpenKeymap
                | Key::SwitchContext(_)
                | Key::ShowYaml
                | Key::Back => {}
            }
        }
        self.palette_keys = palette_keys;
    }

    /// Opens a screen from a key or the palette: selects its tab and drops an open pod detail.
    fn go(&mut self, item: NavItem) {
        self.shell.go(item);
        self.detail = None;
    }

    /// The pod the "logs" and "delete" commands act on: the open detail's, else the selected
    /// row's, as (namespace, name).
    fn subject(&self) -> Option<(String, String)> {
        let from_detail = self.detail.as_ref().and_then(|detail| {
            let target = detail.target();
            Some((target.namespace.clone()?, target.name.clone()))
        });
        from_detail.or_else(|| {
            self.screens
                .selected_pod()
                .map(|(ns, name)| (ns.to_owned(), name.to_owned()))
        })
    }

    /// Shows the logs of the subject pod: its detail on the Logs tab.
    fn open_logs_of_subject(&mut self) {
        let Some((namespace, name)) = self.subject() else {
            return;
        };
        self.shell.go(NavItem::Pods);
        let showing = self.detail.as_ref().is_some_and(|detail| {
            let target = detail.target();
            target.namespace.as_deref() == Some(namespace.as_str()) && target.name == name
        });
        if !showing {
            self.open_pod(&namespace, &name);
        }
        if let Some(detail) = &mut self.detail {
            detail.select_tab(DetailTab::Logs);
        }
    }

    /// Asks to delete the subject pod. The confirmation names context, namespace, kind, name and
    /// effect (rule A4); nothing is deleted here.
    fn delete_subject(&mut self) {
        if let (Some(context), Some((namespace, name))) = (&self.current, self.subject()) {
            let target = ObjectRef {
                context: context.clone(),
                namespace: Some(namespace),
                kind: ResourceKind::Pod,
                name,
            };
            self.confirm
                .request(&self.api, CoreAction::DeletePod, target);
        }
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
                self.open_pod(&namespace, &name);
                true
            }
            Request::Open(Target::Screen(item)) => {
                self.go(item);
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
        }
    }

    /// Opens the detail of a pod of the open context: reads it and watches its events. A detail
    /// that was open is replaced, which drops its watch.
    fn open_pod(&mut self, namespace: &str, name: &str) {
        if let Some(context) = &self.current {
            self.detail = Some(PodDetailScreen::open(
                &self.api,
                context,
                namespace,
                name,
                self.clock.now(),
            ));
        }
    }

    fn apply_detail(&mut self, event: &PodDetailEvent) {
        match event {
            PodDetailEvent::Close => self.detail = None,
            // The confirmation names context, namespace, kind, name and effect (rule A4).
            PodDetailEvent::Delete(target) => {
                self.confirm
                    .request(&self.api, CoreAction::DeletePod, target.clone());
            }
            // wired after Task J merges: open the logs view for the container.
            PodDetailEvent::OpenLogs { .. } => {}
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

    fn context_views(&self, infos: &[ContextInfo]) -> Vec<ContextView> {
        infos
            .iter()
            .enumerate()
            .map(|(index, info)| {
                let status = self
                    .last_seen
                    .get(&info.id)
                    .cloned()
                    .unwrap_or_else(RailStatus::not_opened);
                // Protected comes from `App::with_protected`; settings do not exist yet.
                let protected = self.protected.contains(&info.id);
                ContextView::from_info(index, info, protected, status)
            })
            .collect()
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
                // A detail of a pod outside the new scope would be a pod the list does not show.
                if let NamespaceScope::One(namespace) = &scope
                    && self
                        .detail
                        .as_ref()
                        .is_some_and(|d| d.target().namespace.as_ref() != Some(namespace))
                {
                    self.detail = None;
                }
                self.scope = scope;
                self.start_pods();
                self.start_deployments();
                self.start_events();
            }
            // Leaving the Pods screen drops the detail and its events watch (rule D4).
            ShellEvent::NavSelected(_) | ShellEvent::TabClosed(_) => self.detail = None,
            ShellEvent::ThemeToggled => toggle_theme(ui),
            ShellEvent::PaletteRequested if !self.confirm.is_open() => {
                self.keymap_open = false;
                self.palette.open();
            }
            ShellEvent::PaletteRequested => {}
        }
    }

    /// Opens `id`: drops the old context's watches (they stop at once, rule D4), resets the scope
    /// and starts the new context's watches.
    fn open_context(&mut self, id: ContextId) {
        if self.current.as_ref() == Some(&id) {
            return;
        }
        // A pending confirmation was for the context being left (rule A5).
        if let Some(old) = &self.current {
            self.confirm.switched_from(&self.api, old);
        }
        self.remember_current_status();
        // The old context's watch is about to be dropped, so its ring must stop saying "live".
        if let Some(old) = self.current.clone()
            && let Some(status) = self.last_seen.get(&old)
        {
            let left = status.left_at(self.clock.now(), self.zone);
            self.last_seen.insert(old, left);
        }
        self.namespaces = None;
        self.pods = None;
        self.deployments = None;
        self.nodes = None;
        self.events = None;
        self.problems = None;
        self.detail = None;
        // Everything the Wave 4 screens had open was the old context's; discovery is asked again.
        self.w4 = wave4::Wave4::opened(&self.api, &id);
        // The palette's lists and the keys' targets were the old context's.
        self.palette.close();
        self.keymap_open = false;
        self.screens.clear_selection();
        self.scope = NamespaceScope::All;
        self.namespaces = Some(self.api.watch_namespaces(&id));
        self.namespaces_started = Some(self.clock.now());
        self.current = Some(id);
        self.start_pods();
        self.start_deployments();
        self.start_nodes();
        self.start_events();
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
    started: Option<SystemTime>,
) -> Feed<'a, T> {
    Feed {
        watch,
        result,
        started,
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
pub(crate) mod tests;
