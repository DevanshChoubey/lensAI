//! The pod detail screen (`detailPane` in `design/mock/index.html`): a header with the pod's name,
//! status pill and actions, then the Overview, Metrics, YAML, Events and Logs tabs. It is opened for one
//! pod and owns what that costs: the one-shot reads of the pod and its YAML (tickets, polled each
//! frame, rule D1) and the watch of the pod's events. Dropping the screen drops the watch and the
//! tickets (rule D4); the app drops it on leaving the Pods screen and on a context switch.
//!
//! Each read shows its own non-value state (see [`notice`]); a section is never empty because a
//! read failed (rule A1). The pod and YAML are snapshots, not live: the header says when they were
//! read (rule A2). Whatever the screen draws about the cluster comes from `kubecortex-api` as given
//! (rule C5); it only chooses colours and words for display.
//!
//! The screen draws and reports: it returns [`PodDetailEvent`]s and changes nothing in the
//! cluster. A delete is the app's to route to the confirmation (rule A4).

mod events;
mod keys;
mod logs_tab;
mod metrics_tab;
mod notice;
mod overview;
mod pane;
mod yaml;

pub(crate) use crate::screens::metrics::words::{NONE_MATCHED, service_words, via_words};

use super::logs::LogsView;
use super::pill::{PillTone, pill, pod_tone};
use crate::jobs::{self, Job};
use crate::shell::{ClockZone, ContextView, format_hms};
use crate::theme::{self, Theme};
use egui::{
    Button, Color32, CornerRadius, FontId, Frame, Label, Margin, Rect, Response, RichText, Sense,
    Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType,
};
use kubecortex_api::{Api, ChangeKind, ProductionVerdict, Ticket, TicketPoll, Watch};
use kubecortex_core::{
    ContextId, EventRow, Freshness, NamespaceScope, ObjectRef, PodDetail, QueryResult,
    ResourceKind, age_since,
};
use std::time::SystemTime;

/// What the screen needs from the app each frame.
#[derive(Debug, Clone, Copy)]
pub struct DetailView<'a> {
    /// The active theme.
    pub theme: Theme,
    /// The current time from the injected clock (rule C6).
    pub now: SystemTime,
    /// The zone times are shown in.
    pub zone: ClockZone,
    /// The reduced-motion setting.
    pub reduce_motion: bool,
    /// The open context, for its name and colour.
    pub context: Option<&'a ContextView>,
}

/// What the user asked for on the detail screen. The app reacts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PodDetailEvent {
    /// Delete the pod. The app routes this to the confirmation; nothing has been deleted.
    Delete(ObjectRef),
    /// Evict the pod (Wave 36). The app routes this to the confirmation, which dry-runs the
    /// eviction; nothing has been evicted.
    Evict(ObjectRef),
    /// Show this container's logs.
    OpenLogs {
        /// The container's name.
        container: String,
    },
    /// Open the Edit YAML screen for this pod.
    Edit(ObjectRef),
    /// Open the New forward dialog for this pod (the Forward button).
    Forward(ObjectRef),
    /// Open a shell in this pod (pod exec); the app asks which container when there are several.
    Shell(ObjectRef),
    /// Go back one step: the crumb or Esc. An expanded detail goes back beside the list, a
    /// detail beside the list closes.
    Close,
    /// The pane's close button: the detail closes whatever its mode.
    Dismiss,
    /// Open Settings > Context > Metrics source for this context (the Metrics tab's links).
    MetricsSettings(ContextId),
    /// The user confirmed this detected Prometheus for the context (the Metrics tab's "Use it").
    MetricsUseCandidate {
        /// The context.
        context: ContextId,
        /// The Service confirmed.
        candidate: kubecortex_core::PrometheusCandidate,
    },
    /// "Use port-forward instead" for the context's metrics source.
    MetricsUsePortForward(ContextId),
    /// "Ask in your AI CLI": open the handoff dialog about this pod (decision P7).
    AskAiCli(ObjectRef),
}

/// The tabs, in the mock's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    /// Status, containers, conditions, labels and annotations.
    Overview,
    /// "Now" from metrics-server and history from Prometheus (Wave 16).
    Metrics,
    /// What the app saw the pod change while it was open (Wave 37).
    History,
    /// The pod as YAML, read only.
    Yaml,
    /// Events about the pod.
    Events,
    /// The pod's log, streamed (the logs view).
    Logs,
}

