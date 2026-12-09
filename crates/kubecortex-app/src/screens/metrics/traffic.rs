//! The Traffic section of a workload's Metrics tab (Wave 38, `gred` in the mock): requests, 5xx
//! share, latency and CPU throttling as tiles, a table per pod, and the pod that stands out. All
//! figures come from [`kubecortex_core::TrafficReport`]; a figure that cannot be read says so and
//! that it is not zero (rule A1). One compact line, never a banner, when there is nothing to draw.

use super::MetricsEvent;
use super::words::{service_words, settings_link};
use crate::screens::pill::{PillTone, pill};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{RichText, Ui};
use kubecortex_api::{Api, Ticket, TicketPoll};
use kubecortex_core::{
    MetricQuery, MetricsSourceStatus, MetricsSourceView, ObjectRef, OddFigure, OddPod,
    PrometheusEndpoint, QueryResult, TileState, TrafficPod, TrafficReport, TrafficTile,
};
use std::time::Duration;

enum Read {
    Pending(Ticket<QueryResult<TrafficReport>>),
    Done(Box<QueryResult<TrafficReport>>),
    Lost,
}

/// The section's state for the open workload. A new workload or source starts it again.
#[derive(Default)]
pub(crate) struct TrafficSection {
    asked: Option<(ObjectRef, PrometheusEndpoint)>,
    read: Option<Read>,
}

impl std::fmt::Debug for TrafficSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrafficSection").finish_non_exhaustive()
    }
}

/// A copy asks again: tickets are not shared.
impl Clone for TrafficSection {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// What the section needs from the tab.
pub(crate) struct TrafficInput<'a> {
    pub(crate) theme: &'a Theme,
    pub(crate) zone: ClockZone,
    pub(crate) api: &'a Api,
    pub(crate) target: &'a ObjectRef,
    pub(crate) context_name: &'a str,
}

fn muted(ui: &mut Ui, theme: &Theme, text: impl Into<String>) {
    ui.add(
        egui::Label::new(
            RichText::new(text.into())
                .size(12.0)
                .color(theme.palette.ink_3),
        )
        .wrap(),
    );
}

/// The tile's label and the words under its figure.
fn tile_words(query: MetricQuery) -> (&'static str, &'static str) {
    match query {
        MetricQuery::TrafficRequests => ("Requests", "last 5 min"),
        MetricQuery::TrafficErrors => ("Errors (5xx)", "of requests"),
        MetricQuery::LatencyP50 => ("Latency p50", "half are faster"),
        MetricQuery::LatencyP95 => ("Latency p95", "95% are faster"),
        MetricQuery::CpuThrottled => ("CPU throttled", "of CPU periods, 5 min"),
        MetricQuery::CpuUsage
        | MetricQuery::MemoryWorkingSet
        | MetricQuery::Restarts
        | MetricQuery::OomKills
        | MetricQuery::LastTerminatedReason
        | MetricQuery::NetRx
        | MetricQuery::NetTx
        | MetricQuery::FsRead
        | MetricQuery::FsWrite
        | MetricQuery::PodFsRead
        | MetricQuery::PodFsWrite
        | MetricQuery::PodOwners
        | MetricQuery::CpuUsed
        | MetricQuery::MemAvailable
        | MetricQuery::FsFree
        | MetricQuery::PodCount
        | MetricQuery::VolumeUsedBytes
        | MetricQuery::VolumeCapacityBytes => (query.wire(), ""),
    }
}

fn shown(query: MetricQuery, value: i64) -> String {
    query.shown().format(value)
}

/// `k7c2n` of `checkout-api-7d9f8c6b5-k7c2n`.
fn short(pod: &str) -> &str {
    pod.rsplit('-').next().unwrap_or(pod)
}

/// The width of one of four tiles in a row `avail` wide.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn tile_width(avail: f32) -> f32 {
    ((avail - 3.0 * TILE_GAP) / 4.0 - 26.0).max(120.0)
}

const TILE_GAP: f32 = 8.0;

/// A tile's frame with `add` inside, laid out top down.
fn framed(ui: &mut Ui, theme: &Theme, width: f32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, theme.palette.line))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.set_min_height(64.0);
            ui.vertical(add);
        });
}

