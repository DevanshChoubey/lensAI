//! Words and layout shared by every Metrics tab (Wave 16 pod, Wave 17 node, workload and
//! claim): range and step words, chart titles, source lines, partial and gap notes, columns.

use crate::screens::charts::{self, TickStyle, time_of};
use crate::shell::{format_hm, format_hms};
use crate::theme::{self, Theme};
use egui::{RichText, Ui};
use kubecortex_api::{ChartModel, GapKind, StartReason};
use kubecortex_core::{
    MetricQuery, MetricRange, MetricsSourceView, MetricsTransport, PrometheusEndpoint,
};
use std::time::{SystemTime, UNIX_EPOCH};

/// The width from which charts sit side by side (the expanded page).
const COLUMNS_FROM: f32 = 760.0;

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

/// How a range's time axis is labelled.
pub(crate) fn ticks_for(range: MetricRange) -> TickStyle {
    match range {
        MetricRange::Minutes15 | MetricRange::Hour1 | MetricRange::Hours6 => TickStyle::Clock,
        MetricRange::Day1 => TickStyle::DayClock,
        MetricRange::Days7 => TickStyle::Day,
    }
}

/// A chart's title and unit note.
pub(crate) fn chart_words(query: MetricQuery) -> (&'static str, &'static str) {
    match query {
        MetricQuery::CpuUsage => ("CPU", "millicores"),
        MetricQuery::MemoryWorkingSet => ("Memory", "MiB, working set"),
        MetricQuery::Restarts => ("Restarts", "count"),
        MetricQuery::NetRx | MetricQuery::NetTx => ("Network", "KiB/s, rx and tx per interface"),
        MetricQuery::PodFsRead | MetricQuery::PodFsWrite => {
            ("Filesystem I/O", "KiB/s, read and write")
        }
        MetricQuery::CpuUsed => ("CPU used", "millicores"),
        MetricQuery::MemAvailable => ("Memory available", "MiB"),
        MetricQuery::FsFree => ("Filesystem free", "GiB, per mountpoint"),
        MetricQuery::PodCount => ("Pods", "count"),
        MetricQuery::VolumeUsedBytes | MetricQuery::VolumeCapacityBytes => {
            ("Volume", "GiB, used and capacity")
        }
        MetricQuery::OomKills
        | MetricQuery::LastTerminatedReason
        | MetricQuery::FsRead
        | MetricQuery::FsWrite
        | MetricQuery::TrafficRequests
        | MetricQuery::TrafficErrors
        | MetricQuery::LatencyP50
        | MetricQuery::LatencyP95
        | MetricQuery::CpuThrottled
        | MetricQuery::PodOwners => (query.wire(), ""),
    }
}

/// The exporter a chart's source line names.
pub(crate) fn exporter_word(query: MetricQuery) -> &'static str {
    kubecortex_api::required_series(query).exporter.label()
}

/// `monitoring/kube-prom-prometheus port 9090`.
pub(crate) fn service_words(endpoint: &PrometheusEndpoint) -> String {
    if let Some(external) = &endpoint.external {
        return format!("the External URL {}", external.url);
    }
    format!(
        "{}/{} port {}",
        endpoint.namespace, endpoint.service, endpoint.port
    )
}

/// What the History title names as the source: `monitoring/kube-prom-prometheus`, or the typed
/// address of an External URL (Wave 36).
pub(crate) fn source_words(endpoint: &PrometheusEndpoint) -> String {
    match &endpoint.external {
        Some(external) => external.url.clone(),
        None => format!("{}/{}", endpoint.namespace, endpoint.service),
    }
}