impl DetailTab {
    /// Every tab, in order.
    pub const ALL: [Self; 6] = [
        Self::Overview,
        Self::Metrics,
        Self::History,
        Self::Yaml,
        Self::Events,
        Self::Logs,
    ];

    /// The tab's title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Metrics => "Metrics",
            Self::History => "History",
            Self::Yaml => "YAML",
            Self::Events => "Events",
            Self::Logs => "Logs",
        }
    }
}

/// Where a one-shot read stands.
enum ReadState<T> {
    /// No answer yet.
    Pending,
    /// The ticket was lost: the runtime stopped before it answered.
    Lost,
    /// The answer.
    Done(QueryResult<T>),
}

/// A one-shot read: its ticket until it answers, then what it answered.
struct Read<T> {
    ticket: Option<Ticket<QueryResult<T>>>,
    state: ReadState<T>,
}

impl<T> Read<T> {
    fn start(ticket: Ticket<QueryResult<T>>) -> Self {
        Self {
            ticket: Some(ticket),
            state: ReadState::Pending,
        }
    }

    /// Reads again. A value on screen stays until the new answer replaces it (Wave 18, a view
    /// that has data keeps it); anything else (nothing yet, a failure) starts over as pending.
    fn restart(&mut self, ticket: Ticket<QueryResult<T>>) {
        if !matches!(self.state, ReadState::Done(QueryResult::Value(_))) {
            self.state = ReadState::Pending;
        }
        self.ticket = Some(ticket);
    }

    /// Whether a value is shown while the next read is out.
    fn is_again(&self) -> bool {
        self.ticket.is_some() && matches!(self.state, ReadState::Done(QueryResult::Value(_)))
    }

    /// Checks the ticket once per frame. A ticket answers once, so it is dropped when it does.
    fn poll(&mut self) {
        let Some(ticket) = &mut self.ticket else {
            return;
        };
        match ticket.poll() {
            TicketPoll::Pending => {}
            TicketPoll::Ready(result) => {
                self.state = ReadState::Done(result);
                self.ticket = None;
            }
            TicketPoll::Lost => {
                self.state = ReadState::Lost;
                self.ticket = None;
            }
        }
    }
}

/// The detail screen of one pod.
pub struct PodDetailScreen {
    target: ObjectRef,
    pod: Read<PodDetail>,
    yaml: Read<String>,
    /// When the pod and its YAML were asked for, for the loading labels' "N s" (the wait for the
    /// answer, not the first frame the pane was drawn).
    pod_asked: SystemTime,
    yaml_asked: SystemTime,
    /// Where the YAML's lines are, worked out once when it arrives.
    yaml_lines: yaml::Lines,
    events: Watch<EventRow>,
    events_since: SystemTime,
    tab: DetailTab,
    /// The log stream, alive only while the Logs tab is shown (rule D4).
    logs: Option<LogsView>,
    /// The container the next log stream starts with, when the user asked for one.
    logs_container: Option<String>,
    /// How the last frame was laid out: a full page or a side pane's content.
    page: pane::Page,
    /// The Metrics tab: nothing is asked until it is first shown.
    metrics: metrics_tab::MetricsTab,
    /// How many pods the list the pane came from has, for the back link's "(15)". `None` says
    /// nothing rather than guess.
    list_count: Option<usize>,
}

impl PodDetailScreen {
    /// Opens the detail of `namespace`/`name` in `context`: reads the pod and its YAML and starts
    /// watching its events. `now` is when the watch starts, for "Connecting for 4s".
    pub fn open(
        api: &Api,
        context: &ContextId,
        namespace: &str,
        name: &str,
        now: SystemTime,
    ) -> Self {
        let target = ObjectRef {
            context: context.clone(),
            namespace: Some(namespace.to_owned()),
            kind: ResourceKind::Pod,
            name: name.to_owned(),
        };
        let events = api.watch_events(
            context,
            NamespaceScope::One(namespace.to_owned()),
            Some(target.clone()),
        );
        Self {
            pod: Read::start(api.get_pod(context, namespace, name)),
            yaml: Read::start(api.get_yaml(&target)),
            pod_asked: now,
            yaml_asked: now,
            yaml_lines: yaml::Lines::default(),
            events,
            events_since: now,
            tab: DetailTab::Overview,
            logs: None,
            logs_container: None,
            page: pane::Page::PAGE,
            metrics: metrics_tab::MetricsTab::default(),
            list_count: None,
            target,
        }
    }

