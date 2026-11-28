//! The app: owns the [`Api`], the list of contexts, which one is open, the namespace scope and
//! the watches that depend on them (rules D1, D4). The shell draws and reports; this reacts.

use crate::confirm::{Confirmations, ContextChip};
use crate::screens::{DetailView, PodDetailEvent, PodDetailScreen, Screens};
use crate::shell::{
    ClockZone, ContentCtx, ContextView, NAV_GROUPS, NavItem, RailStatus, Screen, Shell, ShellEvent,
    ShellView, rail_status,
};
use crate::theme;
use egui::{RichText, Ui};
use lens_api::{Api, BackendError, ClusterBackend, Repaint, Ticket, TicketPoll, Watch};
use lens_core::{
    Clock, ContextId, ContextInfo, NamespaceRow, NamespaceScope, ObjectRef, PodRow, QueryResult,
    ResourceKind,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::SystemTime;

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
                        screens: Screens::new(),
                        detail: None,
                        last_seen: BTreeMap::new(),
                        confirm: Confirmations::new(),
                        protected: BTreeSet::new(),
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

impl Running {
    fn show(&mut self, ui: &mut Ui) {
        self.poll_contexts();
        let now = self.clock.now();
        self.remember_current_status();

        let infos: &[ContextInfo] = match &self.contexts {
            Contexts::Loaded(infos) => infos,
            Contexts::Loading(_) | Contexts::Failed(_) => &[],
        };
        let views = self.context_views(infos);
        let namespaces = self.namespaces.as_ref().and_then(Watch::latest);
        let pods = self.pods.as_ref().and_then(Watch::latest);
        let started = Started {
            namespaces: self.namespaces_started,
            pods: self.pods_started,
        };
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
        let events = self.shell.show(ui, &view, |ui, ctx| {
            let results = Results {
                namespaces: namespaces.as_deref(),
                pods: pods.as_deref(),
            };
            let open = Open {
                detail,
                api,
                events: &mut detail_events,
            };
            screen(ui, ctx, &load_state, &results, started, screens, open);
        });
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
        self.confirmations(ui, &views);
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
                self.confirm.request_delete(&self.api, target.clone());
            }
            // wired after Task J merges: open the logs view for the container.
            PodDetailEvent::OpenLogs { .. } => {}
        }
    }

    /// The confirmation dialog: opens it on the Delete key, draws it and its toast.
    fn confirmations(&mut self, ui: &Ui, views: &[ContextView]) {
        self.confirm.set_contexts(views.iter().map(|view| {
            let chip = ContextChip {
                name: view.name.clone(),
                color: view.color,
            };
            (view.id.clone(), chip)
        }));
        self.delete_key(ui);
        let theme = current_theme(ui);
        self.confirm
            .show(ui.ctx(), &theme, &self.api, self.clock.now());
    }

    /// Delete on the Pods screen asks to delete the selected pod (the mock's `Del`). Ignored
    /// while a field has the keyboard (the filter, the typed name) or a dialog is open.
    fn delete_key(&mut self, ui: &Ui) {
        let on_pods = self.shell.current().screen() == Screen::Pods;
        if !on_pods
            || self.confirm.is_open()
            || ui.ctx().egui_wants_keyboard_input()
            || !ui.input(|i| i.key_pressed(egui::Key::Delete))
        {
            return;
        }
        if let (Some(context), Some((namespace, name))) =
            (&self.current, self.screens.selected_pod())
        {
            let target = ObjectRef {
                context: context.clone(),
                namespace: Some(namespace.to_owned()),
                kind: ResourceKind::Pod,
                name: name.to_owned(),
            };
            self.confirm.request_delete(&self.api, target);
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
            }
            // Leaving the Pods screen drops the detail and its events watch (rule D4).
            ShellEvent::NavSelected(_) | ShellEvent::TabClosed(_) => self.detail = None,
            ShellEvent::ThemeToggled => {
                let next = if ui.visuals().dark_mode {
                    egui::Theme::Light
                } else {
                    egui::Theme::Dark
                };
                ui.ctx().set_theme(next);
            }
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
        self.detail = None;
        self.screens.clear_selection();
        self.scope = NamespaceScope::All;
        self.namespaces = Some(self.api.watch_namespaces(&id));
        self.namespaces_started = Some(self.clock.now());
        self.current = Some(id);
        self.start_pods();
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
}