fn tile(ui: &mut Ui, theme: &Theme, width: f32, t: &TrafficTile) {
    let p = theme.palette;
    let (label, under) = tile_words(t.query);
    framed(ui, theme, width, |ui| {
        ui.label(RichText::new(label).size(12.0).color(p.ink_3));
        match &t.state {
            TileState::Value(v) => {
                ui.label(
                    RichText::new(shown(t.query, *v))
                        .font(theme::semibold_font(20.0))
                        .color(p.ink),
                );
                ui.label(RichText::new(under).size(11.0).color(p.ink_3));
            }
            TileState::NoSamples => {
                pill(ui, &p, PillTone::Idle, "No samples");
                muted(ui, theme, "Nothing was measured. This is not zero.");
            }
            TileState::Unsupported(_) => {
                pill(ui, &p, PillTone::Warn, "Unsupported");
                muted(
                    ui,
                    theme,
                    "No request series for these pods. This is not zero.",
                );
            }
            TileState::Failed(why) => {
                pill(ui, &p, PillTone::Bad, "Failed");
                muted(ui, theme, why.clone());
            }
        }
    });
}

/// p50 and p95 that are both unsupported draw as one tile, as the mock does.
fn tiles(ui: &mut Ui, theme: &Theme, all: &[TrafficTile]) {
    let both_latency_unsupported = |all: &[TrafficTile]| {
        [MetricQuery::LatencyP50, MetricQuery::LatencyP95]
            .iter()
            .all(|q| {
                all.iter()
                    .any(|t| t.query == *q && matches!(t.state, TileState::Unsupported(_)))
            })
    };
    let merged = both_latency_unsupported(all);
    let width = tile_width(ui.available_width());
    // The tiles to draw: p50 and p95 are one when both are unsupported.
    let drawn: Vec<&TrafficTile> = all
        .iter()
        .filter(|t| !(merged && t.query == MetricQuery::LatencyP95))
        .collect();
    ui.spacing_mut().item_spacing = egui::vec2(TILE_GAP, TILE_GAP);
    // Four to a row, as the mock draws them.
    for row in drawn.chunks(4) {
        ui.horizontal_top(|ui| {
            for t in row {
                if merged && t.query == MetricQuery::LatencyP50 {
                    let p = theme.palette;
                    framed(ui, theme, width, |ui| {
                        ui.label(
                            RichText::new("Latency p50 and p95")
                                .size(12.0)
                                .color(p.ink_3),
                        );
                        pill(ui, &p, PillTone::Warn, "Unsupported");
                        muted(
                            ui,
                            theme,
                            "No request series for these pods. This is not zero.",
                        );
                    });
                } else {
                    tile(ui, theme, width, t);
                }
            }
        });
    }
}

/// The odd line as its bold lead (the pod) and the rest.
fn odd_line(odd: &OddPod, pods: &[TrafficPod]) -> (String, String) {
    let me = pods.iter().find(|p| p.pod == odd.pod);
    let parts: Vec<String> = odd
        .figures
        .iter()
        .zip(&odd.others)
        .filter_map(|(figure, others)| {
            let (query, value) = match figure {
                OddFigure::P95 => (MetricQuery::LatencyP95, me?.p95?),
                OddFigure::Errors => (MetricQuery::TrafficErrors, me?.errors?),
                OddFigure::Throttled => (MetricQuery::CpuThrottled, me?.throttled?),
            };
            let (mine, theirs) = (shown(query, value), shown(query, *others));
            Some(match figure {
                OddFigure::P95 => format!("p95 is {mine} against {theirs} on the other pods"),
                OddFigure::Errors => format!("{mine} of its requests are 5xx against {theirs}"),
                OddFigure::Throttled => {
                    format!("{mine} of its CPU periods are throttled against {theirs}")
                }
            })
        })
        .collect();
    (
        short(&odd.pod).to_owned(),
        format!(" stands out: {}.", parts.join("; ")),
    )
}

