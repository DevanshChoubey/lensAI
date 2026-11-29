//! The pod detail screen (`detailPane` in `design/mock/index.html`): a header with the pod's name,
//! status pill and actions, then the Overview, YAML, Events and Logs tabs.
//!
//! It is opened for one pod and owns what that costs: the one-shot reads of the pod and its YAML
//! (tickets, polled each frame, rule D1) and the watch of the pod's events. Dropping the screen
//! drops the watch and the tickets (rule D4); the app drops it on leaving the Pods screen and on
//! a context switch.
//!
//! Each read shows its own non-value state (see [`notice`]); a section is never empty because a
//! read failed (rule A1). The pod and YAML are snapshots, not live: the header says when they were
//! read (rule A2). Whatever the screen draws about the cluster comes from `lens-api` as given
//! (rule C5); it only chooses colours and words for display.
//!
//! The screen draws and reports: it returns [`PodDetailEvent`]s and changes nothing in the
//! cluster. A delete is the app's to route to the confirmation (rule A4).

mod events;
mod logs_tab;
mod notice;
mod overview;
mod yaml;

use super::logs::LogsView;
use super::pill::{PillTone, pill, pod_tone};
use crate::shell::{ClockZone, ContextView, format_hms};
use crate::theme::{self, Theme};
use egui::{
    Button, Color32, CornerRadius, FontId, Frame, Label, Margin, Rect, Response, RichText,
    ScrollArea, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType,
};
use lens_api::{Api, Ticket, TicketPoll, Watch};
use lens_core::{
    ContextId, EventRow, Freshness, NamespaceScope, ObjectRef, PodDetail, QueryResult,
    ResourceKind, age_since,
};
use std::time::SystemTime;

/// The widest the screen draws, as in the mock (`max-width:900px`).
const MAX_WIDTH: f32 = 900.0;

/// Why a button that is not built yet is dimmed.
const NOT_BUILT: &str = "Not built yet";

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
    /// Show this container's logs.
    OpenLogs {
        /// The container's name.
        container: String,
    },
    /// Go back to the Pods list (the crumb or Esc).
    Close,
}

/// The tabs, in the mock's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    /// Status, containers, conditions, labels and annotations.
    Overview,
    /// The pod as YAML, read only.
    Yaml,
    /// Events about the pod.
    Events,
    /// The pod's log, streamed (the logs view).
    Logs,
}

impl DetailTab {
    /// Every tab, in order.
    pub const ALL: [Self; 4] = [Self::Overview, Self::Yaml, Self::Events, Self::Logs];

