//! The Metrics tab of a node, a Deployment, a `StatefulSet`, a `DaemonSet` and a claim (Wave 17,
//! `objmet` in the mock): "Now" on top (metrics-server, or the claim's spec), then "History"
//! from the context's Prometheus with the same range picker and source states as the pod tab.
//! A chart is drawn only from an answer; anything else says what it is and that it is not zero
//! (rule A1).

use super::MetricsEvent;
use super::card::{CardInput, Unanswered, cached_notice, unanswered};
use super::loading::{self, Loading};
use super::object_charts::{
    Drawn, PairAsk, answer_for, cached_age, node_model, pair_model, workload_model,
};
use super::reread::{self, Rereading};
use super::source::{SourceInput, source_state};
use super::words::{
    chart_rows, chart_words, exporter_word, figure, gaps_notice_for, now_title, partial_notes,
    range_label, sampled_line_cached, share_source_lines, shared_source_note, source_words,
    ticks_for, via_words,
};
use crate::screens::charts::{self, ChartBody, ChartSpec};
use crate::screens::notice::{NoticeTone, notice};
use crate::screens::settings::widgets::{self, Item, Tone};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{Rect, RichText, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use kubecortex_api::{
    Api, LineLabel, NODE_CHARTS, ObjectBody, ObjectHistory, PVC_CHARTS, RangeReply, Started,
    Ticket, TicketPoll, WORKLOAD_CHARTS,
};
use kubecortex_core::{
    ClaimPhase, MetricQuery, MetricRange, MetricUnit, MetricsSourceView, NodeNow, ObjectRef,
    PodOwnerKind, PodPhase, PrometheusEndpoint, PvcFacts, QueryResult, ResourceKind, WorkloadNow,
    WorkloadOwners, WorkloadPod,
};
use std::time::{Duration, SystemTime};

/// The tabs of an object detail: Overview, and Metrics and History where the kind has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ObjectTab {
    /// What the detail showed before Wave 17.
    #[default]
    Overview,
    /// "Now" and "History".
    Metrics,
    /// What the app saw the object change (Wave 37).
    History,
    /// Hop by hop from the rule or address down to ready pods (Wave 38).
    Path,
}

impl ObjectTab {
    fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Metrics => "Metrics",
            Self::History => "History",
            Self::Path => "Path",
        }
    }
}

/// `.subtabs` with Overview and Metrics, the selected one underlined (as the pod detail's).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn tab_bar(ui: &mut Ui, theme: &Theme, tab: &mut ObjectTab, tabs: &[ObjectTab]) {
    let p = theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for each in tabs.iter().copied() {
            let selected = each == *tab;
            let galley = ui.painter().layout_no_wrap(
                each.title().to_owned(),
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
                    format!("{} tab", each.title()),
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
                *tab = each;
            }
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    });
    ui.add_space(10.0);
}

/// What the tab is about; each detail screen names its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Subject {
    /// A node.
    Node,
    /// A Deployment, `StatefulSet` or `DaemonSet`.
    Workload,
    /// A `PersistentVolumeClaim`.
    Claim,
}

impl Subject {
    /// When the object came to be, from its creation time, and what a leading run after it is
    /// called: the node joined, the workload's first pod started, the volume was bound. Without
    /// a creation time a leading run reads "the source has nothing older".
    pub(crate) fn started(self, created: Option<SystemTime>) -> Option<Started> {
        let reason = match self {
            Self::Node => kubecortex_api::StartReason::NodeJoined,
            Self::Workload => kubecortex_api::StartReason::FirstPodStarted,
            Self::Claim => kubecortex_api::StartReason::VolumeBound,
        };
        created.map(|at| Started {
            at_millis: super::words::millis_of(at),
            reason,
        })
    }
}

/// "Now", as far as it got.
enum Now {
    Node(Ticket<NodeNow>),
    Workload(Ticket<WorkloadNow>),
    Claim(Ticket<QueryResult<PvcFacts>>),
    NodeDone(NodeNow),
    WorkloadDone(WorkloadNow),
    ClaimDone(QueryResult<PvcFacts>),
    Lost,
}

/// The history of one range from one source, as far as it got.
enum History {
    /// Asked, not answered.
    Pending {
        ticket: Ticket<ObjectHistory>,
        /// When the range query was sent, by the injected clock (the label counts from it).
        since: SystemTime,
        /// What the same question had drawn before it was asked again, kept on screen until the
        /// new answer lands (a read again of the same range, never a new range or source).
        kept: Option<Box<ObjectHistory>>,
    },
    /// The request stopped before it answered. A re-read of the same range keeps what was drawn
    /// before it (`kept`); a first read has nothing to keep.
    Lost {
        /// The answer that was on screen when the re-read was asked.
        kept: Option<Box<ObjectHistory>>,
    },
    Done(Box<ObjectHistory>),
}