    /// The pod this screen is about.
    pub fn target(&self) -> &ObjectRef {
        &self.target
    }

    /// Tells the pane how many pods its list has, for the back link "Pods (15)" shown when the
    /// pane covers the list (Wave 19, U20). `None` leaves the count out.
    pub fn set_list_count(&mut self, count: Option<usize>) {
        self.list_count = count;
    }

    /// The selected tab.
    pub fn tab(&self) -> DetailTab {
        self.tab
    }

    /// Selects a tab.
    pub fn select_tab(&mut self, tab: DetailTab) {
        self.tab = tab;
        self.drop_logs_unless_shown();
    }

    /// Reads the pod and its YAML again. What was shown stays, marked "reading again", until the
    /// new answer replaces it (Wave 18, owner decision 5): the line says when it was read, so it
    /// is not taken for current (rule A2). The events watch keeps running.
    pub fn refresh(&mut self, api: &Api, now: SystemTime) {
        let context = &self.target.context;
        if let Some(namespace) = &self.target.namespace {
            self.pod
                .restart(api.get_pod(context, namespace, &self.target.name));
        }
        self.yaml.restart(api.get_yaml(&self.target));
        self.pod_asked = now;
        self.yaml_asked = now;
    }

    fn poll(&mut self) {
        self.pod.poll();
        let yaml_was_out = self.yaml.ticket.is_some();
        self.yaml.poll();
        if yaml_was_out && self.yaml.ticket.is_none() {
            // A new answer: the lines are worked out again from it.
            self.yaml_lines = yaml::Lines::default();
        }
        if self.yaml_lines.is_empty()
            && let ReadState::Done(QueryResult::Value(snapshot)) = &self.yaml.state
        {
            self.yaml_lines = yaml::Lines::of(&snapshot.value);
        }
    }

    /// Draws the screen into `ui` as a full page and returns what the user asked for.
    pub fn show(&mut self, ui: &mut Ui, view: &DetailView<'_>, api: &Api) -> Vec<PodDetailEvent> {
        self.show_in(ui, view, api, pane::Page::PAGE)
    }

    /// Draws the screen into `ui` as a side pane's content (the list is beside it): inset 16,
    /// as wide as the pane, without the page's crumb and title, which the pane's header row and
    /// the head already say. The freshness line stays (rule A2).
    pub fn show_pane(
        &mut self,
        ui: &mut Ui,
        view: &DetailView<'_>,
        api: &Api,
    ) -> Vec<PodDetailEvent> {
        self.show_in(ui, view, api, pane::Page::PANE)
    }

    /// Asks for the logs: the Logs tab, starting with the first container.
    fn open_logs(&mut self, events: &mut Vec<PodDetailEvent>) {
        self.tab = DetailTab::Logs;
        if let ReadState::Done(QueryResult::Value(snapshot)) = &self.pod.state
            && let Some(first) = snapshot.value.containers.first()
        {
            if self.logs.is_none() {
                self.logs_container = Some(first.name.clone());
            }
            events.push(PodDetailEvent::OpenLogs {
                container: first.name.clone(),
            });
        }
    }

    /// The words of the freshness line for the pod read as it stands.
    fn pod_line(&self, view: &DetailView<'_>) -> Line {
        match &self.pod.state {
            ReadState::Pending => Line::quiet("Reading the pod", ""),
            ReadState::Lost
            | ReadState::Done(QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
                Line::quiet("Not read", "")
            }
            ReadState::Done(QueryResult::Value(snapshot)) if self.pod.is_again() => {
                let read = match snapshot.freshness {
                    Freshness::Snapshot { at } => Some(at),
                    Freshness::Live | Freshness::Stale { .. } => None,
                };
                let rest = read.map_or_else(String::new, |at| {
                    format!(", as read {} ago", age_since(at, view.now))
                });
                Line::quiet("Pod: reading again", &rest)
            }
            ReadState::Done(QueryResult::Value(snapshot)) => {
                freshness_line(snapshot.freshness, view)
            }
        }
    }