/// A cell of fixed width, its content at the right for figures.
fn fixed(ui: &mut Ui, width: f32, right: bool, add: impl FnOnce(&mut Ui)) {
    let layout = if right {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    ui.allocate_ui_with_layout(egui::vec2(width, 22.0), layout, |ui| {
        ui.set_min_width(width);
        ui.set_max_width(width);
        add(ui);
    });
}

const POD_COL: f32 = 380.0;
const FIGURE_COL: f32 = 84.0;
/// The four figure columns together.
const FIGURES_W: f32 = 336.0;

fn cell(ui: &mut Ui, theme: &Theme, query: MetricQuery, value: Option<i64>) {
    let text = value.map_or_else(|| "\u{2014}".to_owned(), |v| shown(query, v));
    fixed(ui, FIGURE_COL, true, |ui| {
        ui.label(RichText::new(text).color(theme.palette.ink));
    });
}

fn table(ui: &mut Ui, theme: &Theme, report: &TrafficReport) {
    let p = theme.palette;
    let odd = report.odd.as_ref().map(|o| o.pod.as_str());
    ui.horizontal(|ui| {
        fixed(ui, POD_COL, false, |ui| {
            ui.label(
                RichText::new("Pod")
                    .font(theme::semibold_font(12.0))
                    .color(p.ink_3),
            );
        });
        for h in ["Requests", "Errors", "p95", "Throttled"] {
            fixed(ui, FIGURE_COL, true, |ui| {
                ui.label(
                    RichText::new(h)
                        .font(theme::semibold_font(12.0))
                        .color(p.ink_3),
                );
            });
        }
    });
    ui.separator();
    for row in &report.pods {
        let is_odd = odd == Some(row.pod.as_str());
        // The odd pod's row is tinted warm, its name bold (the mock's `.odd` row).
        egui::Frame::new()
            .fill(if is_odd {
                p.warn_soft
            } else {
                egui::Color32::TRANSPARENT
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    fixed(ui, POD_COL, false, |ui| {
                        let name = RichText::new(&row.pod);
                        ui.label(if is_odd {
                            name.font(theme::semibold_font(13.0)).color(p.ink)
                        } else {
                            name.color(p.ink)
                        });
                        if is_odd {
                            pill(ui, &p, PillTone::Warn, "Odd one out");
                        }
                    });
                    cell(ui, theme, MetricQuery::TrafficRequests, row.requests);
                    cell(ui, theme, MetricQuery::TrafficErrors, row.errors);
                    cell(ui, theme, MetricQuery::LatencyP95, row.p95);
                    cell(ui, theme, MetricQuery::CpuThrottled, row.throttled);
                });
            });
    }
    for pod in &report.silent {
        ui.horizontal(|ui| {
            fixed(ui, POD_COL, false, |ui| {
                ui.label(RichText::new(pod).color(p.ink));
            });
            fixed(ui, FIGURES_W, true, |ui| {
                ui.label(RichText::new("No series").color(p.ink_3));
            });
        });
    }
}

fn source_line(report: &TrafficReport, zone: ClockZone) -> String {
    let when = report
        .read_at
        .map_or_else(String::new, |t| format!(", read {}", format_hms(t, zone)));
    let no_requests = report.tiles.iter().any(|t| {
        t.query == MetricQuery::TrafficRequests && matches!(t.state, TileState::Unsupported(_))
    });
    format!(
        "From Prometheus {}, last 5 minutes{when}. Requests from istio_requests_total and \
         istio_request_duration_milliseconds_bucket{}; throttling from \
         container_cpu_cfs_throttled_periods_total. Errors count 5xx answers only.",
        service_words(&report.endpoint),
        if no_requests { " (no series)" } else { "" }
    )
}

/// One compact line when the metrics source cannot be asked: "Not set" when there is none, and
/// "Not read" when there is one that does not answer (its state is in the History below).
fn unavailable(
    ui: &mut Ui,
    input: &TrafficInput<'_>,
    source: &MetricsSourceView,
    events: &mut Vec<MetricsEvent>,
) {
    let theme = input.theme;
    let not_set = match source.status {
        MetricsSourceStatus::NotChecked
        | MetricsSourceStatus::NoneFound
        | MetricsSourceStatus::Detected { .. }
        | MetricsSourceStatus::Configured(_)
        | MetricsSourceStatus::Off => true,
        MetricsSourceStatus::Reachable { .. }
        | MetricsSourceStatus::ProxyForbidden { .. }
        | MetricsSourceStatus::BackendAuthRefused { .. }
        | MetricsSourceStatus::ControlPlaneCannotReach { .. }
        | MetricsSourceStatus::NoAnswerThroughProxy { .. }
        | MetricsSourceStatus::Unreachable { .. }
        | MetricsSourceStatus::ExportersMissing { .. }
        | MetricsSourceStatus::ExternalFailed(_) => false,
    };
    if not_set {
        ui.horizontal_wrapped(|ui| {
            muted(
                ui,
                theme,
                format!(
                    "Not set: no Prometheus is set for {}, so requests, errors, latency \
                     and throttling are not read.",
                    input.context_name
                ),
            );
            if settings_link(ui, theme, "Metrics source settings") {
                events.push(MetricsEvent::Settings(input.target.context.clone()));
            }
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            muted(
                ui,
                theme,
                format!(
                    "Not read: the metrics source for {} is not answering, so requests, \
                     errors, latency and throttling are not read. The History below says why.",
                    input.context_name
                ),
            );
            if settings_link(ui, theme, "Metrics source settings") {
                events.push(MetricsEvent::Settings(input.target.context.clone()));
            }
        });
    }
}