/// The tab's state for the open object. A new object starts it again.
pub(crate) struct ObjectMetricsTab {
    target: Option<ObjectRef>,
    range: MetricRange,
    now: Option<Now>,
    asked: Option<(PrometheusEndpoint, MetricRange)>,
    /// Read again was pressed: ask the same question again, keeping what it drew.
    reread: bool,
    history: Option<History>,
    /// A workload's Traffic section (Wave 38).
    traffic: super::traffic::TrafficSection,
}

impl Default for ObjectMetricsTab {
    fn default() -> Self {
        Self {
            target: None,
            range: MetricRange::Hour1,
            now: None,
            asked: None,
            reread: false,
            history: None,
            traffic: super::traffic::TrafficSection::default(),
        }
    }
}

impl std::fmt::Debug for ObjectMetricsTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObjectMetricsTab")
            .field("target", &self.target)
            .field("range", &self.range)
            .finish_non_exhaustive()
    }
}

/// A copy asks again: tickets are not shared, and the history cache answers a repeat at once.
impl Clone for ObjectMetricsTab {
    fn clone(&self) -> Self {
        Self {
            target: None,
            range: self.range,
            now: None,
            asked: None,
            reread: false,
            history: None,
            traffic: super::traffic::TrafficSection::default(),
        }
    }
}

/// Everything the tab draws from this frame.
pub(crate) struct ObjectInput<'a> {
    /// The theme.
    pub(crate) theme: &'a Theme,
    /// The zone times are shown in.
    pub(crate) zone: ClockZone,
    /// The frame's time.
    pub(crate) now: SystemTime,
    /// The engine.
    pub(crate) api: &'a Api,
    /// The node, workload or claim.
    pub(crate) target: &'a ObjectRef,
    /// What it is.
    pub(crate) subject: Subject,
    /// The context's name as shown.
    pub(crate) context_name: &'a str,
    /// Where the data starts for a reason the tab knows (the node joined then).
    pub(crate) started: Option<Started>,
    /// Extra "now" figures from the API watch ("Pods 23"), for a node.
    pub(crate) pods_now: Option<String>,
}