    /// The freshness line (`.tide`): a rule across, "Pod: snapshot, read 12s ago" at its right end in
    /// the snapshot tone, and a small Refresh button after it. True when Refresh was clicked.
    fn snapshot_line(&self, ui: &mut Ui, view: &DetailView<'_>) -> bool {
        let p = view.theme.palette;
        let line = self.pod_line(view);
        let mut refresh = false;
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), 24.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let button = ui
                    .add(Button::new(RichText::new(theme::icons::ARROW_CLOCKWISE)).small())
                    .on_hover_text("Read the pod again");
                button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Refresh"));
                refresh = button.clicked();
                draw_line(ui, &p, &line);
            },
        );
        // The age moves while nothing else does.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
        refresh
    }

    /// `.dhead`: the kind icon, where the pod is, its name and status, and the actions.
    fn head(
        &mut self,
        ui: &mut Ui,
        view: &DetailView<'_>,
        context: &str,
        api: &Api,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let p = view.theme.palette;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
            ui.painter().rect_filled(rect, 10, p.accent_soft);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                theme::icons::CUBE,
                egui::FontId::proportional(19.0),
                p.accent,
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                self.where_line(ui, view, context);
                ui.add(
                    Label::new(
                        RichText::new(&self.target.name)
                            .font(theme::semibold_font(15.0))
                            .color(p.ink),
                    )
                    .selectable(false)
                    .truncate(),
                );
                ui.add_space(4.0);
                self.status_line(ui, view);
            });
        });
        ui.add_space(12.0);
        self.actions(ui, view, api, events);
        ui.add_space(12.0);
    }

    /// "Pod in payments on staging-eu", the context with its colour (rule A2).
    fn where_line(&self, ui: &mut Ui, view: &DetailView<'_>, context: &str) {
        let p = view.theme.palette;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let small = |text: &str| RichText::new(text.to_owned()).size(12.0).color(p.ink_2);
            let bold = |text: &str| {
                RichText::new(text.to_owned())
                    .font(theme::semibold_font(12.0))
                    .color(p.ink_2)
            };
            ui.label(small("Pod in"));
            ui.label(bold(
                self.target.namespace.as_deref().unwrap_or("no namespace"),
            ));
            ui.label(small("on"));
            if let Some(color) = view.context.map(|c| c.color) {
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().rect_filled(dot, 2, color);
            }
            // The display name, cut in the middle as the mock's chip is (UXR-C1).
            match view.context {
                Some(c) => {
                    let name = c.name_cut(crate::shell::CONTEXT_CHIP_CHARS);
                    ui.label(bold(&name)).on_hover_text(c.name_tip());
                }
                None => {
                    ui.label(bold(context));
                }
            }
        });
    }

    /// The status pill and "0/1 ready, 17 restarts, 52m", from the row `kubecortex-api` sent.
    fn status_line(&self, ui: &mut Ui, view: &DetailView<'_>) {
        let p = view.theme.palette;
        match &self.pod.state {
            ReadState::Done(QueryResult::Value(snapshot)) => {
                let row = &snapshot.value.row;
                let age = row
                    .created
                    .map_or_else(|| "age unknown".to_owned(), |c| age_since(c, view.now));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    pill(ui, &p, pod_tone(&row.phase, &row.status), &row.status);
                    ui.label(
                        RichText::new(format!(
                            "{}/{} ready, {}, {age}",
                            row.ready.ready,
                            row.ready.total,
                            restarts_words(row.restarts)
                        ))
                        .color(p.ink_3),
                    );
                });
            }
            ReadState::Pending => {
                // Nothing is read: the status is a pill-shaped bar with no status colour, and
                // the counts a short bar (Wave 18, rule A1).
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    crate::skeleton::pill(ui, 64.0);
                    crate::skeleton::number(ui, 120.0);
                });
            }
            ReadState::Lost
            | ReadState::Done(QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
                ui.label(RichText::new("Status not read").color(p.ink_3));
            }
        }
    }

    /// The Edit button (key Y): opens this pod's YAML in the editor.
    fn edit_button(
        &self,
        ui: &mut Ui,
        p: &theme::Palette,
        reading: bool,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let icon = theme::icons::PENCIL_SIMPLE;
        if action(ui, p, icon, "Edit", Some("Y"), false, !reading)
            .on_hover_text(if reading {
                AVAILABLE_ONCE_READ
            } else {
                "Edit this pod's YAML"
            })
            .clicked()
        {
            events.push(PodDetailEvent::Edit(self.target.clone()));
        }
    }

    /// The actions. Logs, Shell, Forward, Edit, Ask in AI CLI, Evict and Delete are real. Shell, Ask in AI CLI and Delete are off on a
    /// production context with the A11 reason (rule A11; the UI decides nothing itself).
    ///
    /// Wave 19, U7: in the narrow pane the row is Logs, Shell, Forward, Edit and More; More holds,
    /// under "Changes the cluster, asks first", Evict and Delete. In
    /// the expanded pane all of them show, Evict and Delete at the right behind a divider. On a
    /// protected context nothing in More would act, so there is no More menu and no Evict or
    /// Delete: a note under the buttons says why.
    fn actions(
        &mut self,
        ui: &mut Ui,
        view: &DetailView<'_>,
        api: &Api,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let p = view.theme.palette;
        // While the pod is being read for the first time the buttons are real and disabled (Wave
        // 18, owner decision 4): nothing shifts when the read lands.
        let reading = matches!(self.pod.state, ReadState::Pending);
        let off = |kind| {
            if reading {
                Some(AVAILABLE_ONCE_READ.to_owned())
            } else {
                refusal_for(api, &self.target.context, kind)
            }
        };
        let (shell_off, delete_off, evict_off) = (
            off(ChangeKind::PodExec),
            off(ChangeKind::DeletePod),
            off(ChangeKind::Evict),
        );
        let protected_note = refusal_for(api, &self.target.context, ChangeKind::DeletePod);
        let narrow = self.page.narrow;
        let row = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let logs = action(
                ui,
                &p,
                theme::icons::SCROLL,
                "Logs",
                Some("L"),
                false,
                !reading,
            );
            if reading {
                logs.on_hover_text(AVAILABLE_ONCE_READ);
            } else if logs.clicked() {
                self.open_logs(events);
            }
            self.shell_button(ui, &p, events, shell_off.as_deref());
            let (icon, label) = (theme::icons::PLUGS_CONNECTED, "Forward");
            if action(ui, &p, icon, label, Some("F"), false, !reading)
                .on_hover_text(if reading {
                    AVAILABLE_ONCE_READ
                } else {
                    "Forward a local port to this pod"
                })
                .clicked()
            {
                events.push(PodDetailEvent::Forward(self.target.clone()));
            }
            self.edit_button(ui, &p, reading, events);
            self.ai_button(ui, &p, (narrow, reading, protected_note.is_some()), events);
            if protected_note.is_some() && !reading {
                return;
            }
            if narrow {
                self.more_menu(
                    ui,
                    &p,
                    (reading, delete_off.as_deref(), evict_off.as_deref()),
                    events,
                );
            } else {
                self.expanded_actions(
                    ui,
                    &p,
                    (reading, delete_off.as_deref(), evict_off.as_deref()),
                    events,
                );
            }
        };
        if narrow {
            ui.horizontal_wrapped(row);
        } else {
            ui.horizontal(row);
        }
        if !reading && let Some(why) = &protected_note {
            ui.add_space(6.0);
            ui.label(RichText::new(why).size(12.0).color(p.ink_3));
        }
    }

    /// The expanded pane's last buttons: at the right edge, behind a divider, Evict and Delete.
    fn expanded_actions(
        &self,
        ui: &mut Ui,
        p: &theme::Palette,
        (reading, delete_off, evict_off): (bool, Option<&str>, Option<&str>),
        events: &mut Vec<PodDetailEvent>,
    ) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            // Right to left: Delete is the right-most, then Evict, then the divider.
            if Self::delete_button(ui, p, delete_off) {
                events.push(PodDetailEvent::Delete(self.target.clone()));
            }
            if evict_button(ui, p, evict_off) {
                events.push(PodDetailEvent::Evict(self.target.clone()));
            }
            let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 22.0), Sense::hover());
            ui.painter()
                .vline(rect.center().x, rect.y_range(), Stroke::new(1.0, p.line));
            if !reading && jobs::allowed(ui.ctx()) {
                for job in [Job::Debug, Job::CopyFiles] {
                    if action(ui, p, job.icon(), job.words(), None, false, true).clicked() {
                        jobs::ask(ui.ctx(), job, &self.target);
                    }
                }
            }
        });
    }

    /// "Ask in AI CLI" after Edit in the expanded pane (the narrow pane has it in More): disabled
    /// with the reason on production (rule A11; the mock's `handoffBtn`).
    fn ai_button(
        &self,
        ui: &mut Ui,
        p: &theme::Palette,
        (narrow, reading, protected): (bool, bool, bool),
        events: &mut Vec<PodDetailEvent>,
    ) {
        if narrow {
            return;
        }
        let on = !reading && !protected;
        let icon = egui_phosphor::regular::ROBOT;
        let response = action(ui, p, icon, "Ask in AI CLI", None, false, on);
        let hover = if reading {
            AVAILABLE_ONCE_READ
        } else if protected {
            crate::confirm::PROD_AI
        } else {
            AI_HOVER
        };
        if response.on_hover_text(hover).clicked() && on {
            events.push(PodDetailEvent::AskAiCli(self.target.clone()));
        }
    }

    /// Copy files or Debug container in the More menu; not offered on production (rule A11).
    fn tool_row(&self, ui: &mut Ui, p: &theme::Palette, job: Job) {
        if jobs::allowed(ui.ctx())
            && menu_row(ui, p, job.icon(), job.words(), false, None).clicked()
        {
            jobs::ask(ui.ctx(), job, &self.target);
        }
    }

    /// The Delete button (red, with an ellipsis: it asks first). True when it was clicked.
    fn delete_button(ui: &mut Ui, p: &theme::Palette, delete_off: Option<&str>) -> bool {
        let delete = action(
            ui,
            p,
            theme::icons::TRASH,
            DELETE_LABEL,
            None,
            true,
            delete_off.is_none(),
        );
        delete
            .on_hover_text(delete_off.unwrap_or("Delete this pod"))
            .clicked()
    }

    /// The narrow pane's More button and its menu.
    fn more_menu(
        &self,
        ui: &mut Ui,
        p: &theme::Palette,
        (reading, delete_off, evict_off): (bool, Option<&str>, Option<&str>),
        events: &mut Vec<PodDetailEvent>,
    ) {
        let button = more_button(ui, p, !reading);
        if reading {
            button.on_hover_text(AVAILABLE_ONCE_READ);
            return;
        }
        egui::Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
            .show(|ui| {
                ui.set_min_width(240.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                let robot = egui_phosphor::regular::ROBOT;
                if menu_row(ui, p, robot, "Ask in your AI CLI", false, None)
                    .on_hover_text(AI_HOVER)
                    .clicked()
                {
                    events.push(PodDetailEvent::AskAiCli(self.target.clone()));
                }
                ui.separator();
                self.tool_row(ui, p, Job::CopyFiles);
                ui.label(
                    RichText::new("Changes the cluster, asks first")
                        .size(11.5)
                        .color(p.ink_3),
                );
                self.tool_row(ui, p, Job::Debug);
                if menu_row(ui, p, EJECT, EVICT_LABEL, true, evict_off).clicked() {
                    events.push(PodDetailEvent::Evict(self.target.clone()));
                }
                if menu_row(ui, p, theme::icons::TRASH, DELETE_LABEL, true, delete_off).clicked() {
                    events.push(PodDetailEvent::Delete(self.target.clone()));
                }
            });
    }

    /// `.subtabs`: the four tabs, the selected one underlined.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    fn tab_bar(&mut self, ui: &mut Ui, theme: &Theme) {
        let p = theme.palette;
        let start = ui.cursor().min;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for tab in DetailTab::ALL {
                let selected = tab == self.tab;
                let galley = ui.painter().layout_no_wrap(
                    tab.title().to_owned(),
                    if selected {
                        theme::semibold_font(13.0)
                    } else {
                        egui::FontId::proportional(13.0)
                    },
                    if selected { p.ink } else { p.ink_3 },
                );
                let size = Vec2::new(galley.size().x + 16.0, 32.0);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                response.widget_info(|| {
                    WidgetInfo::selected(
                        WidgetType::Button,
                        true,
                        selected,
                        format!("{} tab", tab.title()),
                    )
                });
                let ink = if selected || response.hovered() {
                    p.ink
                } else {
                    p.ink_3
                };
                ui.painter().galley(
                    egui::pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
                    galley,
                    ink,
                );
                if selected {
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            egui::pos2(rect.left(), rect.bottom() - 2.0),
                            Vec2::new(rect.width(), 2.0),
                        ),
                        0,
                        p.accent,
                    );
                }
                if response.clicked() {
                    self.tab = tab;
                }
                response.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
        });
        let width = ui.min_rect().right() - start.x;
        let y = ui.min_rect().bottom();
        ui.painter().hline(
            start.x..=start.x + width.max(ui.available_width()),
            y,
            Stroke::new(1.0, p.line),
        );
        ui.add_space(10.0);
    }
}

