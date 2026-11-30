//! The Metrics tab of the pod detail (Wave 16 phase 1, `w16PodMetrics` in the mock): "Now" from
//! metrics-server, then "History" from the context's Prometheus with the range picker and the
//! CPU, memory and restart charts. Detection runs the first time this tab is shown on a context
//! (not when the pod or the context opens). Every state of the source draws its own words; a
//! chart is drawn only from an answer, and an answer that is not a value says so (rule A1).

use super::{DetailView, PodDetailEvent, Read, ReadState};
use crate::screens::assistant::{NoticeTone, notice};
use crate::screens::charts::{self, ChartBody, ChartSpec, TickStyle, time_of};
use crate::screens::settings::widgets::{self, Item, Tone};
use crate::shell::{format_hm, format_hms};
use crate::theme::{self, Theme};
use egui::{RichText, Ui};
use lensai_api::{
    Api, ChartModel, GapKind, PodHistory, StartReason, Ticket, TicketPoll, build_chart,
};
use lensai_core::{
    ContextId, MetricQuery, MetricRange, MetricUnit, MetricsSourceStatus, MetricsSourceView,
    MetricsTransport, ObjectRef, PodDetail, PodUsage, PortForwardAccess, PrometheusEndpoint,
    QueryResult, UnreachableCause,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The width from which the three charts sit side by side (the expanded page).
const COLUMNS_FROM: f32 = 760.0;

/// The history of one range from one source, as far as it got.
enum History {
    /// Asked, not answered.
    Pending(Ticket<PodHistory>),
    /// The runtime stopped before it answered.
    Lost,
    /// The answer.
    Done(PodHistory),
}

/// The tab's state; alive while the detail screen is.
pub(super) struct MetricsTab {
    range: MetricRange,
    now: Option<Read<PodUsage>>,
    /// What the history was asked from, so a new source or range asks again.
    asked: Option<(PrometheusEndpoint, MetricRange)>,
    history: Option<History>,
}

impl Default for MetricsTab {
    fn default() -> Self {
        Self {
            range: MetricRange::Hour1,
            now: None,
            asked: None,
            history: None,
        }
    }
}

/// Everything the tab draws from this frame.
pub(super) struct TabInput<'a> {
    pub(super) view: &'a DetailView<'a>,
    pub(super) api: &'a Api,
    pub(super) target: &'a ObjectRef,
    pub(super) pod: &'a Read<PodDetail>,
    pub(super) context: &'a str,
}

/// The words of a range on the picker and in a chart's name.
pub(crate) fn range_label(range: MetricRange) -> &'static str {
    match range {
        MetricRange::Minutes15 => "15 m",
        MetricRange::Hour1 => "1 h",
        MetricRange::Hours6 => "6 h",
        MetricRange::Day1 => "24 h",
        MetricRange::Days7 => "7 d",
    }
}

/// A step as the source line says it: `15 s`, `90 s`, `6 m`, `1 h`.
pub(crate) fn step_text(seconds: u64) -> String {
    if seconds < 120 {
        format!("{seconds} s")
    } else if seconds >= 3600 && seconds.is_multiple_of(3600) {
        format!("{} h", seconds / 3600)
    } else if seconds.is_multiple_of(60) {
        format!("{} m", seconds / 60)
    } else {
        format!("{} m {} s", seconds / 60, seconds % 60)
    }
}

fn ticks_for(range: MetricRange) -> TickStyle {
    match range {
        MetricRange::Minutes15 | MetricRange::Hour1 | MetricRange::Hours6 => TickStyle::Clock,
        MetricRange::Day1 => TickStyle::DayClock,
        MetricRange::Days7 => TickStyle::Day,
    }
}

fn chart_words(query: MetricQuery) -> (&'static str, &'static str) {
    match query {
        MetricQuery::CpuUsage => ("CPU", "millicores"),
        MetricQuery::MemoryWorkingSet => ("Memory", "MiB, working set"),
        MetricQuery::Restarts => ("Restarts", "count"),
        MetricQuery::OomKills
        | MetricQuery::LastTerminatedReason
        | MetricQuery::NetRx
        | MetricQuery::NetTx
        | MetricQuery::FsRead
        | MetricQuery::FsWrite
        | MetricQuery::CpuUsed
        | MetricQuery::MemAvailable
        | MetricQuery::FsFree
        | MetricQuery::PodCount
        | MetricQuery::VolumeUsedBytes
        | MetricQuery::VolumeCapacityBytes => (query.wire(), ""),
    }
}