impl ObjectMetricsTab {
    /// Draws the tab. The first draw on an object asks for detection, "now" and history.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        input: &ObjectInput<'_>,
        events: &mut Vec<MetricsEvent>,
    ) {
        let subject = input.subject;
        if self.target.as_ref() != Some(input.target) {
            *self = Self {
                target: Some(input.target.clone()),
                range: self.range,
                ..Self::default()
            };
        }
        let api = input.api;
        let context = &input.target.context;
        if self.now.is_none() {
            api.metrics_open(context);
            self.now = Some(ask_now(api, subject, input.target));
        }
        self.poll_now();
        let source = api.metrics_source(context);
        self.ask_history(api, subject, input.target, &source);
        self.poll_history();
        if source.checking
            || matches!(self.history, Some(History::Pending { .. }))
            || matches!(
                self.now,
                Some(Now::Node(_) | Now::Workload(_) | Now::Claim(_))
            )
        {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let theme = input.theme;
        self.now_line(ui, input);
        ui.add_space(14.0);
        if subject == Subject::Workload {
            self.traffic.show(
                ui,
                &super::traffic::TrafficInput {
                    theme,
                    zone: input.zone,
                    api,
                    target: input.target,
                    context_name: input.context_name,
                },
                &source,
                events,
            );
            ui.add_space(14.0);
        }
        let charts = source.can_query();
        history_title(ui, input, &source, charts);
        if charts {
            self.range_picker(ui, theme);
        }
        ui.add_space(8.0);
        if charts {
            self.charts(ui, input, subject, &source, events);
        } else {
            let subject_words = match subject {
                Subject::Node => "this node",
                Subject::Workload => "this workload",
                Subject::Claim => "this claim",
            };
            source_state(
                ui,
                &SourceInput {
                    theme,
                    zone: input.zone,
                    context_name: input.context_name,
                    context,
                    subject: subject_words,
                },
                &source,
                self.now_known(),
                events,
            );
        }
    }

    fn now_known(&self) -> bool {
        matches!(
            self.now,
            Some(
                Now::NodeDone(NodeNow::Sample { .. })
                    | Now::WorkloadDone(WorkloadNow::Total { .. })
            )
        )
    }

    fn poll_now(&mut self) {
        let next = match &mut self.now {
            Some(Now::Node(ticket)) => match ticket.poll() {
                TicketPoll::Pending => return,
                TicketPoll::Ready(now) => Now::NodeDone(now),
                TicketPoll::Lost => Now::Lost,
            },
            Some(Now::Workload(ticket)) => match ticket.poll() {
                TicketPoll::Pending => return,
                TicketPoll::Ready(now) => Now::WorkloadDone(now),
                TicketPoll::Lost => Now::Lost,
            },
            Some(Now::Claim(ticket)) => match ticket.poll() {
                TicketPoll::Pending => return,
                TicketPoll::Ready(facts) => Now::ClaimDone(facts),
                TicketPoll::Lost => Now::Lost,
            },
            Some(Now::NodeDone(_) | Now::WorkloadDone(_) | Now::ClaimDone(_) | Now::Lost)
            | None => return,
        };
        self.now = Some(next);
    }

    fn ask_history(
        &mut self,
        api: &Api,
        subject: Subject,
        target: &ObjectRef,
        source: &MetricsSourceView,
    ) {
        if !source.can_query() {
            return;
        }
        let Some(endpoint) = source.endpoint.clone() else {
            return;
        };
        let key = (endpoint, self.range);
        let same = self.asked.as_ref() == Some(&key);
        if same && !self.reread {
            return;
        }
        // Only the same question asked again keeps what it drew; a new range or source is a new
        // question and shows the skeleton (Wave 18).
        // Only an answer that says when it was read can be kept: the marker names that time.
        let kept = if same {
            self.take_drawn().filter(|h| h.read_at.is_some())
        } else {
            None
        };
        self.reread = false;
        let ticket = match subject {
            Subject::Node => api.node_metrics_history(&target.context, &target.name, self.range),
            Subject::Workload => api.workload_metrics_history(target, self.range),
            Subject::Claim => api.pvc_metrics_history(target, self.range),
        };
        // The label counts from here, where the query is sent.
        let since = api.now();
        self.history = ticket.map(|ticket| History::Pending {
            ticket,
            since,
            kept,
        });
        self.asked = Some(key);
    }

    /// The answer on screen, when there is one (an answer, or one kept through a read again).
    fn take_drawn(&mut self) -> Option<Box<ObjectHistory>> {
        match self.history.take() {
            Some(History::Done(history)) => Some(history),
            Some(History::Pending { kept, .. } | History::Lost { kept }) => kept,
            None => None,
        }
    }

    fn poll_history(&mut self) {
        if let Some(History::Pending { ticket, .. }) = &mut self.history {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(history) => {
                    self.history = Some(History::Done(Box::new(history)));
                }
                TicketPoll::Lost => {
                    let kept = self.take_drawn();
                    self.history = Some(History::Lost { kept });
                }
            }
        }
    }

    fn now_line(&self, ui: &mut Ui, input: &ObjectInput<'_>) {
        let theme = input.theme;
        let muted = |ui: &mut Ui, text: &str| now_muted(ui, theme, text);
        match &self.now {
            None | Some(Now::Node(_) | Now::Workload(_)) => muted(ui, "Reading metrics-server"),
            Some(Now::Claim(_)) => muted(ui, "Reading the claim"),
            Some(Now::Lost) => muted(
                ui,
                "Now: not read (the request stopped before it answered).",
            ),
            Some(Now::NodeDone(now)) => node_now(ui, input, now),
            Some(Now::WorkloadDone(now)) => workload_now(ui, input, now),
            Some(Now::ClaimDone(facts)) => claim_now(ui, input, facts),
        }
    }

    fn range_picker(&mut self, ui: &mut Ui, theme: &Theme) {
        let items: Vec<Item<'_>> = MetricRange::ALL
            .iter()
            .map(|r| Item {
                label: range_label(*r),
                pressed: *r == self.range,
                off: None,
            })
            .collect();
        if let Some(index) = widgets::seg_items(ui, theme, &items, None)
            && let Some(range) = MetricRange::ALL.get(index)
        {
            self.range = *range;
        }
    }

    fn charts(
        &mut self,
        ui: &mut Ui,
        input: &ObjectInput<'_>,
        subject: Subject,
        source: &MetricsSourceView,
        events: &mut Vec<MetricsEvent>,
    ) {
        let theme = input.theme;
        match &self.history {
            None => self.loading(ui, input, subject, None),
            Some(History::Pending {
                since, kept: None, ..
            }) => self.loading(ui, input, subject, Some(*since)),
            Some(History::Pending {
                since,
                kept: Some(drawn),
                ..
            }) => {
                // The same range read again: what was drawn stays until the new answer lands,
                // under one marker that says a read is in flight (decision 10).
                let (since, drawn) = (*since, drawn.clone());
                if let Some(read_at) = drawn.read_at {
                    reread::marker(
                        ui,
                        &Rereading {
                            theme,
                            zone: input.zone,
                            now: input.now,
                            read_at,
                            since,
                        },
                    );
                }
                self.draw_kept(ui, input, subject, source, &drawn, events);
            }
            Some(History::Lost { kept: Some(drawn) }) => {
                // A lost re-read keeps the charts, which are still true for their time
                // (decision 11).
                let drawn = drawn.clone();
                if let Some(read_at) = drawn.read_at
                    && reread::lost(ui, theme, input.zone, read_at)
                {
                    input.api.metrics_read_again(&input.target.context);
                    self.reread = true;
                }
                self.draw_kept(ui, input, subject, source, &drawn, events);
            }
            Some(History::Lost { kept: None }) => {
                let mut again = false;
                notice(
                    ui,
                    theme,
                    NoticeTone::Bad,
                    "History was not read",
                    "The request stopped before Prometheus answered. Nothing is drawn.",
                    |ui| {
                        again = widgets::button(ui, theme, "Read again", None, Tone::Plain, None)
                            .clicked();
                    },
                );
                if again {
                    self.reread = true;
                }
            }
            Some(History::Done(history)) => {
                let history = history.clone();
                let draw = Answered {
                    input,
                    subject,
                    source,
                    range: self.range,
                };
                if draw.body(ui, &history, false, events) {
                    input.api.metrics_read_again(&input.target.context);
                    self.reread = true;
                }
            }
        }
    }

    /// The charts as they were last read, without the cached notice (the marker or the lost
    /// notice above them says what is going on).
    fn draw_kept(
        &self,
        ui: &mut Ui,
        input: &ObjectInput<'_>,
        subject: Subject,
        source: &MetricsSourceView,
        drawn: &ObjectHistory,
        events: &mut Vec<MetricsEvent>,
    ) {
        let draw = Answered {
            input,
            subject,
            source,
            range: self.range,
        };
        draw.body(ui, drawn, true, events);
    }

    /// The charts as skeletons: asked, not answered (Wave 18).
    fn loading(
        &self,
        ui: &mut Ui,
        input: &ObjectInput<'_>,
        subject: Subject,
        since: Option<SystemTime>,
    ) {
        let queries = drawn_queries(subject);
        loading::show(
            ui,
            &Loading {
                theme: input.theme,
                zone: input.zone,
                now: input.now,
                since,
                range: self.range,
                queries,
                per_row: if queries.len() == 4 { 2 } else { queries.len() },
            },
        );
    }
}

