//! History charts drawn by us in egui (Wave 16 phase 1; no plotting crate). A chart is one
//! [`ChartModel`] from `kubecortex-api`: integer values in their unit, runs that are never joined,
//! missing runs hatched and tagged, never filled. The painter strokes what [`geometry`] lays out
//! and chooses colours and words only (rule C5).

pub(crate) mod geometry;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_axis;
#[cfg(test)]
mod tests_header;
#[cfg(test)]
mod tests_loading;
#[cfg(test)]
mod tests_w19;

use crate::shell::{ClockZone, format_day, format_hm, format_hms};
use crate::skeleton;
use crate::theme::{self, Theme};
use egui::{
    Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui,
    WidgetInfo, WidgetType, pos2, vec2,
};
use geometry::{Plot, layout};
use kubecortex_api::{ChartHeader, ChartModel, Hover};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The chart's height in points (the mock's `W16_H`).
const HEIGHT: f32 = 210.0;
/// The chart text's size in screen points: ticks and gap tags are laid out at this size whatever
/// the chart's width, never scaled with it (Wave 19, U16).
const TICK_FONT: f32 = 11.0;
/// Insets of the plot inside the chart: left (value labels), right, top, bottom (time labels).
const INSET: (f32, f32, f32, f32) = (50.0, 10.0, 12.0, 26.0);

/// How the time axis is labelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TickStyle {
    /// `13:04` (ranges under a day).
    Clock,
    /// `30 Nov 08:00` (one day).
    DayClock,
    /// `26 Nov` (longer).
    Day,
}

/// The words around one chart.
pub(crate) struct ChartSpec<'a> {
    /// "CPU".
    pub title: &'a str,
    /// "millicores".
    pub unit_note: &'a str,
    /// "from Prometheus, sampled 14:04 · step 15 s, 241 points". Empty when the tab says it once
    /// under History for every chart (Wave 19, U13); a chart from another source keeps its own.
    pub source: String,
    /// Partial-answer lines shown above the plot.
    pub notes: Vec<String>,
    /// "1 h", for the chart's accessible name.
    pub range_label: &'a str,
    /// How the time axis is labelled.
    pub ticks: TickStyle,
    /// The zone times are shown in.
    pub zone: ClockZone,
}

/// What the chart draws.
pub(crate) enum ChartBody<'a> {
    /// Asked, not answered (Wave 18): the title, unit and axis frame with its times, a faint
    /// shimmer area in the plot, and a bar where the header figure will be. Never a line, a
    /// value label or a figure: an empty chart here is not zero (rule A1).
    Loading {
        /// The window's start, Unix milliseconds.
        start_millis: i64,
        /// The window's end, Unix milliseconds.
        end_millis: i64,
    },
    /// The answer.
    Model(&'a ChartModel),
}

/// A time in Unix milliseconds as a `SystemTime` (before the epoch shows as the epoch).
pub(crate) fn time_of(millis: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(u64::try_from(millis).unwrap_or(0))
}

/// A time in a note or a gap tag: the clock time, with the day on the 24 h and 7 d ranges (a bare
/// clock time is ambiguous there).
pub(crate) fn note_time(millis: i64, style: TickStyle, zone: ClockZone) -> String {
    match style {
        TickStyle::Clock => tick_label(millis, TickStyle::Clock, zone),
        TickStyle::DayClock | TickStyle::Day => tick_label(millis, TickStyle::DayClock, zone),
    }
}

/// A time-axis label.
pub(crate) fn tick_label(millis: i64, style: TickStyle, zone: ClockZone) -> String {
    let t = time_of(millis);
    match style {
        TickStyle::Clock => format_hm(t, zone),
        TickStyle::DayClock => format!("{} {}", format_day(t, zone), format_hm(t, zone)),
        TickStyle::Day => format_day(t, zone),
    }
}