/// `monitoring/kube-prom-prometheus port 9090`.
pub(crate) fn service_words(endpoint: &PrometheusEndpoint) -> String {
    format!(
        "{}/{} port {}",
        endpoint.namespace, endpoint.service, endpoint.port
    )
}

/// How the source is reached, as the source lines say it.
pub(crate) fn via_words(view: &MetricsSourceView, zone: crate::shell::ClockZone) -> String {
    let Some(endpoint) = &view.endpoint else {
        return String::new();
    };
    match endpoint.transport {
        MetricsTransport::ServiceProxy => "via the API server proxy".to_owned(),
        MetricsTransport::PortForward => match (&view.forwarded, &view.port_forward_why) {
            (Some(forwarded), _) if forwarded.replaced.is_some() => {
                let moved = forwarded.replaced.as_ref().map_or_else(String::new, |r| {
                    format!(
                        "reconnected on its own at {}: {} restarted, so lensAI moved to {}, a \
                         ready pod behind the same Service",
                        format_hms(r.at, zone),
                        r.previous,
                        forwarded.pod
                    )
                });
                format!("via port-forward to {} ({moved})", forwarded.pod)
            }
            (_, Some(why)) => format!("via port-forward, chosen because {why}"),
            (_, None) => "via port-forward, chosen for this context".to_owned(),
        },
    }
}