/// What a detail screen opens its Metrics tab on.
pub(crate) struct Open<'a> {
    /// The engine.
    pub(crate) api: &'a Api,
    /// The node, workload or claim.
    pub(crate) target: ObjectRef,
    /// What it is.
    pub(crate) subject: Subject,
    /// Where the data starts for a reason the screen knows.
    pub(crate) started: Option<Started>,
    /// Extra "now" figures from the API watch, for a node.
    pub(crate) pods_now: Option<String>,
}

impl ObjectMetricsTab {
    /// Draws the tab inside a detail pane, its asks becoming the app's requests.
    pub(crate) fn show_in(
        &mut self,
        ui: &mut Ui,
        ctx: &crate::shell::ContentCtx<'_>,
        open: Open<'_>,
        out: &mut Vec<crate::screens::Request>,
    ) {
        let input = ObjectInput {
            theme: &ctx.theme,
            zone: ctx.view.zone,
            now: ctx.view.now,
            api: open.api,
            target: &open.target,
            subject: open.subject,
            context_name: ctx.context().map_or("this context", |c| c.name.as_str()),
            started: open.started,
            pods_now: open.pods_now,
        };
        let mut events = Vec::new();
        self.show(ui, &input, &mut events);
        out.extend(events.into_iter().map(crate::screens::Request::Metrics));
    }
}

/// The Metrics tab's room in a detail pane whose sections set no item spacing: the pane's
/// margins, and `spacing` back.
pub(crate) fn pane_body(ui: &mut Ui, spacing: Vec2, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(16, 6))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = spacing;
            add(ui);
        });
}

/// The tab bar inside a detail pane, under the head.
pub(crate) fn pane_tabs(ui: &mut Ui, theme: &Theme, tab: &mut ObjectTab, tabs: &[ObjectTab]) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(16, 0))
        .show(ui, |ui| tab_bar(ui, theme, tab, tabs));
}