/// "1 restart", "17 restarts" (Wave 19: never "1 restarts").
pub(super) fn restarts_words(count: u32) -> String {
    if count == 1 {
        "1 restart".to_owned()
    } else {
        format!("{count} restarts")
    }
}

/// The words and style of the freshness line.
struct Line {
    lead: String,
    rest: String,
    /// The colour of the rule and the lead; `None` is the snapshot tone.
    tone: Option<Color32>,
    /// Dash and gap of the rule; `None` is solid.
    dash: Option<(f32, f32)>,
}

impl Line {
    fn quiet(lead: &str, rest: &str) -> Self {
        Self {
            lead: lead.to_owned(),
            rest: rest.to_owned(),
            tone: None,
            dash: Some((2.0, 3.0)),
        }
    }
}

/// How the line says how current the pod is: exhaustive over [`Freshness`] (rule A3). A one-shot
/// read is a snapshot: dotted, in the snapshot tone, never "Live". The words name their subject,
/// the pod, so they are not read as the log stream's (UXR-F2).
fn freshness_line(freshness: Freshness, view: &DetailView<'_>) -> Line {
    match freshness {
        Freshness::Snapshot { at } => Line::quiet(
            "Pod: snapshot",
            &format!(", read {} ago", age_since(at, view.now)),
        ),
        Freshness::Live => Line {
            lead: "Pod: live".to_owned(),
            rest: String::new(),
            tone: Some(view.theme.palette.ok),
            dash: None,
        },
        Freshness::Stale { since } => Line {
            lead: format!("Pod: stale since {}", format_hms(since, view.zone)),
            rest: String::new(),
            tone: Some(view.theme.palette.warn),
            dash: Some((6.0, 4.0)),
        },
    }
}