/// The time-axis labels of a chart: on one day's range the day shows only on the first tick
/// and where the day changes (Wave 17), so labels never collide; other styles label each tick.
pub(crate) fn tick_labels(ticks: &[i64], style: TickStyle, zone: ClockZone) -> Vec<String> {
    let mut last_day: Option<String> = None;
    ticks
        .iter()
        .map(|at| match style {
            TickStyle::DayClock => {
                let t = time_of(*at);
                let day = format_day(t, zone);
                let label = if last_day.as_deref() == Some(day.as_str()) {
                    format_hm(t, zone)
                } else {
                    format!("{day} {}", format_hm(t, zone))
                };
                last_day = Some(day);
                label
            }
            TickStyle::Clock | TickStyle::Day => tick_label(*at, style, zone),
        })
        .collect()
}

/// The first word of a line's name ("rx" of "rx eth0").
fn lead_word(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

/// The header figure's words: "pod, latest 205m", "no pod total: 2 series not drawn", "workload
/// total 403m", "latest rx 419 tx 275" (bare figures, never a sum), "latest used 7.3 of 19.5
/// GiB", or "no samples".
pub(crate) fn header_text(model: &ChartModel) -> String {
    match &model.header {
        ChartHeader::PodTotal { value, .. } => {
            let lead = if model.lines.len() > 1 {
                "pod, latest"
            } else {
                "latest"
            };
            format!("{lead} {}", model.shown.format(*value))
        }
        ChartHeader::NoPodTotal { hidden } => {
            format!("no pod total: {hidden} series not drawn")
        }
        ChartHeader::NoSamples => "no samples".to_owned(),
        ChartHeader::NoTotal => "no total: mounts can share a device".to_owned(),
        ChartHeader::WorkloadTotal { value, .. } => {
            format!("workload total {}", model.shown.format(*value))
        }
        ChartHeader::NoWorkloadTotal => "no workload total".to_owned(),
        ChartHeader::Latest { values, .. } => {
            let figures: Vec<(&str, &i64, kubecortex_core::ShownUnit)> = model
                .lines
                .iter()
                .zip(values)
                .map(|(line, v)| (lead_word(&line.name), v, line.shown))
                .collect();
            if let [("used", used, shown), ("capacity", capacity, cap_shown)] = figures.as_slice() {
                format!(
                    "latest used {} of {}",
                    shown.figure(**used),
                    cap_shown.format(**capacity)
                )
            } else {
                let words: Vec<String> = figures
                    .iter()
                    .map(|(lead, v, shown)| format!("{lead} {}", shown.figure(**v)))
                    .collect();
                format!("latest {}", words.join(" "))
            }
        }
        ChartHeader::NoSampleAtEnd => "no sample at the window's end".to_owned(),
    }
}

/// The hover read-out: the sample time, then each drawn series' value or "no sample".
pub(crate) fn readout(
    model: &ChartModel,
    hover: &Hover,
    style: TickStyle,
    zone: ClockZone,
) -> Vec<String> {
    let t = time_of(hover.at_millis);
    let time = match style {
        TickStyle::Clock => format_hms(t, zone),
        TickStyle::DayClock | TickStyle::Day => {
            format!("{} {}", format_day(t, zone), format_hms(t, zone))
        }
    };
    std::iter::once(time)
        .chain(hover.rows.iter().map(|row| match row.value {
            Some(v) => format!("{} {}", row.name, model.shown.format(v)),
            None => format!("{} no sample", row.name),
        }))
        .collect()
}

/// The colour of series `index` in the one categorical palette of `theme.rs`
/// ([`theme::Palette::series`]); the ninth wraps to the first, and eight at most are drawn.
pub(crate) fn colour(theme: &Theme, index: usize) -> Color32 {
    theme.palette.series_color(index)
}

/// Whether series `index` is drawn dashed: every other one, starting with the second (Wave 19,
/// U27, so colour is not the only thing telling two lines apart), and any the model asks to be
/// dashed (a capacity line). The legend swatch follows the same answer.
pub(crate) fn is_dashed(model: &ChartModel, index: usize) -> bool {
    theme::series_dashed(index) || model.lines.get(index).is_some_and(|l| l.dashed)
}

/// Draws one chart card into `ui`, as wide as `ui` allows.
pub(crate) fn chart(ui: &mut Ui, theme: &Theme, spec: &ChartSpec<'_>, body: &ChartBody<'_>) {
    let p = &theme.palette;
    card(theme).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        header_row(ui, p, spec, body);
        // An empty line is one the tab said once for every chart (Wave 19, U13).
        if !spec.source.is_empty() {
            ui.label(RichText::new(&spec.source).size(11.5).color(p.ink_3));
        }
        for note in &spec.notes {
            ui.label(RichText::new(note).size(12.0).color(p.warn));
        }
        plot(ui, theme, spec, body);
        if let ChartBody::Model(model) = body
            && model.lines.len() > 1
        {
            legend(ui, theme, model);
        }
    });
}