fn ask_now(api: &Api, subject: Subject, target: &ObjectRef) -> Now {
    match subject {
        Subject::Node => Now::Node(api.node_usage_now(&target.context, &target.name)),
        Subject::Workload => Now::Workload(api.workload_usage_now(target)),
        Subject::Claim => Now::Claim(api.pvc_facts(target)),
    }
}

/// "History" and, when the source can be asked, "Source: Prometheus ns/svc, via ...".
fn history_title(ui: &mut Ui, input: &ObjectInput<'_>, source: &MetricsSourceView, charts: bool) {
    let theme = input.theme;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("History")
                .font(theme::semibold_font(13.0))
                .color(theme.palette.ink),
        );
        if charts && let Some(endpoint) = &source.endpoint {
            ui.label(
                RichText::new(format!(
                    "Source: Prometheus {}, {}",
                    source_words(endpoint),
                    via_words(source, input.zone)
                ))
                .size(12.0)
                .color(theme.palette.ink_3),
            );
        }
    });
}

fn millicores(value: u64) -> String {
    MetricUnit::Millicores.format(i64::try_from(value).unwrap_or(i64::MAX))
}

fn phase_word(phase: &PodPhase) -> &str {
    match phase {
        PodPhase::Pending => "Pending",
        PodPhase::Running => "Running",
        PodPhase::Succeeded => "Succeeded",
        PodPhase::Failed => "Failed",
        PodPhase::Unknown => "Unknown",
        PodPhase::Other(text) => text,
    }
}

const NO_METRICS_SERVER: &str = "CPU and memory now: unknown. This cluster has no metrics server \
     (metrics.k8s.io is not served). History below comes from Prometheus and is not used as a \
     \"now\" figure.";

/// A "Now" row that holds only words (nothing read, unknown, not read).
fn now_muted(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.horizontal_wrapped(|ui| {
        now_title(ui, theme);
        ui.label(RichText::new(text).color(theme.palette.ink_3));
    });
}

fn source_note(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(RichText::new(text).size(11.5).color(theme.palette.ink_3));
}

/// A node's "now": metrics-server's CPU and memory, then the pods from the API watch.
fn node_now(ui: &mut Ui, input: &ObjectInput<'_>, now: &NodeNow) {
    let theme = input.theme;
    match now {
        NodeNow::Sample {
            cpu_millis,
            memory_bytes,
            at,
        } => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                now_title(ui, theme);
                figure(ui, theme, "CPU now", &millicores(*cpu_millis));
                ui.add_space(16.0);
                figure(ui, theme, "Memory used now", &mebibytes_up(*memory_bytes));
                ui.add_space(16.0);
                source_note(
                    ui,
                    theme,
                    &format!(
                        "from metrics-server, sampled {} (memory: working set)",
                        format_hms(*at, input.zone)
                    ),
                );
            });
        }
        NodeNow::NoSample => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                now_title(ui, theme);
                figure(ui, theme, "CPU and memory now", "no sample");
                ui.add_space(16.0);
                source_note(ui, theme, "metrics-server has no sample for this node");
            });
        }
        NodeNow::NoMetricsServer => now_muted(ui, theme, NO_METRICS_SERVER),
        NodeNow::Unread(message) => now_muted(
            ui,
            theme,
            &format!("CPU and memory now: not read ({message})."),
        ),
    }
    if let Some(pods) = &input.pods_now {
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            figure(ui, theme, "Pods now", pods);
            ui.add_space(16.0);
            source_note(ui, theme, "from the API (pods watch), live");
        });
    }
}

/// Memory in whole MiB, rounded up (the mock's "Memory used now").
fn mebibytes_up(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    format!("{} MiB", bytes.div_ceil(MIB))
}