impl MetricsTab {
    /// Draws the tab. The first draw on a context asks for detection and for "now".
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        input: &TabInput<'_>,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let api = input.api;
        let context = &input.target.context;
        if self.now.is_none() {
            api.metrics_open(context);
            self.now = Some(Read::start(api.pod_usage_now(input.target)));
        }
        if let Some(now) = &mut self.now {
            now.poll();
        }
        let source = api.metrics_source(context);
        self.ask_history(api, input.target, &source);
        self.poll_history();
        let waiting = source.checking
            || matches!(self.history, Some(History::Pending(_)))
            || self.now.as_ref().is_some_and(|n| n.ticket.is_some());
        if waiting {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let theme = &input.view.theme;
        section(ui, theme, "Now");
        self.now_line(ui, input);
        ui.add_space(14.0);
        let charts = source.can_query();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("History")
                    .font(theme::semibold_font(13.0))
                    .color(theme.palette.ink),
            );
            if charts && let Some(endpoint) = &source.endpoint {
                ui.label(
                    RichText::new(format!(
                        "Source: Prometheus {}/{}, {}",
                        endpoint.namespace,
                        endpoint.service,
                        via_words(&source, input.view.zone)
                    ))
                    .size(12.0)
                    .color(theme.palette.ink_3),
                );
            }
        });
        if charts {
            self.range_picker(ui, theme);
        }
        ui.add_space(8.0);
        if charts {
            self.charts(ui, input, &source, events);
        } else {
            source_state(ui, input, &source, self.now_known(), events);
        }
    }

    fn now_known(&self) -> bool {
        matches!(
            self.now.as_ref().map(|n| &n.state),
            Some(ReadState::Done(QueryResult::Value(_)))
        )
    }

    fn ask_history(&mut self, api: &Api, target: &ObjectRef, source: &MetricsSourceView) {
        if !source.can_query() {
            return;
        }
        let Some(endpoint) = source.endpoint.clone() else {
            return;
        };
        let key = (endpoint, self.range);
        if self.asked.as_ref() == Some(&key) {
            return;
        }
        self.history = api
            .pod_metrics_history(target, self.range)
            .map(History::Pending);
        self.asked = Some(key);
    }

    fn poll_history(&mut self) {
        if let Some(History::Pending(ticket)) = &mut self.history {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(history) => self.history = Some(History::Done(history)),
                TicketPoll::Lost => self.history = Some(History::Lost),
            }
        }
    }

    /// "CPU now 205m · Memory now 322 MiB · from metrics-server, sampled 07:59:40".
    fn now_line(&self, ui: &mut Ui, input: &TabInput<'_>) {
        let theme = &input.view.theme;
        let p = &theme.palette;
        let muted = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).color(p.ink_3));
        };
        match self.now.as_ref().map(|n| &n.state) {
            None | Some(ReadState::Pending) => muted(ui, "Reading metrics-server"),
            Some(ReadState::Lost) => muted(
                ui,
                "CPU and memory now: not read (the request stopped before it answered).",
            ),
            Some(ReadState::Done(QueryResult::Unsupported { .. })) => muted(
                ui,
                "CPU and memory now: unknown. This cluster has no metrics server \
                 (metrics.k8s.io is not served). History, when drawn, comes from Prometheus and \
                 is never used as a \"now\" figure.",
            ),
            Some(ReadState::Done(QueryResult::Error(error))) => muted(
                ui,
                &format!("CPU and memory now: not read ({}).", error.message),
            ),
            Some(ReadState::Done(QueryResult::Value(snapshot))) => {
                let usage = &snapshot.value;
                let cpu = i64::try_from(usage.cpu_millis).unwrap_or(i64::MAX);
                let memory = i64::try_from(usage.memory_bytes).unwrap_or(i64::MAX);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    figure(ui, theme, "CPU now", &MetricUnit::Millicores.format(cpu));
                    ui.add_space(16.0);
                    figure(ui, theme, "Memory now", &MetricUnit::Bytes.format(memory));
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new(format!(
                            "from metrics-server, sampled {}",
                            format_hms(usage.at, input.view.zone)
                        ))
                        .size(11.5)
                        .color(p.ink_3),
                    );
                });
            }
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
        input: &TabInput<'_>,
        source: &MetricsSourceView,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let theme = &input.view.theme;
        match &self.history {
            None | Some(History::Pending(_)) => {
                ui.label(
                    RichText::new(
                        "Nothing is drawn until Prometheus answers. An empty chart here is not \
                         zero.",
                    )
                    .color(theme.palette.ink_3),
                );
                ui.add_space(6.0);
                let now = input
                    .view
                    .now
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let end = self.range.aligned_end(now);
                let start = end.saturating_sub(self.range.seconds());
                let millis = |s: u64| i64::try_from(s).unwrap_or(0).saturating_mul(1000);
                let source_line = format!(
                    "asking Prometheus · step {}",
                    step_text(self.range.step_seconds())
                );
                columns(ui, 3, |ui, index| {
                    let query = lensai_api::POD_CHARTS
                        .get(index)
                        .copied()
                        .unwrap_or(MetricQuery::CpuUsage);
                    let (title, unit_note) = chart_words(query);
                    let spec = self.spec(input, title, unit_note, source_line.clone(), Vec::new());
                    charts::chart(
                        ui,
                        theme,
                        &spec,
                        &ChartBody::Loading {
                            start_millis: millis(start),
                            end_millis: millis(end),
                        },
                    );
                });
            }
            Some(History::Lost) => {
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
                    self.asked = None;
                }
            }
            Some(History::Done(history)) => {
                let history = history.clone();
                self.answered(ui, input, source, &history, events);
            }
        }
    }

    fn spec<'a>(
        &self,
        input: &TabInput<'_>,
        title: &'a str,
        unit_note: &'a str,
        source: String,
        notes: Vec<String>,
    ) -> ChartSpec<'a> {
        ChartSpec {
            title,
            unit_note,
            source,
            notes,
            range_label: range_label(self.range),
            ticks: ticks_for(self.range),
            zone: input.view.zone,
        }
    }

    fn answered(
        &self,
        ui: &mut Ui,
        input: &TabInput<'_>,
        source: &MetricsSourceView,
        history: &PodHistory,
        events: &mut Vec<PodDetailEvent>,
    ) {
        let theme = &input.view.theme;
        let (started, restarts) = match &input.pod.state {
            ReadState::Done(QueryResult::Value(snapshot)) => (
                snapshot.value.row.created.map(millis_of),
                Some(snapshot.value.row.restarts),
            ),
            ReadState::Pending | ReadState::Lost | ReadState::Done(_) => (None, None),
        };
        let models: Vec<(MetricQuery, Result<ChartModel, Unanswered>)> = history
            .charts
            .iter()
            .map(|(query, answer)| {
                let model = match answer {
                    QueryResult::Value(reply) => Ok(build_chart(*query, &reply.value, started)),
                    QueryResult::Unsupported { reason } => {
                        Err(Unanswered::Unsupported(reason.clone()))
                    }
                    QueryResult::Error(error) => Err(Unanswered::Error(error.message.clone())),
                };
                (*query, model)
            })
            .collect();
        if let Some(words) = models
            .iter()
            .find_map(|(_, m)| m.as_ref().ok())
            .and_then(|m| gaps_notice(m, ticks_for(self.range), input.view.zone))
        {
            notice(
                ui,
                theme,
                NoticeTone::Warn,
                "Gaps in the data",
                &words,
                |_| {},
            );
            ui.add_space(8.0);
        }
        columns(ui, models.len(), |ui, index| {
            let Some((query, model)) = models.get(index) else {
                return;
            };
            let (title, unit_note) = chart_words(*query);
            match model {
                Ok(model) => {
                    let spec = self.spec(
                        input,
                        title,
                        unit_note,
                        sampled_line(model, input.view.zone),
                        partial_notes(model, ticks_for(self.range), input.view.zone),
                    );
                    charts::chart(ui, theme, &spec, &ChartBody::Model(model));
                }
                Err(why) => unanswered(ui, input, source, *query, why, restarts, events),
            }
        });
    }
}