/// The header row: title, unit note, and the figure at the right. When the three do not fit in
/// one row (a narrow card), the figure drops to its own line below rather than paint over the
/// words beside it.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn header_row(ui: &mut Ui, p: &theme::Palette, spec: &ChartSpec<'_>, body: &ChartBody<'_>) {
    const GAP: f32 = 6.0;
    let title = RichText::new(spec.title)
        .font(theme::semibold_font(13.0))
        .color(p.ink);
    let note = RichText::new(spec.unit_note).size(12.0).color(p.ink_3);
    let figure = match body {
        ChartBody::Loading { .. } => None,
        ChartBody::Model(model) => {
            Some(RichText::new(header_text(model)).size(12.0).color(p.ink_2))
        }
    };
    let width_of = |ui: &Ui, text: &RichText| {
        egui::WidgetText::from(text.clone())
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Body,
            )
            .size()
            .x
    };
    let needed = width_of(ui, &title)
        + width_of(ui, &note)
        + figure.as_ref().map_or(0.0, |f| width_of(ui, f))
        + 2.0 * GAP;
    let stacked = needed > ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.label(title);
        ui.label(note);
        if stacked {
            return;
        }
        ui.with_layout(
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| match (body, figure.clone()) {
                (ChartBody::Loading { .. }, _) => reading_bar(ui, spec.title),
                (ChartBody::Model(_), Some(text)) => {
                    ui.label(text);
                }
                (ChartBody::Model(_), None) => {}
            },
        );
    });
    if stacked && let Some(text) = figure {
        ui.label(text);
    }
}

/// The bar that stands where the header figure will be while the chart is read, named "reading"
/// for assistive technology.
fn reading_bar(ui: &mut Ui, title: &str) {
    let rect = skeleton::bar(ui, 52.0, 10.0, skeleton::BarTone::Two);
    let id = ui.id().with(("chart-reading-bar", title));
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, "reading"));
}

/// The chart's card (`.mchart`).
fn card(theme: &Theme) -> egui::Frame {
    egui::Frame::new()
        .fill(theme.palette.sheet)
        .stroke(Stroke::new(1.0, theme.palette.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(egui::Margin::symmetric(12, 10))
}

/// The legend: a swatch and the name of each drawn line. A dashed line's swatch is dashed. Entries
/// wrap onto further rows inside the card (the mock's `.mleg{flex-wrap:wrap}`); a name wider than
/// the card is cut with an ellipsis rather than pushed past its edge.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn legend(ui: &mut Ui, theme: &Theme, model: &ChartModel) {
    const SWATCH_GAP: f32 = 4.0;
    const ENTRY_GAP: f32 = 10.0;
    let avail = ui.available_width();
    let text_of = |name: &str| RichText::new(name).size(11.5).color(theme.palette.ink_2);
    let swatch_of = |index: usize| if is_dashed(model, index) { 14.0 } else { 8.0 };
    let widths: Vec<f32> = model
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let name = egui::WidgetText::from(text_of(&line.name))
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Body,
                )
                .size()
                .x;
            (swatch_of(index) + SWATCH_GAP + name).min(avail)
        })
        .collect();
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut used = 0.0_f32;
    for (index, width) in widths.iter().enumerate() {
        let fits = used > 0.0 && used + ENTRY_GAP + width <= avail;
        match rows.last_mut() {
            Some(row) if fits => {
                row.push(index);
                used += ENTRY_GAP + width;
            }
            _ => {
                rows.push(vec![index]);
                used = *width;
            }
        }
    }
    for row in rows {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = SWATCH_GAP;
            for index in row {
                let budget = widths.get(index).copied().unwrap_or(avail);
                let name = model.lines.get(index).map_or("", |l| l.name.as_str());
                legend_entry(ui, theme, model, index, budget, text_of(name));
                ui.add_space(ENTRY_GAP - SWATCH_GAP);
            }
        });
    }
}