/// A workload's "now": the sum over all its pods, or no total and each pod's own figure.
fn workload_now(ui: &mut Ui, input: &ObjectInput<'_>, now: &WorkloadNow) {
    let theme = input.theme;
    let p = &theme.palette;
    let muted = |ui: &mut Ui, text: &str| now_muted(ui, theme, text);
    match now {
        WorkloadNow::Total {
            cpu_millis,
            memory_bytes,
            pods,
            at,
        } => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                now_title(ui, theme);
                figure(ui, theme, "CPU now", &millicores(*cpu_millis));
                ui.add_space(16.0);
                figure(ui, theme, "Memory now", &mebibytes_up(*memory_bytes));
                ui.add_space(16.0);
                let noun = if *pods == 1 { "pod" } else { "pods" };
                source_note(
                    ui,
                    theme,
                    &format!(
                        "sum over all {pods} {noun}, from metrics-server, sampled {}",
                        format_hms(*at, input.zone)
                    ),
                );
            });
        }
        WorkloadNow::NoTotal {
            missing,
            missing_phase,
            per_pod,
        } => {
            let each: Vec<String> = per_pod
                .iter()
                .map(|pod| {
                    format!(
                        "{} {}, {}",
                        pod.pod,
                        millicores(pod.cpu_millis),
                        mebibytes_up(pod.memory_bytes)
                    )
                })
                .collect();
            ui.horizontal_wrapped(|ui| {
                now_title(ui, theme);
                ui.label(
                    RichText::new(format!(
                        "No workload total now: {missing} has no metrics-server sample ({}). Per \
                         pod: {}.",
                        phase_word(missing_phase),
                        each.join("; ")
                    ))
                    .color(p.ink),
                );
            });
            source_note(ui, theme, "from metrics-server");
        }
        WorkloadNow::NoPods => muted(ui, "CPU and memory now: the workload has no pods now."),
        WorkloadNow::NoMetricsServer => muted(ui, NO_METRICS_SERVER),
        WorkloadNow::Unread(message) => {
            muted(ui, &format!("CPU and memory now: not read ({message})."));
        }
    }
}

/// A claim's "now": the requested size from its spec.
fn claim_now(ui: &mut Ui, input: &ObjectInput<'_>, facts: &QueryResult<PvcFacts>) {
    let theme = input.theme;
    match facts {
        QueryResult::Value(snapshot) => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                now_title(ui, theme);
                let requested = snapshot.value.requested.as_deref().unwrap_or("none");
                figure(ui, theme, "Requested", requested);
                ui.add_space(16.0);
                source_note(
                    ui,
                    theme,
                    "the claim's spec, from the API. metrics-server has no volume figures; use \
                     and capacity come from Prometheus, below.",
                );
            });
        }
        QueryResult::Unsupported { reason } => {
            now_muted(ui, theme, &format!("Requested: unknown ({reason})."));
        }
        QueryResult::Error(error) => {
            now_muted(
                ui,
                theme,
                &format!("Requested: not read ({}).", error.message),
            );
        }
    }
}

/// The charts a subject draws, in order (pairs are titled by their first query).
fn drawn_queries(subject: Subject) -> &'static [MetricQuery] {
    const PVC: [MetricQuery; 1] = [PVC_CHARTS[0]];
    match subject {
        Subject::Node => &NODE_CHARTS,
        Subject::Workload => &WORKLOAD_CHARTS,
        Subject::Claim => &PVC,
    }
}

fn spec<'a>(
    input: &ObjectInput<'_>,
    range: MetricRange,
    query: MetricQuery,
    source: String,
    notes: Vec<String>,
) -> ChartSpec<'a> {
    let (title, unit_note) = chart_words(query);
    ChartSpec {
        title,
        unit_note,
        source,
        notes,
        range_label: range_label(range),
        ticks: ticks_for(range),
        zone: input.zone,
    }
}

/// Draws an answered history.
struct Answered<'a> {
    input: &'a ObjectInput<'a>,
    subject: Subject,
    source: &'a MetricsSourceView,
    range: MetricRange,
}

