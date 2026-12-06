//! The charts of a Metrics tab while the history has not been read (Wave 18,
//! `docs/plans/wave-18.md`; `design/mock/NOTES.md` "Wave 18: loading", the chart rows). One
//! region for every tab: the label "Reading history from Prometheus… N s" over the real chart
//! cards, each a title, a unit, the axis frame and a faint shimmer area, never a line (rule A1).

use super::words::{chart_rows, chart_words, range_label, step_text, ticks_for};
use crate::screens::charts::{self, ChartBody, ChartSpec};
use crate::shell::ClockZone;
use crate::skeleton::{self, Region};
use crate::theme::Theme;
use egui::{Rect, Ui, vec2};
use kubecortex_core::{MetricQuery, MetricRange};
use std::time::{SystemTime, UNIX_EPOCH};

/// What is being read, in the label's words.
const WHAT: &str = "history";
/// Where from. The source is always a Prometheus; the context's own name is in the tab's
/// "Source:" line above.
const FROM: &str = "Prometheus";

/// What the loading charts need.
pub(crate) struct Loading<'a> {
    /// The theme.
    pub(crate) theme: &'a Theme,
    /// The zone the time axis is labelled in.
    pub(crate) zone: ClockZone,
    /// The frame's time, which sets the window the axis shows.
    pub(crate) now: SystemTime,
    /// When the range query was sent (the injected clock at the call that sent it); `None` only
    /// when no query went out, and then the first frame drawn counts.
    pub(crate) since: Option<SystemTime>,
    /// The range asked.
    pub(crate) range: MetricRange,
    /// The charts, in order (a pair is titled by its first query).
    pub(crate) queries: &'a [MetricQuery],
    /// Charts per row.
    pub(crate) per_row: usize,
}

/// Draws the label and the chart cards in their loading state.
pub(crate) fn show(ui: &mut Ui, loading: &Loading<'_>) {
    let region = Region {
        what: WHAT,
        from: FROM,
        since: loading.since,
    };
    let top = ui.cursor().min;
    skeleton::label(ui, loading.theme, &region);
    ui.add_space(6.0);
    let seconds = loading
        .now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let end = loading.range.aligned_end(seconds);
    let start = end.saturating_sub(loading.range.seconds());
    let millis = |s: u64| i64::try_from(s).unwrap_or(0).saturating_mul(1000);
    let source_line = format!(
        "asking Prometheus \u{b7} step {}",
        step_text(loading.range.step_seconds())
    );
    chart_rows(ui, loading.queries.len(), loading.per_row, |ui, index| {
        let Some(query) = loading.queries.get(index) else {
            return;
        };
        let (title, unit_note) = chart_words(*query);
        let spec = ChartSpec {
            title,
            unit_note,
            source: source_line.clone(),
            notes: Vec::new(),
            range_label: range_label(loading.range),
            ticks: ticks_for(loading.range),
            zone: loading.zone,
        };
        charts::chart(
            ui,
            loading.theme,
            &spec,
            &ChartBody::Loading {
                start_millis: millis(start),
                end_millis: millis(end),
            },
        );
    });
    let rect = Rect::from_min_max(top, ui.cursor().min.max(top + vec2(1.0, 1.0)));
    skeleton::name_region(ui, rect, &region);
}