/// Why a chart has no model.
enum Unanswered {
    Unsupported(String),
    Error(String),
}

fn millis_of(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// "from Prometheus, sampled 07:59 · step 15 s, 241 points".
pub(crate) fn sampled_line(model: &ChartModel, zone: crate::shell::ClockZone) -> String {
    let step = step_text(u64::try_from(model.step_millis / 1000).unwrap_or(0));
    let sampled = model.sampled_at_millis.map_or_else(
        || "no samples".to_owned(),
        |at| format!("sampled {}", format_hm(time_of(at), zone)),
    );
    format!(
        "from Prometheus, {sampled} · step {step}, {} points",
        model.points
    )
}

/// The partial-answer lines of a chart: no data before T, series not drawn, other notes.
pub(crate) fn partial_notes(
    model: &ChartModel,
    ticks: TickStyle,
    zone: crate::shell::ClockZone,
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(gap) = model.gaps.first()
        && let GapKind::NoDataBefore(reason) = gap.kind
        && !model.lines.is_empty()
    {
        let first = gap.last_missing_millis.saturating_add(model.step_millis);
        let why = match reason {
            StartReason::PodStarted => "the pod started then",
            StartReason::SourceHasNothingOlder => "the source has nothing older",
        };
        out.push(format!(
            "Partial: no data before {} ({why}).",
            charts::note_time(first, ticks, zone)
        ));
    }
    if !model.hidden.is_empty() {
        let drawn = model.lines.len();
        out.push(format!(
            "Partial: {drawn} of {} series drawn (at most 8, the highest peaks). Not drawn: {}.",
            drawn.saturating_add(model.hidden.len()),
            model.hidden.join(", ")
        ));
    }
    out.extend(model.notes.iter().cloned());
    out
}

/// "Prometheus has no samples for this pod from 13:21 to 13:27 and from 13:48 to 13:50. ...".
pub(crate) fn gaps_notice(
    model: &ChartModel,
    ticks: TickStyle,
    zone: crate::shell::ClockZone,
) -> Option<String> {
    let runs: Vec<String> = model
        .gaps
        .iter()
        .filter(|g| matches!(g.kind, GapKind::Inside))
        .map(|g| {
            format!(
                "from {} to {}",
                charts::note_time(g.first_missing_millis, ticks, zone),
                charts::note_time(g.last_missing_millis, ticks, zone)
            )
        })
        .collect();
    if runs.is_empty() {
        return None;
    }
    Some(format!(
        "Prometheus has no samples for this pod {}. They are drawn as breaks: not zero, not \
         joined, not filled in.",
        runs.join(" and ")
    ))
}

/// A chart the source did not answer: `Unsupported` with the reason, or the error.
fn unanswered(
    ui: &mut Ui,
    input: &TabInput<'_>,
    source: &MetricsSourceView,
    query: MetricQuery,
    why: &Unanswered,
    restarts: Option<u32>,
    events: &mut Vec<PodDetailEvent>,
) {
    let theme = &input.view.theme;
    let p = &theme.palette;
    let (title, unit_note) = chart_words(query);
    super::card_frame(theme).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(title)
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            );
            ui.label(RichText::new(unit_note).size(12.0).color(p.ink_3));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (tone, word) = match why {
                    Unanswered::Unsupported(_) => {
                        (crate::screens::pill::PillTone::Warn, "Unsupported")
                    }
                    Unanswered::Error(_) => (crate::screens::pill::PillTone::Bad, "Not read"),
                };
                super::tone_pill(ui, theme, tone, word);
            });
        });
        match why {
            Unanswered::Unsupported(reason) => {
                let probed = source.checked_at.map_or_else(
                    || "from Prometheus".to_owned(),
                    |at| {
                        format!(
                            "from Prometheus, probed {}",
                            format_hms(at, input.view.zone)
                        )
                    },
                );
                ui.label(RichText::new(probed).size(11.5).color(p.ink_3));
                ui.label(RichText::new(format!("{reason}.")).color(p.ink));
                let not_zero = match (query, restarts) {
                    (MetricQuery::Restarts, Some(n)) => format!(
                        "This is not zero restarts. The pod's status says {n} {} now.",
                        if n == 1 { "restart" } else { "restarts" }
                    ),
                    (MetricQuery::Restarts, None) => "This is not zero restarts.".to_owned(),
                    (
                        MetricQuery::CpuUsage
                        | MetricQuery::MemoryWorkingSet
                        | MetricQuery::OomKills
                        | MetricQuery::LastTerminatedReason
                        | MetricQuery::NetRx
                        | MetricQuery::NetTx
                        | MetricQuery::FsRead
                        | MetricQuery::FsWrite
                        | MetricQuery::CpuUsed
                        | MetricQuery::MemAvailable
                        | MetricQuery::FsFree
                        | MetricQuery::PodCount
                        | MetricQuery::VolumeUsedBytes
                        | MetricQuery::VolumeCapacityBytes,
                        _,
                    ) => "This is not zero.".to_owned(),
                };
                ui.label(RichText::new(not_zero).color(p.ink_3));
                if settings_link(ui, theme, "What the source has") {
                    events.push(PodDetailEvent::MetricsSettings(
                        input.target.context.clone(),
                    ));
                }
            }
            Unanswered::Error(message) => {
                ui.label(RichText::new(format!("The query failed: {message}.")).color(p.ink));
                ui.label(RichText::new("This is not zero.").color(p.ink_3));
                if settings_link(ui, theme, "Metrics source settings") {
                    events.push(PodDetailEvent::MetricsSettings(
                        input.target.context.clone(),
                    ));
                }
            }
        }
    });
}