impl Answered<'_> {
    /// Draws the answer. True when Read again was pressed on a cached result; `quiet` leaves the
    /// cached notice out, because a marker or a notice above says what the read is doing.
    fn body(
        &self,
        ui: &mut Ui,
        history: &ObjectHistory,
        quiet: bool,
        events: &mut Vec<MetricsEvent>,
    ) -> bool {
        let theme = self.input.theme;
        match &history.body {
            ObjectBody::Charts {
                charts,
                totals,
                owners,
            } => {
                let age = cached_age(history.read_at, history.cached, self.input.now);
                let again = !quiet
                    && age.is_some_and(|age| {
                        cached_notice(ui, theme, age, history.range.step_seconds())
                    });
                let models = self.models(charts, totals);
                self.gaps(ui, &models);
                if let Some((owners, pods)) = owners {
                    owner_note(ui, theme, self.input.target, owners, pods, charts);
                }
                self.grid(ui, &models, age, events);
                again
            }
            ObjectBody::NoVolume { phase } => {
                no_volume(ui, theme, &self.input.target.name, phase);
                false
            }
            ObjectBody::Unsupported { reason } => {
                // w06: every chart says why, as each chart of the mock does.
                let models: Vec<Drawn> = drawn_queries(self.subject)
                    .iter()
                    .map(|q| (*q, Err(Unanswered::Unsupported(reason.clone()))))
                    .collect();
                self.grid(ui, &models, None, events);
                false
            }
            ObjectBody::Unread { message } => {
                notice(
                    ui,
                    theme,
                    NoticeTone::Bad,
                    "History was not read",
                    &format!("{message}. Nothing is drawn."),
                    |_| {},
                );
                false
            }
        }
    }

    fn models(
        &self,
        charts: &[(MetricQuery, QueryResult<RangeReply>)],
        totals: &[(MetricQuery, QueryResult<RangeReply>)],
    ) -> Vec<Drawn> {
        let started = self.input.started;
        match self.subject {
            Subject::Node => NODE_CHARTS
                .iter()
                .map(|q| node_model(*q, answer_for(charts, *q), started))
                .collect(),
            Subject::Workload => WORKLOAD_CHARTS
                .iter()
                .map(|q| {
                    workload_model(*q, answer_for(charts, *q), answer_for(totals, *q), started)
                })
                .collect(),
            Subject::Claim => vec![pair_model(
                &PairAsk {
                    query: MetricQuery::VolumeUsedBytes,
                    answer: answer_for(charts, MetricQuery::VolumeUsedBytes),
                    prefix: "used",
                    dashed: false,
                },
                &PairAsk {
                    query: MetricQuery::VolumeCapacityBytes,
                    answer: answer_for(charts, MetricQuery::VolumeCapacityBytes),
                    prefix: "capacity",
                    dashed: true,
                },
                LineLabel::Whole,
                started,
                true,
            )],
        }
    }

    fn gaps(&self, ui: &mut Ui, models: &[Drawn]) {
        let input = self.input;
        let subject = match self.subject {
            Subject::Node => "this node",
            Subject::Workload => "this workload",
            Subject::Claim => "this volume claim",
        };
        if let Some(words) = models
            .iter()
            .find_map(|(_, m)| m.as_ref().ok())
            .and_then(|m| gaps_notice_for(m, ticks_for(self.range), input.zone, subject))
        {
            notice(
                ui,
                input.theme,
                NoticeTone::Warn,
                "Gaps in the data",
                &words,
                |_| {},
            );
            ui.add_space(8.0);
        }
    }

    fn grid(
        &self,
        ui: &mut Ui,
        models: &[Drawn],
        age: Option<u64>,
        events: &mut Vec<MetricsEvent>,
    ) {
        let input = self.input;
        let theme = input.theme;
        let ticks = ticks_for(self.range);
        // Two per row on the node (four charts), as the mock lays them out.
        let per_row = if models.len() == 4 { 2 } else { models.len() };
        // The sample line is said once under History; a chart from another source keeps its own
        // (Wave 19, U13).
        let lines: Vec<Option<String>> = models
            .iter()
            .map(|(query, model)| {
                model
                    .as_ref()
                    .ok()
                    .map(|m| sampled_line_cached(m, input.zone, Some(exporter_word(*query)), age))
            })
            .collect();
        let (shared, own) = share_source_lines(&lines);
        if let Some(shared) = &shared {
            shared_source_note(ui, theme, shared);
        }
        chart_rows(ui, models.len(), per_row, |ui, index| {
            let Some((query, model)) = models.get(index) else {
                return;
            };
            match model {
                Ok(model) => {
                    let notes = partial_notes(model, ticks, input.zone);
                    let line = own.get(index).cloned().unwrap_or_default();
                    let spec = spec(input, self.range, *query, line, notes);
                    charts::chart(ui, theme, &spec, &ChartBody::Model(model));
                }
                Err(why) => self.unanswered(ui, *query, why, events),
            }
        });
    }

    fn unanswered(
        &self,
        ui: &mut Ui,
        query: MetricQuery,
        why: &Unanswered,
        events: &mut Vec<MetricsEvent>,
    ) {
        let input = self.input;
        unanswered(
            ui,
            &CardInput {
                theme: input.theme,
                zone: input.zone,
                context: &input.target.context,
                source: self.source,
            },
            query,
            why,
            not_zero(self.subject, query, why),
            events,
        );
    }
}

/// What an Unsupported chart is not, and what still works (the mock's second line per state).
fn not_zero(subject: Subject, query: MetricQuery, why: &Unanswered) -> &'static str {
    let Unanswered::Unsupported(reason) = why else {
        return "This is not zero.";
    };
    match subject {
        Subject::Node if query == MetricQuery::PodCount => "This is not zero.",
        // The probe's words for series without the label (`ProbeVerdict::refusal`).
        Subject::Node if reason.starts_with("No node label") => {
            "This is not zero. A scrape config that copies the pod's node name into a node \
             label fixes it."
        }
        Subject::Node => "This is not zero. Pod count still comes from kube-state-metrics.",
        Subject::Workload => "This is not zero. Each pod's own Metrics tab still has its history.",
        Subject::Claim => {
            "This is not zero use. The claim's requested size is above, from the API."
        }
    }
}