/// What the listing of contexts is doing, as the content slot needs it.
enum LoadState {
    Loading,
    Loaded { empty: bool },
    Failed(String),
}

impl LoadState {
    fn of(contexts: &Contexts) -> Self {
        match contexts {
            Contexts::Loading(_) => Self::Loading,
            Contexts::Loaded(infos) => Self::Loaded {
                empty: infos.is_empty(),
            },
            Contexts::Failed(message) => Self::Failed(message.clone()),
        }
    }
}

/// The latest results of the open context's watches, for the content slot.
struct Results<'a> {
    namespaces: Option<&'a QueryResult<Vec<NamespaceRow>>>,
    pods: Option<&'a QueryResult<Vec<PodRow>>>,
}

/// When each watch was started, for "Connecting for 42s".
#[derive(Clone, Copy)]
struct Started {
    namespaces: Option<SystemTime>,
    pods: Option<SystemTime>,
}

/// What the content slot needs to show a pod's detail instead of the Pods list.
struct Open<'a> {
    detail: Option<&'a mut PodDetailScreen>,
    api: &'a Api,
    events: &'a mut Vec<PodDetailEvent>,
}

/// The content slot: the header (title, scope chips) and the selected list screen, or the open
/// pod's detail in place of the Pods list.
fn screen(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    load: &LoadState,
    results: &Results<'_>,
    started: Started,
    screens: &mut Screens,
    open: Open<'_>,
) {
    if matches!(ctx.nav.screen(), Screen::Pods)
        && let Some(detail) = open.detail
    {
        let view = DetailView {
            theme: ctx.theme,
            now: ctx.view.now,
            zone: ctx.view.zone,
            reduce_motion: ctx.reduce_motion,
            context: ctx.context(),
        };
        open.events.extend(detail.show(ui, &view, open.api));
        return;
    }
    let p = ctx.theme.palette;
    ui.add_space(18.0);
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(24, 0))
        .show(ui, |ui| {
            if let Some(message) = no_context_message(ctx, load) {
                ui.label(RichText::new(message).color(p.ink_2));
                return;
            }
            if let Some(group) = group_of(ctx.nav) {
                ui.label(RichText::new(group).size(12.0).color(p.ink_3));
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(ctx.nav.title())
                        .font(theme::semibold_font(20.0))
                        .color(p.ink),
                );
                ctx.scope_chips(ui);
            });
            ui.add_space(14.0);
            match ctx.nav.screen() {
                Screen::Namespaces => {
                    screens.show_namespaces(ui, ctx, results.namespaces, started.namespaces);
                }
                Screen::Pods => screens.show_pods(ui, ctx, results.pods, started.pods),
                Screen::NotBuilt => {
                    // Only built entries can be opened, so this is unreachable from the sidebar.
                    ui.label(
                        RichText::new(format!("{} is not built yet.", ctx.nav.title()))
                            .color(p.ink_3),
                    );
                }
            }
        });
}

/// The sidebar group an entry sits in, for the breadcrumb above its title (`.crumbs` in the mock).
fn group_of(item: NavItem) -> Option<&'static str> {
    NAV_GROUPS
        .iter()
        .find(|(_, items)| items.contains(&item))
        .map(|(group, _)| *group)
}

/// Why there is nothing to show yet, in words: no listing, a failed listing, or no context open.
fn no_context_message(ctx: &ContentCtx<'_>, load: &LoadState) -> Option<String> {
    match load {
        LoadState::Loading => Some("Reading kubeconfig contexts...".to_owned()),
        LoadState::Failed(message) => Some(format!("Could not list contexts: {message}")),
        LoadState::Loaded { empty: true } => {
            Some("The kubeconfig lists no contexts. Add one, then restart.".to_owned())
        }
        LoadState::Loaded { empty: false } => ctx
            .context()
            .is_none()
            .then(|| "Pick a context in the rail (Alt+1 to Alt+9) to open it.".to_owned()),
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

#[cfg(test)]
pub(crate) mod tests;