/// One legend entry in at most `budget` points: the swatch, then the name cut to what is left.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn legend_entry(
    ui: &mut Ui,
    theme: &Theme,
    model: &ChartModel,
    index: usize,
    budget: f32,
    name: RichText,
) {
    let dashed = is_dashed(model, index);
    let width = if dashed { 14.0 } else { 8.0 };
    let (swatch, _) = ui.allocate_exact_size(vec2(width, 8.0), Sense::hover());
    let colour = colour(theme, index);
    if dashed {
        ui.painter().add(Shape::dashed_line(
            &[swatch.left_center(), swatch.right_center()],
            Stroke::new(2.0, colour),
            4.0,
            2.0,
        ));
    } else {
        ui.painter().rect_filled(swatch, 2, colour);
    }
    let room = (budget - width - ui.spacing().item_spacing.x).max(0.0);
    ui.scope(|ui| {
        ui.set_max_width(room);
        ui.add(egui::Label::new(name).truncate());
    });
}

/// A value tick's text. A Memory chart drops the unit: the card's header already says it
/// (Wave 19, U16); every other chart keeps it.
pub(crate) fn tick_text(model: &ChartModel, spec: &ChartSpec<'_>, value: i64) -> String {
    if spec.title.starts_with("Memory") {
        model.shown.figure(value)
    } else {
        model.shown.format(value)
    }
}