/// "No volume yet": the claim is not bound, so the kubelet has nothing to report (v09); "No
/// volume" when it is Lost (o06).
fn no_volume(ui: &mut Ui, theme: &Theme, name: &str, phase: &ClaimPhase) {
    let p = &theme.palette;
    let (title, why) = match phase {
        ClaimPhase::Lost => (
            "No volume",
            format!(
                "{name} is Lost: its volume is gone, so the kubelet has nothing to report. This is \
             not zero use."
            ),
        ),
        ClaimPhase::Pending | ClaimPhase::Bound | ClaimPhase::Other(_) => (
            "No volume yet",
            format!(
                "{name} is {}: no volume is bound, so the kubelet has nothing to report. This is \
                 not zero use.",
                phase.as_str()
            ),
        ),
    };
    ui.vertical_centered(|ui| {
        ui.add_space(24.0);
        ui.label(
            RichText::new(title)
                .font(theme::semibold_font(16.0))
                .color(p.ink),
        );
        ui.add_space(6.0);
        ui.label(RichText::new(why).color(p.ink_3));
        ui.add_space(24.0);
    });
}

/// "Pods resolved through owner references: Deployment → `ReplicaSets` a, b → 2 pods, matched in
/// Prometheus by `kube_pod_owner`, never by name. ... No series: x (Pending, never ran)."
fn owner_note(
    ui: &mut Ui,
    theme: &Theme,
    workload: &ObjectRef,
    owners: &WorkloadOwners,
    pods: &[WorkloadPod],
    charts: &[(MetricQuery, QueryResult<RangeReply>)],
) {
    let count = pods.len();
    let noun = if count == 1 { "pod" } else { "pods" };
    let chain = match owners.owner_kind {
        PodOwnerKind::ReplicaSet => {
            let word = if owners.owners.len() == 1 {
                "ReplicaSet"
            } else {
                "ReplicaSets"
            };
            format!(
                "Deployment → {word} {} → {count} {noun}",
                owners.owners.join(", ")
            )
        }
        PodOwnerKind::StatefulSet | PodOwnerKind::DaemonSet => {
            format!("{} → {count} {noun}", owners.owner_kind.as_str())
        }
    };
    // Only a Deployment's pods come from ReplicaSets that can be gone.
    let gone = if workload.kind == ResourceKind::Deployment {
        " Pods of ReplicaSets that no longer exist are not counted."
    } else {
        ""
    };
    let silent: Vec<String> = pods
        .iter()
        .filter(|pod| !has_series(charts, &pod.name))
        .map(|pod| {
            let why = if pod.phase == PodPhase::Pending {
                "Pending, never ran"
            } else {
                phase_word(&pod.phase)
            };
            format!("{} ({why})", pod.name)
        })
        .collect();
    let silent = if silent.is_empty() {
        String::new()
    } else {
        format!(" No series: {}.", silent.join(", "))
    };
    ui.label(
        RichText::new(format!(
            "Pods resolved through owner references: {chain}, matched in Prometheus by \
             kube_pod_owner, never by name.{gone} Each header's workload total is the \
             workload's own query, not a sum of the lines drawn.{silent}"
        ))
        .size(11.5)
        .color(theme.palette.ink_3),
    );
    ui.add_space(8.0);
}

fn has_series(charts: &[(MetricQuery, QueryResult<RangeReply>)], pod: &str) -> bool {
    charts.iter().any(|(_, answer)| match answer {
        QueryResult::Value(reply) => {
            reply
                .value
                .answer
                .series
                .iter()
                .any(|s| s.labels.get("pod").is_some_and(|p| p == pod))
                || reply
                    .value
                    .dropped
                    .iter()
                    .any(|l| l.get("pod").is_some_and(|p| p == pod))
        }
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => false,
    })
}

/// Overview and Metrics: a node's tabs.
pub(crate) const OVERVIEW_METRICS: [ObjectTab; 2] = [ObjectTab::Overview, ObjectTab::Metrics];
/// A workload's or claim's tabs.
pub(crate) const WITH_HISTORY: [ObjectTab; 3] =
    [ObjectTab::Overview, ObjectTab::Metrics, ObjectTab::History];
/// The tabs of a kind that has history and no metrics.
pub(crate) const OVERVIEW_HISTORY: [ObjectTab; 2] = [ObjectTab::Overview, ObjectTab::History];

/// Overview, Path and History: Services and Ingresses (Wave 38).
pub(crate) const OVERVIEW_PATH_HISTORY: [ObjectTab; 3] =
    [ObjectTab::Overview, ObjectTab::Path, ObjectTab::History];