/// Draws the rule and its words at the right end, filling the width left in `ui`.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn draw_line(ui: &mut Ui, p: &theme::Palette, line: &Line) {
    let tone = line.tone.unwrap_or(p.ink_3);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &line.lead,
        0.0,
        egui::TextFormat::simple(theme::semibold_font(12.0), tone),
    );
    if !line.rest.is_empty() {
        job.append(
            &line.rest,
            0.0,
            egui::TextFormat::simple(FontId::proportional(12.0), p.ink_3),
        );
    }
    let galley = ui.painter().layout_job(job);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
    let name = format!("{}{}", line.lead, line.rest);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &name));
    let label_pos = egui::pos2(
        rect.right() - galley.size().x,
        rect.center().y - galley.size().y / 2.0,
    );
    let end = (label_pos.x - 10.0).max(rect.left());
    let y = rect.center().y;
    let ends = [egui::pos2(rect.left(), y), egui::pos2(end, y)];
    let stroke = Stroke::new(2.0, tone);
    match line.dash {
        None => {
            ui.painter().line_segment(ends, stroke);
        }
        Some((dash, gap)) => {
            ui.painter()
                .add(Shape::dashed_line(&ends, stroke, dash, gap));
        }
    }
    ui.painter().galley(label_pos, galley, p.ink_3);
}