/// Lays `count` cells side by side on a wide page, or stacks them in a side pane.
fn columns(ui: &mut Ui, count: usize, mut cell: impl FnMut(&mut Ui, usize)) {
    if count == 0 {
        return;
    }
    if ui.available_width() >= COLUMNS_FROM {
        ui.columns(count, |cols| {
            for (index, col) in cols.iter_mut().enumerate() {
                cell(col, index);
            }
        });
    } else {
        for index in 0..count {
            cell(ui, index);
            ui.add_space(8.0);
        }
    }
}

fn section(ui: &mut Ui, theme: &Theme, title: &str) {
    ui.label(
        RichText::new(title)
            .font(theme::semibold_font(13.0))
            .color(theme.palette.ink),
    );
    ui.add_space(4.0);
}

fn figure(ui: &mut Ui, theme: &Theme, name: &str, value: &str) {
    ui.label(RichText::new(name).size(12.0).color(theme.palette.ink_3));
    ui.label(
        RichText::new(value)
            .font(theme::semibold_font(15.0))
            .color(theme.palette.ink),
    );
}

/// A link to Settings > Context > Metrics source (`.cite` with the gear). True when clicked.
fn settings_link(ui: &mut Ui, theme: &Theme, label: &str) -> bool {
    let text = RichText::new(format!("{}  {label}", theme::icons::GEAR))
        .size(12.0)
        .color(theme.palette.accent);
    let response = ui.add(egui::Button::new(text).frame(false));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, label));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// What the tab says when history cannot be asked: one state per source status.