/// How the source is reached, as the source lines say it.
pub(crate) fn via_words(view: &MetricsSourceView, zone: crate::shell::ClockZone) -> String {
    let Some(endpoint) = &view.endpoint else {
        return String::new();
    };
    match endpoint.transport {
        MetricsTransport::ServiceProxy => "via the API server proxy".to_owned(),
        MetricsTransport::External => "via the External URL, straight from this machine".to_owned(),
        MetricsTransport::PortForward => match (&view.forwarded, &view.port_forward_why) {
            (Some(forwarded), _) if forwarded.replaced.is_some() => {
                let moved = forwarded.replaced.as_ref().map_or_else(String::new, |r| {
                    format!(
                        "reconnected on its own at {}: {} restarted, so KubeCortex AI moved to {}, a \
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

/// A time as Unix milliseconds (before the epoch is 0).
pub(crate) fn millis_of(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// "from Prometheus (cAdvisor), sampled 07:59 · step 15 s, 241 points", with the cache's age
/// when the answer was kept ("read 40 s ago, cached
/// (kept for one step, 90 s) · ").
pub(crate) fn sampled_line_cached(
    model: &ChartModel,
    zone: crate::shell::ClockZone,
    exporter: Option<&str>,
    cached_age: Option<u64>,
) -> String {
    let step = step_text(u64::try_from(model.step_millis / 1000).unwrap_or(0));
    let sampled = model.sampled_at_millis.map_or_else(
        || "no samples".to_owned(),
        |at| format!("sampled {}", format_hm(time_of(at), zone)),
    );
    let from = exporter.map_or_else(
        || "from Prometheus".to_owned(),
        |e| format!("from Prometheus ({e})"),
    );
    let cached = cached_age.map_or_else(String::new, |age| {
        format!("read {age} s ago, cached (kept for one step, {step}) · ")
    });
    format!(
        "{from}, {sampled} · {cached}step {step}, {} points",
        model.points
    )
}

/// Splits the charts' source lines into the one most of them share and each chart's own (Wave
/// 19, U13). The shared line is the most common one among those that appear at least twice (the
/// first of equals wins); a chart that has it gets an empty line, and one from another source
/// keeps its own. `None` entries are charts with no line (no model); they stay empty.
pub(crate) fn share_source_lines(lines: &[Option<String>]) -> (Option<String>, Vec<String>) {
    let mut best: Option<(&str, usize)> = None;
    for line in lines.iter().flatten() {
        let count = lines.iter().flatten().filter(|l| *l == line).count();
        if count > 1 && best.is_none_or(|(_, most)| count > most) {
            best = Some((line.as_str(), count));
        }
    }
    let shared = best.map(|(line, _)| line.to_owned());
    let own = lines
        .iter()
        .map(|line| match line {
            Some(l) if shared.as_deref() != Some(l.as_str()) => l.clone(),
            Some(_) | None => String::new(),
        })
        .collect();
    (shared, own)
}

/// The line said once under History: "Every chart below: from Prometheus (cAdvisor), sampled
/// 14:04 · step 15 s, 241 points. A chart from another source says so."
pub(crate) fn shared_source_note(ui: &mut Ui, theme: &Theme, shared: &str) {
    ui.label(
        RichText::new(format!(
            "Every chart below: {shared}. A chart from another source says so."
        ))
        .size(12.0)
        .color(theme.palette.ink_3),
    );
    ui.add_space(8.0);
}

/// "Cached result": the answer was read `age` seconds ago and kept for one step.
pub(crate) fn cached_words(age: u64, step_seconds: u64) -> String {
    format!(
        "Read from Prometheus {age} s ago and kept for one step ({}), so opening this tab again \
         did not ask again. It is read again after the step, or now.",
        step_text(step_seconds)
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
            StartReason::NodeJoined => "the node joined then",
            StartReason::FirstPodStarted => "the first pod started then",
            StartReason::VolumeBound => "the volume was bound then",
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
    gaps_notice_for(model, ticks, zone, "this pod")
}

/// Like [`gaps_notice`], naming `subject` ("this node", "checkout-api").
pub(crate) fn gaps_notice_for(
    model: &ChartModel,
    ticks: TickStyle,
    zone: crate::shell::ClockZone,
    subject: &str,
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
        "Prometheus has no samples for {subject} {}. They are drawn as breaks: not zero, not \
         joined, not filled in.",
        runs.join(" and ")
    ))
}

/// Lays `count` cells side by side on a wide page, or stacks them in a side pane.
pub(crate) fn columns(ui: &mut Ui, count: usize, mut cell: impl FnMut(&mut Ui, usize)) {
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

/// Lays `count` charts out in rows of `per_row` (the pod tab: CPU, memory and restarts, then
/// network and filesystem; the node tab: two by two), each row as [`columns`] does.
pub(crate) fn chart_rows(
    ui: &mut Ui,
    count: usize,
    per_row: usize,
    mut cell: impl FnMut(&mut Ui, usize),
) {
    let per_row = per_row.max(1);
    let mut first = 0;
    while first < count {
        let len = per_row.min(count.saturating_sub(first));
        columns(ui, len, |ui, index| cell(ui, first.saturating_add(index)));
        first = first.saturating_add(len);
        if first < count {
            ui.add_space(8.0);
        }
    }
}

/// The "Now" title that starts the row of figures it names (Wave 19, U13: one row, not a title
/// over a line). Call it first inside the row's horizontal layout.
pub(crate) fn now_title(ui: &mut Ui, theme: &Theme) {
    ui.label(
        RichText::new("Now")
            .font(theme::semibold_font(13.0))
            .color(theme.palette.ink),
    );
    ui.add_space(10.0);
}

/// A named figure ("CPU now 205m").
pub(crate) fn figure(ui: &mut Ui, theme: &Theme, name: &str, value: &str) {
    ui.label(RichText::new(name).size(12.0).color(theme.palette.ink_3));
    ui.label(
        RichText::new(value)
            .font(theme::semibold_font(15.0))
            .color(theme.palette.ink),
    );
}

/// A link to Settings > Context > Metrics source (`.cite` with the gear). True when clicked.
pub(crate) fn settings_link(ui: &mut Ui, theme: &Theme, label: &str) -> bool {
    let text = RichText::new(format!("{}  {label}", theme::icons::GEAR))
        .size(12.0)
        .color(theme.palette.accent);
    let response = ui.add(egui::Button::new(text).frame(false));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, label));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// What detection looks for, as the "none found" states say it (the Prometheus discovery in the
/// kube backend, reached through kubecortex-api).
pub(crate) const NONE_MATCHED: &str = "No Service matched (an app.kubernetes.io/name label or a \
     name naming Prometheus, Thanos Query, VictoriaMetrics or Mimir Query) in the namespaces you \
     can list. Services in namespaces you cannot list were not seen.";