/// The plot: axes, ticks, hatched gaps, the lines and the hover read-out.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
#[expect(
    clippy::too_many_lines,
    reason = "one painter pass: ticks, gaps, lines, then the hover box, in drawing order"
)]
fn plot(ui: &mut Ui, theme: &Theme, spec: &ChartSpec<'_>, body: &ChartBody<'_>) {
    let p = &theme.palette;
    let width = ui.available_width().max(160.0);
    let (outer, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
    let (inset_left, inset_right, inset_top, inset_bottom) = INSET;
    let area = Rect::from_min_max(
        pos2(outer.left() + inset_left, outer.top() + inset_top),
        pos2(outer.right() - inset_right, outer.bottom() - inset_bottom),
    );
    let painter = ui.painter_at(outer);
    let small = FontId::proportional(TICK_FONT);
    let hm = |m: i64| note_time(m, spec.ticks, spec.zone);
    let mut name = format!("{}, {}", spec.title, spec.range_label);
    match body {
        ChartBody::Loading {
            start_millis,
            end_millis,
        } => {
            let plot = Plot {
                rect: area,
                start_millis: *start_millis,
                end_millis: *end_millis,
                y_max: 1,
            };
            // The shimmer first, so the frame is drawn over it (the mock's `.sk.area`).
            skeleton::area(ui, area);
            for y in [area.top(), area.center().y] {
                dashed(&painter, area.left(), area.right(), y, p.line);
            }
            let span = end_millis.saturating_sub(*start_millis);
            let ticks: Vec<i64> = (0..5_i64)
                .map(|k| start_millis.saturating_add(span.saturating_mul(k) / 4))
                .collect();
            time_ticks(&painter, theme, spec, &plot, &ticks, outer, &small);
            name.push_str(", reading");
        }
        ChartBody::Model(model) => {
            let plot = Plot::of(model, area);
            let geo = layout(model, area, &hm);
            for (y, value) in &geo.y_ticks {
                if *value != 0 {
                    dashed(&painter, area.left(), area.right(), *y, p.line);
                }
                painter.text(
                    pos2(area.left() - 6.0, *y),
                    egui::Align2::RIGHT_CENTER,
                    tick_text(model, spec, *value),
                    small.clone(),
                    p.ink_3,
                );
            }
            let ticks: Vec<i64> = geo.x_ticks.iter().map(|(_, t)| *t).collect();
            time_ticks(&painter, theme, spec, &plot, &ticks, outer, &small);
            for gap in &geo.gaps {
                hatch(&painter, gap.rect, p.line_2);
                let width_of = |text: &str| {
                    painter
                        .layout_no_wrap(text.to_owned(), small.clone(), p.ink_2)
                        .size()
                        .x
                };
                if let Some(label) =
                    geometry::fit_gap_label(&gap.label, gap.rect.width() - 6.0, &width_of)
                {
                    painter.text(
                        pos2(gap.rect.center().x, area.top() + 10.0),
                        egui::Align2::CENTER_CENTER,
                        label,
                        small.clone(),
                        p.ink_2,
                    );
                }
            }
            let thin = if model.lines.len() > 2 { 1.2 } else { 1.6 };
            for (index, runs) in geo.lines.iter().enumerate() {
                let stroke = Stroke::new(thin, colour(theme, index));
                let dashed_line = is_dashed(model, index);
                for run in runs {
                    match run.as_slice() {
                        [] => {}
                        [only] => {
                            painter.circle_filled(*only, 1.8, stroke.color);
                        }
                        _ if dashed_line => {
                            painter.extend(Shape::dashed_line(run, stroke, 5.0, 3.0));
                        }
                        _ => {
                            painter.add(Shape::line(run.clone(), stroke));
                        }
                    }
                }
            }
            if let Some(pointer) = response.hover_pos()
                && area.contains(pointer)
            {
                let hover = model.hover(plot.time_at(pointer.x));
                let lines = readout(model, &hover, spec.ticks, spec.zone);
                hover_box(&painter, theme, &plot, &hover, &lines);
                name.push_str(". ");
                name.push_str(&lines.join(", "));
            }
        }
    }
    painter.line_segment(
        [area.left_top(), area.left_bottom()],
        Stroke::new(1.0, p.line_2),
    );
    painter.line_segment(
        [area.left_bottom(), area.right_bottom()],
        Stroke::new(1.0, p.line_2),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, &name));
}