#[expect(
    clippy::too_many_lines,
    reason = "one arm per source status, each with its own words and buttons"
)]
fn source_state(
    ui: &mut Ui,
    input: &TabInput<'_>,
    source: &MetricsSourceView,
    now_known: bool,
    events: &mut Vec<PodDetailEvent>,
) {
    let theme = &input.view.theme;
    let c = input.context;
    let zone = input.view.zone;
    let context: &ContextId = &input.target.context;
    let checked = source.checked_at.map_or_else(String::new, |at| {
        format!(" Checked {}.", format_hms(at, zone))
    });
    let namespace = source
        .endpoint
        .as_ref()
        .map_or_else(|| "its namespace".to_owned(), |e| e.namespace.clone());
    let svc = source
        .endpoint
        .as_ref()
        .map_or_else(|| "the Service".to_owned(), service_words);
    let mut link = |ui: &mut Ui, label: &str| {
        if settings_link(ui, theme, label) {
            events.push(PodDetailEvent::MetricsSettings(context.clone()));
        }
    };
    let mut use_port_forward = false;
    let mut use_candidate = None;
    match &source.status {
        MetricsSourceStatus::NotChecked => match &source.discover_error {
            Some(error) => notice(
                ui,
                theme,
                NoticeTone::Bad,
                &format!("Can't look for Prometheus in {c}"),
                &format!(
                    "Listing Services failed: {error}. This is not \"none found\": lensAI could \
                     not look."
                ),
                |ui| link(ui, "Metrics source settings"),
            ),
            None => notice(
                ui,
                theme,
                NoticeTone::Info,
                &format!("Looking for Prometheus in {c}"),
                "This is the first metrics screen opened on this context, so lensAI is listing \
                 Services to find one. Nothing is drawn until it answers.",
                |_| {},
            ),
        },
        MetricsSourceStatus::Configured(endpoint) => notice(
            ui,
            theme,
            NoticeTone::Info,
            &format!("Checking {}", service_words(endpoint)),
            "You set this source; this is the first metrics screen opened on the context since, \
             so lensAI is asking it now. Nothing is drawn until it answers.",
            |_| {},
        ),
        MetricsSourceStatus::Detected { candidates } => match candidates.as_slice() {
            [one] => notice(
                ui,
                theme,
                NoticeTone::Info,
                &format!("Found one Prometheus. Use it for {c}?"),
                &format!(
                    "{}/{} port {}. lensAI draws history only from a source you confirm.",
                    one.namespace, one.service, one.port
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        if widgets::button(ui, theme, "Use it", None, Tone::Primary, None).clicked()
                        {
                            use_candidate = Some(one.clone());
                        }
                        link(ui, "Open in settings");
                    });
                },
            ),
            several => notice(
                ui,
                theme,
                NoticeTone::Warn,
                &format!("{} possible Prometheus sources in {c}", several.len()),
                "lensAI does not choose between them. Pick one in settings; charts are drawn \
                 after that.",
                |ui| link(ui, "Choose a source"),
            ),
        },
        MetricsSourceStatus::NoneFound => {
            if now_known {
                notice(
                    ui,
                    theme,
                    NoticeTone::Info,
                    "No history for this pod",
                    &format!(
                        "{c} has metrics-server only. It keeps the latest sample, not a history, \
                         so the figures above are all there is. Charts need a Prometheus source \
                         for this context; none was found.{checked}"
                    ),
                    |ui| link(ui, "Metrics source settings"),
                );
            } else {
                notice(
                    ui,
                    theme,
                    NoticeTone::Info,
                    &format!("No Prometheus found in {c}"),
                    &format!("{NONE_MATCHED}{checked}"),
                    |ui| link(ui, "Set a source in settings"),
                );
            }
        }
        MetricsSourceStatus::Off => notice(
            ui,
            theme,
            NoticeTone::Info,
            &format!("Metrics source is off for {c}"),
            "No Prometheus is queried on this context. The \"now\" figures above come from \
             metrics-server and are not affected.",
            |ui| link(ui, "Metrics source settings"),
        ),
        MetricsSourceStatus::ProxyForbidden { port_forward, .. } => {
            let allowed = *port_forward == PortForwardAccess::Allowed;
            let body = if allowed {
                format!(
                    "Your account may not use services/proxy in {namespace} (the API server \
                     answered 403). You may use pods/portforward there, which does not need the \
                     proxy."
                )
            } else {
                format!(
                    "Your account may not use services/proxy in {namespace} (the API server \
                     answered 403). A cluster admin can grant it."
                )
            };
            notice(
                ui,
                theme,
                NoticeTone::Bad,
                "Can't read history: no permission",
                &body,
                |ui| {
                    ui.horizontal(|ui| {
                        if allowed
                            && widgets::button(
                                ui,
                                theme,
                                "Use port-forward instead",
                                None,
                                Tone::Primary,
                                None,
                            )
                            .clicked()
                        {
                            use_port_forward = true;
                        }
                        link(ui, "See the rule in settings");
                    });
                },
            );
        }
        MetricsSourceStatus::ControlPlaneCannotReach {
            detail,
            port_forward,
        } => {
            let tail = match port_forward {
                PortForwardAccess::Allowed => {
                    "Port-forward goes through the node instead.".to_owned()
                }
                PortForwardAccess::Denied => format!(
                    "Port-forward would go through the node, but your account may not use \
                     pods/portforward in {namespace}."
                ),
                PortForwardAccess::NotChecked => {
                    "Whether port-forward is allowed was not checked.".to_owned()
                }
            };
            let allowed = *port_forward == PortForwardAccess::Allowed;
            notice(
                ui,
                theme,
                NoticeTone::Bad,
                "Can't read history: the control plane can't reach Prometheus",
                &format!(
                    "The API server proxy could not reach the Prometheus pod ({detail}). Common \
                     with Calico or custom networking on EKS. {tail}"
                ),
                |ui| {
                    ui.horizontal(|ui| {
                        if allowed
                            && widgets::button(
                                ui,
                                theme,
                                "Use port-forward instead",
                                None,
                                Tone::Primary,
                                None,
                            )
                            .clicked()
                        {
                            use_port_forward = true;
                        }
                        link(ui, "Details in settings");
                    });
                },
            );
        }
        MetricsSourceStatus::BackendAuthRefused { status } => notice(
            ui,
            theme,
            NoticeTone::Bad,
            "Can't read history: refused by an auth proxy",
            &format!(
                "An auth proxy in front of Prometheus answered {status}. The API server proxy \
                 does not pass your credentials on."
            ),
            |ui| link(ui, "Pick another port in settings"),
        ),
        MetricsSourceStatus::Unreachable { cause, detail } => {
            let (title, body, label) = match cause {
                UnreachableCause::NotPrometheus => (
                    "Can't read history: that port is not Prometheus",
                    format!("{svc} answered, but not with the Prometheus API ({detail})."),
                    "Change Service or port",
                ),
                UnreachableCause::NoEndpoints => (
                    "Can't read history: Prometheus is not running",
                    format!("The Service has no ready endpoints ({detail})."),
                    "Metrics source settings",
                ),
                UnreachableCause::ServiceNotFound => (
                    "Can't read history: the Service does not exist",
                    format!("{detail}."),
                    "Change Service",
                ),
                UnreachableCause::Other => (
                    "Can't read history",
                    format!("{svc} could not be asked: {detail}."),
                    "Metrics source settings",
                ),
            };
            notice(ui, theme, NoticeTone::Bad, title, &body, |ui| {
                link(ui, label);
            });
        }
        // Reachable and ExportersMissing draw charts; the tab does not come here for them
        // unless the view has no endpoint, which the API never sends with those states.
        MetricsSourceStatus::Reachable { .. } | MetricsSourceStatus::ExportersMissing { .. } => {
            notice(
                ui,
                theme,
                NoticeTone::Bad,
                "Can't read history",
                "The source answered, but no Service is recorded for it. Check it again in \
                 settings.",
                |ui| link(ui, "Metrics source settings"),
            );
        }
    }
    if use_port_forward {
        events.push(PodDetailEvent::MetricsUsePortForward(context.clone()));
    }
    if let Some(candidate) = use_candidate {
        events.push(PodDetailEvent::MetricsUseCandidate {
            context: context.clone(),
            candidate,
        });
    }
}

/// What detection looks for, as the "none found" states say it (the Prometheus discovery in the
/// kube backend, reached through lensai-api).
pub(crate) const NONE_MATCHED: &str = "No Service matched (an app.kubernetes.io/name label or a \
     name naming Prometheus, Thanos Query, VictoriaMetrics or Mimir Query) in the namespaces you \
     can list. Services in namespaces you cannot list were not seen.";