/// The tiles, the odd pod out, the partial lines, the table and the source line.
fn report_view(ui: &mut Ui, theme: &Theme, zone: ClockZone, report: &TrafficReport) {
    // The mock puts the partial line above the tiles.
    if !report.pods.is_empty() && !report.silent.is_empty() {
        let names: Vec<&str> = report.silent.iter().map(|p| short(p)).collect();
        muted(
            ui,
            theme,
            format!(
                "Partial: {} of {} pods have no series ({}). The workload figures \
                     leave them out.",
                report.silent.len(),
                report.pods.len() + report.silent.len(),
                names.join(", ")
            ),
        );
    }
    tiles(ui, theme, &report.tiles);
    ui.add_space(6.0);
    // As the mock draws it: with no request series there is no table to compare, and
    // no odd pod out (the throttling tile still shows).
    let requests_unsupported = report.tiles.iter().any(|t| {
        t.query == MetricQuery::TrafficRequests && matches!(t.state, TileState::Unsupported(_))
    });
    if let Some(odd) = report.odd.as_ref().filter(|_| !requests_unsupported) {
        let (lead, rest) = odd_line(odd, &report.pods);
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &lead,
            0.0,
            egui::TextFormat::simple(theme::semibold_font(13.0), theme.palette.warn),
        );
        job.append(
            &rest,
            0.0,
            egui::TextFormat::simple(egui::FontId::proportional(13.0), theme.palette.warn),
        );
        ui.horizontal_top(|ui| {
            ui.label(
                RichText::new(egui_phosphor::regular::WARNING)
                    .size(16.0)
                    .color(theme.palette.warn),
            );
            ui.add(egui::Label::new(job).wrap());
        });
    }
    if report.left_out > 0 {
        muted(
            ui,
            theme,
            format!(
                "{} more pods are not in the table: the source answers at most \
                     eight series.",
                report.left_out
            ),
        );
    }
    // With no sample for any pod there is no table: nothing to compare.
    if !report.pods.is_empty() && !requests_unsupported {
        ui.add_space(4.0);
        table(ui, theme, report);
    }
    ui.add_space(6.0);
    muted(ui, theme, source_line(report, zone));
}

impl TrafficSection {
    /// Draws the section. `source` is the context's metrics source as the tab reads it.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        input: &TrafficInput<'_>,
        source: &MetricsSourceView,
        events: &mut Vec<MetricsEvent>,
    ) {
        let theme = input.theme;
        ui.label(
            RichText::new("Traffic")
                .font(theme::semibold_font(13.0))
                .color(theme.palette.ink),
        );
        ui.add_space(4.0);
        if source.checking {
            muted(ui, theme, "Checking the metrics source\u{2026}");
            return;
        }
        if !source.can_query() {
            self.read = None;
            self.asked = None;
            unavailable(ui, input, source, events);
            return;
        }
        let Some(endpoint) = source.endpoint.clone() else {
            return;
        };
        let key = (input.target.clone(), endpoint);
        if self.asked.as_ref() != Some(&key) {
            self.read = input.api.workload_traffic(input.target).map(Read::Pending);
            self.asked = Some(key);
        }
        if let Some(Read::Pending(ticket)) = &mut self.read {
            match ticket.poll() {
                TicketPoll::Pending => {
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
                TicketPoll::Ready(answer) => self.read = Some(Read::Done(Box::new(answer))),
                TicketPoll::Lost => self.read = Some(Read::Lost),
            }
        }
        match &self.read {
            Some(Read::Done(done)) => match &**done {
                QueryResult::Value(found) => report_view(ui, theme, input.zone, &found.value),
                QueryResult::Unsupported { reason } => {
                    muted(ui, theme, format!("Traffic: {reason} This is not zero."));
                }
                QueryResult::Error(e) => {
                    muted(
                        ui,
                        theme,
                        format!("Traffic could not be read: {}", e.message),
                    );
                }
            },
            Some(Read::Lost) => {
                muted(ui, theme, "The read of Traffic stopped before it answered.");
            }
            Some(Read::Pending(_)) | None => muted(ui, theme, "Reading Traffic\u{2026}"),
        }
    }
}