/// Why `kind` is off for a pod on `context`, as the API's A11 verdict words, or `None` when the
/// control is offered. Reads the live flag through the API; decides nothing here.
fn refusal_for(api: &Api, context: &ContextId, kind: ChangeKind) -> Option<String> {
    match api.production_gate(context, kind) {
        ProductionVerdict::Allowed => None,
        ProductionVerdict::PullRequest => Some(format!(
            "{context} is production: {} goes through a pull request (A11).",
            kind.label()
        )),
        ProductionVerdict::Unsupported { reason } => Some(reason),
    }
}

/// The handoff's hover text (the mock's `handoffBtn` title).
const AI_HOVER: &str = "Ask in your AI CLI: start your own command-line AI tool in a terminal tab, with a kubeconfig for this context only";

/// The hover text of a pane button while the pod is first read (Wave 18, owner decision 4).
const AVAILABLE_ONCE_READ: &str = "Available once the pod has been read";

/// One header button (`.btn`) with an optional key hint chip (`kbd`). `danger` gives the red
/// text and outline. A disabled button keeps its style at half opacity.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn action(
    ui: &mut Ui,
    p: &theme::Palette,
    icon: &str,
    label: &str,
    key: Option<&str>,
    danger: bool,
    enabled: bool,
) -> Response {
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.5) };
    let ink = fade(if danger { p.bad } else { p.ink });
    let text =
        ui.painter()
            .layout_no_wrap(format!("{icon}  {label}"), FontId::proportional(13.0), ink);
    let hint = key.map(|k| {
        ui.painter()
            .layout_no_wrap(k.to_owned(), FontId::proportional(11.0), fade(p.ink_3))
    });
    let chip_w = hint.as_ref().map(|h| (h.size().x + 10.0).max(18.0));
    let width = 20.0 + text.size().x + chip_w.map_or(0.0, |w| 6.0 + w);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    let hovered = enabled && response.hovered();
    let fill = if hovered {
        if danger { p.bad_soft } else { p.sheet_2 }
    } else {
        p.sheet
    };
    // `.btn.danger`: the border is 40% red over the line colour.
    let border = if danger {
        p.line.lerp_to_gamma(p.bad, 0.4)
    } else {
        p.line_2
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(7),
        fade(fill),
        Stroke::new(1.0, fade(border)),
        egui::StrokeKind::Inside,
    );
    let mut x = rect.left() + 10.0;
    ui.painter().galley(
        egui::pos2(x, rect.center().y - text.size().y / 2.0),
        text.clone(),
        ink,
    );
    x += text.size().x + 6.0;
    if let (Some(hint), Some(w)) = (hint, chip_w) {
        let chip = Rect::from_min_size(egui::pos2(x, rect.center().y - 9.0), Vec2::new(w, 18.0));
        ui.painter().rect(
            chip,
            CornerRadius::same(4),
            fade(p.sheet_2),
            Stroke::new(1.0, fade(p.line)),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            egui::pos2(
                chip.center().x - hint.size().x / 2.0,
                chip.center().y - hint.size().y / 2.0,
            ),
            hint,
            fade(p.ink_3),
        );
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// The label of the Evict button and menu row: it asks first, so it ends in an ellipsis.
const EVICT_LABEL: &str = "Evict\u{2026}";
/// The label of the Delete button and menu row.
const DELETE_LABEL: &str = "Delete\u{2026}";
use egui_phosphor::regular::{DOTS_THREE, EJECT};

/// The Evict button: its own icon (eject). `off` is why it cannot act now (reading, or the A11
/// refusal on production). True when it was clicked.
fn evict_button(ui: &mut Ui, p: &theme::Palette, off: Option<&str>) -> bool {
    action(ui, p, EJECT, EVICT_LABEL, None, true, off.is_none())
        .on_hover_text(
            off.unwrap_or(
                "Evict: the pod is removed from its node through the eviction API; its controller recreates it elsewhere",
            ),
        )
        .clicked()
}

/// The More button: dots and a caret. Opens the menu of the actions that do not fit the narrow pane.
fn more_button(ui: &mut Ui, p: &theme::Palette, enabled: bool) -> Response {
    action(ui, p, DOTS_THREE, "More", None, false, enabled)
}

/// One row of the More menu. `off` is why it does nothing, or `None` when it acts.
fn menu_row(
    ui: &mut Ui,
    p: &theme::Palette,
    icon: &str,
    label: &str,
    danger: bool,
    off: Option<&str>,
) -> Response {
    let enabled = off.is_none();
    let ink = if danger { p.bad } else { p.ink };
    let ink = if enabled {
        ink
    } else {
        ink.gamma_multiply(0.5)
    };
    let text = RichText::new(format!("{icon}  {label}"))
        .size(13.0)
        .color(ink);
    let response = ui.add_enabled(
        enabled,
        Button::new(text)
            .frame(false)
            .min_size(Vec2::new(ui.available_width().max(240.0), 28.0))
            .wrap_mode(egui::TextWrapMode::Extend),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    match off {
        Some(why) => response.on_disabled_hover_text(why),
        None => response,
    }
}

/// A tab's content: inset like the header and no wider than the page's content column.
fn body(ui: &mut Ui, page: pane::Page, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(page.margin, 0))
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(page.max_width));
            content(ui);
        });
}

/// A pill of the given tone for the detail's sections.
pub(super) fn tone_pill(ui: &mut Ui, theme: &Theme, tone: PillTone, text: &str) {
    pill(ui, &theme.palette, tone, text);
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_metrics;
#[cfg(test)]
mod tests_w18;
#[cfg(test)]
mod tests_w19;