/// The time ticks and their labels (first left-aligned, last right-aligned). Every tick is
/// marked; a middle label that would touch the label before it, or the last one, is left out (the
/// mock's SVG scales with the card, so its labels never meet; these are drawn at a fixed size).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn time_ticks(
    painter: &egui::Painter,
    theme: &Theme,
    spec: &ChartSpec<'_>,
    plot: &Plot,
    ticks: &[i64],
    outer: Rect,
    font: &FontId,
) {
    const MIN_GAP: f32 = 6.0;
    let last = ticks.len().saturating_sub(1);
    let labels = tick_labels(ticks, spec.ticks, spec.zone);
    let spans: Vec<(f32, f32)> = ticks
        .iter()
        .enumerate()
        .zip(&labels)
        .map(|((k, at), label)| {
            let x = plot.x(*at);
            let w = painter
                .layout_no_wrap(label.clone(), font.clone(), theme.palette.ink_3)
                .size()
                .x;
            if k == 0 {
                (x, x + w)
            } else if k == last {
                (x - w, x)
            } else {
                (x - w / 2.0, x + w / 2.0)
            }
        })
        .collect();
    let mut kept_right = f32::NEG_INFINITY;
    let last_left = spans.get(last).map_or(f32::INFINITY, |s| s.0);
    for ((k, at), label) in ticks.iter().enumerate().zip(labels) {
        let x = plot.x(*at);
        painter.line_segment(
            [
                pos2(x, plot.rect.bottom()),
                pos2(x, plot.rect.bottom() + 4.0),
            ],
            Stroke::new(1.0, theme.palette.line_2),
        );
        let (left, right) = spans.get(k).copied().unwrap_or((x, x));
        let draw =
            k == 0 || k == last || (left >= kept_right + MIN_GAP && right + MIN_GAP <= last_left);
        if !draw {
            continue;
        }
        kept_right = right;
        let align = if k == 0 {
            egui::Align2::LEFT_BOTTOM
        } else if k == last {
            egui::Align2::RIGHT_BOTTOM
        } else {
            egui::Align2::CENTER_BOTTOM
        };
        painter.text(
            pos2(x, outer.bottom() - 4.0),
            align,
            label,
            font.clone(),
            theme.palette.ink_3,
        );
    }
}

fn dashed(painter: &egui::Painter, left: f32, right: f32, y: f32, colour: Color32) {
    painter.add(Shape::dashed_line(
        &[pos2(left, y), pos2(right, y)],
        Stroke::new(1.0, colour),
        2.0,
        3.0,
    ));
}

/// Diagonal hatching over `rect` (a missing run: not zero, not filled).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn hatch(painter: &egui::Painter, rect: Rect, colour: Color32) {
    let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let stroke = Stroke::new(1.5, colour);
    let mut x = rect.left() - rect.height();
    while x < rect.right() {
        clip.line_segment(
            [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())],
            stroke,
        );
        x += 6.0;
    }
}

/// The dashed cursor line, a dot per sample and the read-out box.
#[expect(
    clippy::float_arithmetic,
    clippy::cast_precision_loss,
    reason = "layout in points (rule A8)"
)]
fn hover_box(painter: &egui::Painter, theme: &Theme, plot: &Plot, hover: &Hover, lines: &[String]) {
    let p = &theme.palette;
    let x = plot.x(hover.at_millis);
    painter.add(Shape::dashed_line(
        &[pos2(x, plot.rect.top()), pos2(x, plot.rect.bottom())],
        Stroke::new(1.0, p.ink_3),
        3.0,
        2.0,
    ));
    for (index, row) in hover.rows.iter().enumerate() {
        if let Some(v) = row.value {
            painter.circle(
                pos2(x, plot.y(v)),
                3.0,
                colour(theme, index),
                Stroke::new(1.5, p.sheet),
            );
        }
    }
    let font = FontId::proportional(11.0);
    let galleys: Vec<_> = lines
        .iter()
        .enumerate()
        .map(|(k, line)| {
            let f = if k == 0 {
                theme::semibold_font(11.0)
            } else {
                font.clone()
            };
            painter.layout_no_wrap(line.clone(), f, p.ink)
        })
        .collect();
    let widest = galleys.iter().map(|g| g.size().x).fold(0.0_f32, f32::max);
    let size = vec2(widest + 16.0, 14.0 * galleys.len() as f32 + 8.0);
    let left = if x + 8.0 + size.x > plot.rect.right() {
        x - 8.0 - size.x
    } else {
        x + 8.0
    };
    let at = Rect::from_min_size(pos2(left, plot.rect.top() + 4.0), size);
    painter.rect(
        at,
        CornerRadius::same(5),
        p.sheet,
        Stroke::new(1.0, p.line_2),
        StrokeKind::Inside,
    );
    let mut y = at.top() + 4.0;
    for galley in galleys {
        painter.galley(Pos2::new(at.left() + 8.0, y), galley, p.ink);
        y += 14.0;
    }
}