    /// The tab's title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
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
    /// Where the YAML's lines are, worked out once when it arrives.
    yaml_lines: yaml::Lines,
    events: Watch<EventRow>,
    events_since: SystemTime,
    tab: DetailTab,
    /// The log stream, alive only while the Logs tab is shown (rule D4).
    logs: Option<LogsView>,
    /// The container the next log stream starts with, when the user asked for one.
    logs_container: Option<String>,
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
            yaml_lines: yaml::Lines::default(),
            events,
            events_since: now,
            tab: DetailTab::Overview,
            logs: None,
            logs_container: None,
            target,
        }
    }

    /// The pod this screen is about.
    pub fn target(&self) -> &ObjectRef {
        &self.target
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

    /// Reads the pod and its YAML again. What was shown is replaced by "reading", not kept: it
    /// would be a snapshot that is about to be older (rule A2). The events watch keeps running.
    pub fn refresh(&mut self, api: &Api) {
        let context = &self.target.context;
        if let Some(namespace) = &self.target.namespace {
            self.pod = Read::start(api.get_pod(context, namespace, &self.target.name));
        }
        self.yaml = Read::start(api.get_yaml(&self.target));
        self.yaml_lines = yaml::Lines::default();
    }

    fn poll(&mut self) {
        self.pod.poll();
        self.yaml.poll();
        if self.yaml_lines.is_empty()
            && let ReadState::Done(QueryResult::Value(snapshot)) = &self.yaml.state
        {
            self.yaml_lines = yaml::Lines::of(&snapshot.value);
        }
    }

    /// Draws the screen into `ui` and returns what the user asked for.
    pub fn show(&mut self, ui: &mut Ui, view: &DetailView<'_>, api: &Api) -> Vec<PodDetailEvent> {
        self.poll();
        let mut events = Vec::new();
        // The keys (Esc, L, Y) are rows of the keymap table; this screen only says what they do.
        for action in crate::keymap::take(ui.ctx(), &[crate::keymap::Scope::PodDetail]) {
            match action {
                crate::keymap::Action::Back => events.push(PodDetailEvent::Close),
                crate::keymap::Action::OpenLogs => self.open_logs(&mut events),
                crate::keymap::Action::ShowYaml => self.tab = DetailTab::Yaml,
                crate::keymap::Action::OpenPalette
                | crate::keymap::Action::OpenKeymap
                | crate::keymap::Action::ToggleTheme
                | crate::keymap::Action::SwitchContext(_)
                | crate::keymap::Action::Go(_)
                | crate::keymap::Action::Up
                | crate::keymap::Action::Down
                | crate::keymap::Action::Open
                | crate::keymap::Action::FocusFilter
                | crate::keymap::Action::DeleteSelected
                | crate::keymap::Action::CloseDetail
                | crate::keymap::Action::Close => {}
            }
        }
        let theme = view.theme;
        let context = view.context.map_or("this context", |c| c.name.as_str());
        ui.add_space(18.0);
        Frame::new()
            .inner_margin(Margin::symmetric(24, 0))
            .show(ui, |ui| {
                ui.set_max_width(MAX_WIDTH);
                self.title(ui, view, context, &mut events);
                ui.add_space(8.0);
                if self.snapshot_line(ui, view) {
                    self.refresh(api);
                }
                ui.add_space(10.0);
                self.head(ui, view, context, &mut events);
                self.tab_bar(ui, &theme);
            });
        self.drop_logs_unless_shown();
        match self.tab {
            // The scroll area spans the content slot, so its bar sits at the slot's right edge
            // and not in the middle of the page; the content keeps its own maximum width.
            DetailTab::Overview => {
                ScrollArea::vertical()
                    .id_salt("pod-detail-overview")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        body(ui, |ui| {
                            overview::show(ui, view, context, &self.pod, &mut events);
                        });
                    });
            }
            DetailTab::Yaml => body(ui, |ui| {
                yaml::show(ui, view, context, &self.yaml, &self.yaml_lines);
            }),
            DetailTab::Events => body(ui, |ui| {
                events::show(
                    ui,
                    view,
                    context,
                    &self.events,
                    &self.target,
                    self.events_since,
                );
            }),
            DetailTab::Logs => self.show_logs(ui, view, context, api),
        }
        events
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

    /// The crumb (the way back), then the pod's name with the context chip (`.crumb`, `h1`).
    fn title(
        &self,
        ui: &mut Ui,
        view: &DetailView<'_>,
        context: &str,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let p = view.theme.palette;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let back = ui
                .add(
                    Label::new(RichText::new("Pods").size(12.0).color(p.info))
                        .selectable(false)
                        .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            back.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Back to Pods"));
            if back.clicked() {
                events.push(PodDetailEvent::Close);
            }
            ui.label(RichText::new("/").size(12.0).color(p.ink_3));
            if let Some(namespace) = &self.target.namespace {
                ui.label(RichText::new(namespace).size(12.0).color(p.ink_3));
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add(
                Label::new(
                    RichText::new(&self.target.name)
                        .font(theme::semibold_font(20.0))
                        .color(p.ink),
                )
                .selectable(false)
                .wrap_mode(egui::TextWrapMode::Extend),
            );
            Frame::new()
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(8, 1))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if let Some(color) = view.context.map(|c| c.color) {
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().rect_filled(dot, 2, color);
                    }
                    ui.label(RichText::new(context).size(12.0).color(p.ink_2));
                });
        });
    }

    /// The freshness line (`.tide`): a rule across, "Snapshot, read 12s ago" at its right end in
    /// the snapshot tone, and a small Refresh button after it. True when Refresh was clicked.
    fn snapshot_line(&self, ui: &mut Ui, view: &DetailView<'_>) -> bool {
        let p = view.theme.palette;
        let line = match &self.pod.state {
            ReadState::Pending => Line::quiet("Reading the pod", ""),
            ReadState::Lost
            | ReadState::Done(QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
                Line::quiet("Not read", "")
            }
            ReadState::Done(QueryResult::Value(snapshot)) => {
                freshness_line(snapshot.freshness, view)
            }
        };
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
        self.actions(ui, view, events);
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
            ui.label(bold(context));
        });
    }

    /// The status pill and "0/1 ready, 17 restarts, 52m", from the row `lens-api` sent.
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
                            "{}/{} ready, {} restarts, {age}",
                            row.ready.ready, row.ready.total, row.restarts
                        ))
                        .color(p.ink_3),
                    );
                });
            }
            ReadState::Pending => {
                ui.label(RichText::new("Status not read yet").color(p.ink_3));
            }
            ReadState::Lost
            | ReadState::Done(QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
                ui.label(RichText::new("Status not read").color(p.ink_3));
            }
        }
    }

    /// The actions. Logs, Edit (the YAML tab for now) and Delete are real; Shell, Forward and
    /// Evict are in the mock and not built, so they are dimmed.
    fn actions(&mut self, ui: &mut Ui, view: &DetailView<'_>, events: &mut Vec<PodDetailEvent>) {
        let p = view.theme.palette;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if action(ui, &p, theme::icons::SCROLL, "Logs", Some("L"), false, true).clicked() {
                self.open_logs(events);
            }
            for (icon, label, key) in [
                (theme::icons::TERMINAL_WINDOW, "Shell", "S"),
                (theme::icons::PLUGS_CONNECTED, "Forward", "F"),
            ] {
                action(ui, &p, icon, label, Some(key), false, false).on_hover_text(NOT_BUILT);
            }
            if action(
                ui,
                &p,
                theme::icons::PENCIL_SIMPLE,
                "Edit",
                Some("Y"),
                false,
                true,
            )
            .on_hover_text("Shows the YAML. Editing arrives later.")
            .clicked()
            {
                self.tab = DetailTab::Yaml;
            }
            // Evict has no `ResourceKind` action yet; Delete is the one destructive action built.
            action(
                ui,
                &p,
                theme::icons::ARROW_SQUARE_OUT,
                "Evict",
                None,
                true,
                false,
            )
            .on_hover_text(NOT_BUILT);
            if action(ui, &p, theme::icons::TRASH, "Delete", None, true, true).clicked() {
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
/// read is a snapshot: dotted, in the snapshot tone, never "Live".
fn freshness_line(freshness: Freshness, view: &DetailView<'_>) -> Line {
    match freshness {
        Freshness::Snapshot { at } => Line::quiet(
            "Snapshot",
            &format!(", read {} ago", age_since(at, view.now)),
        ),
        Freshness::Live => Line {
            lead: "Live".to_owned(),
            rest: String::new(),
            tone: Some(view.theme.palette.ok),
            dash: None,
        },
        Freshness::Stale { since } => Line {
            lead: format!("Stale since {}", format_hms(since, view.zone)),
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

/// A tab's content: inset like the header and no wider than the mock's content column.
fn body(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(24, 0))
        .show(ui, |ui| {
            ui.set_max_width(MAX_WIDTH);
            content(ui);
        });
}

/// A pill of the given tone for the detail's sections.
pub(super) fn tone_pill(ui: &mut Ui, theme: &Theme, tone: PillTone, text: &str) {
    pill(ui, &theme.palette, tone, text);
}

/// Rounded frame for a card in a section (`.ctr`).
pub(super) fn card_frame(theme: &Theme) -> Frame {
    Frame::new()
        .fill(theme.palette.sheet)
        .stroke(Stroke::new(1.0, theme.palette.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(12, 10))
}

#[cfg(test)]
mod tests;
