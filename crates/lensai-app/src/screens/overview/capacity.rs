//! The Capacity panel: CPU and memory use as ring gauges, with the time of the metrics (rule A2)
//! and the nodes left out of the totals, named. With no metrics server there are no rings, only
//! the words "No usage figures": use that was not measured is never drawn as 0% (rule A1).

use super::words::{cores, gib, ready_word};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Palette, Theme};
use egui::{Align2, CornerRadius, FontId, RichText, Sense, Shape, Stroke, Ui, pos2, vec2};
use egui_phosphor::regular::CLOUD_SLASH;
use lensai_core::{Capacity, NodeUsage, Overview, QueryResult, ResultScope, Snapshot, Tone};

/// The reason the backend gives when the metrics API is not served (`NO_METRICS` in `lensai-api`).
pub(super) const NO_METRICS: &str = "no metrics server";
/// Ring size and thickness (`.ring{width:92px}` with a 74 px hole).
const RING: f32 = 92.0;
const THICKNESS: f32 = 9.0;

/// The panel's body, by what the engine answered.
pub(super) fn body(
    ui: &mut Ui,
    theme: &Theme,
    zone: ClockZone,
    overview: Option<&Overview>,
    metrics: Option<&QueryResult<Vec<NodeUsage>>>,
) {
    let p = &theme.palette;
    let Some(overview) = overview else {
        quiet(ui, p, "Waiting for the first answer from the API server.");
        return;
    };
    match &overview.capacity {
        // Nothing is read: ring tracks with no arc and bars, never a 0% (rule A1).
        None => reading(ui, theme),
        Some(QueryResult::Value(snapshot)) => figures(ui, theme, zone, snapshot),
        Some(QueryResult::Unsupported { reason }) => {
            if matches!(metrics, Some(QueryResult::Unsupported { .. }))
                && reason.as_str() == NO_METRICS
            {
                no_usage(
                    ui,
                    theme,
                    "No usage figures",
                    "This cluster has no metrics server, so CPU and memory use are unknown. \
                     Requests and limits still show on each pod.",
                );
            } else {
                no_usage(
                    ui,
                    theme,
                    "Capacity cannot be worked out",
                    &format!("{reason}. CPU and memory use are unknown, which is not zero."),
                );
            }
        }
        Some(QueryResult::Error(error)) => no_usage(
            ui,
            theme,
            "Could not read node metrics",
            &format!("{error}. CPU and memory use are unknown, which is not zero."),
        ),
    }
}

/// The rings, the sample time and the nodes left out.
fn figures(ui: &mut Ui, theme: &Theme, zone: ClockZone, snapshot: &Snapshot<Capacity>) {
    let p = &theme.palette;
    let c = &snapshot.value;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 22.0;
        gauge(
            ui,
            p,
            "CPU",
            (c.cpu_percent, c.cpu_tone),
            &format!(
                "{} of {} cores",
                cores(c.cpu_used_millis),
                cores(c.cpu_allocatable_millis)
            ),
        );
        gauge(
            ui,
            p,
            "Memory",
            (c.memory_percent, c.memory_tone),
            &format!(
                "{} of {} GiB",
                gib(c.memory_used_bytes),
                gib(c.memory_allocatable_bytes)
            ),
        );
    });
    ui.add_space(14.0);
    let nodes = match c.nodes_counted {
        1 => "1 node".to_owned(),
        n => format!("{n} nodes"),
    };
    note(
        ui,
        p,
        &format!(
            "Usage from metrics-server, metrics at {} ({nodes} counted).",
            format_hms(c.sampled_at, zone)
        ),
    );
    if !c.excluded.is_empty() {
        let named: Vec<String> = c
            .excluded
            .iter()
            .map(|n| format!("{} ({})", n.node, ready_word(n.ready)))
            .collect();
        note(
            ui,
            p,
            &format!(
                "Left out of the totals and named here: {}.",
                named.join(", ")
            ),
        );
    }
    if let ResultScope::Partial { missing } = &snapshot.scope {
        let what = if missing.is_empty() {
            "part of what was asked is missing".to_owned()
        } else {
            missing.join("; ")
        };
        ui.label(
            RichText::new(format!("Partial: {what}."))
                .size(12.0)
                .color(p.warn),
        );
    }
}

fn note(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(p.ink_3));
}

/// The panel while the node metrics are not read: two ring tracks and bars, and the label.
fn reading(ui: &mut Ui, theme: &Theme) {
    let region = crate::skeleton::Region {
        what: "node metrics",
        from: "the metrics API",
        since: None,
    };
    let top = ui.cursor().min;
    crate::skeleton::label(ui, theme, &region);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        for _ in 0..2 {
            crate::skeleton::ring(ui, RING);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                crate::skeleton::bar(ui, 80.0, 10.0, crate::skeleton::BarTone::One);
                crate::skeleton::number(ui, 120.0);
            });
            ui.add_space(24.0);
        }
    });
    let rect = egui::Rect::from_min_max(top, ui.cursor().min.max(top + vec2(1.0, 1.0)));
    crate::skeleton::name_region(ui, rect, &region);
}

fn quiet(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).color(p.ink_3));
}

/// One gauge: the ring with its percent, and its name and "used of total" beside it.
fn gauge(ui: &mut Ui, p: &Palette, name: &str, share: (Option<u32>, Tone), of: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        ring(ui, p, share);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(
                RichText::new(name)
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            );
            ui.label(RichText::new(of).color(p.ink_3));
        });
    });
}

/// The ring (`.ring`): a track, an arc for the share, and the percent in the middle. No share (the
/// total is 0) draws the track only, with a dash instead of a number.
#[expect(clippy::float_arithmetic, reason = "geometry in points (rule A8)")]
fn ring(ui: &mut Ui, p: &Palette, (percent, tone): (Option<u32>, Tone)) {
    let (rect, response) = ui.allocate_exact_size(vec2(RING, RING), Sense::hover());
    let label = percent.map_or_else(|| "n/a".to_owned(), |n| format!("{n}%"));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("Ring {label}"))
    });
    let radius = (RING - THICKNESS) / 2.0;
    let centre = rect.center();
    ui.painter()
        .circle_stroke(centre, radius, Stroke::new(THICKNESS, p.sheet_3));
    if let Some(share) = percent.filter(|n| *n > 0) {
        // Past 100% the ring is full; the label says how far over.
        let turn = f32::from(u16::try_from(share.min(100)).unwrap_or(100)) / 100.0;
        let steps: u8 = 72;
        let points: Vec<_> = (0..=steps)
            .map(|i| {
                let t = turn * f32::from(i) / f32::from(steps);
                let angle = std::f32::consts::TAU * t - std::f32::consts::FRAC_PI_2;
                pos2(
                    centre.x + radius * angle.cos(),
                    centre.y + radius * angle.sin(),
                )
            })
            .collect();
        ui.painter().add(Shape::line(
            points,
            Stroke::new(THICKNESS, arc_color(p, tone)),
        ));
    }
    ui.painter().text(
        centre,
        Align2::CENTER_CENTER,
        label,
        theme::semibold_font(17.0),
        p.ink,
    );
}

/// The arc's colour: the mock's info blue while use is healthy (`.ring{--c:var(--info)}`), amber
/// and red from the engine's 80% and 90% thresholds. The engine's tone, not compared here.
fn arc_color(p: &Palette, tone: Tone) -> egui::Color32 {
    match tone {
        Tone::Ok | Tone::Idle => p.info,
        Tone::Warn => p.warn,
        Tone::Bad => p.bad,
    }
}

/// The empty state inside the panel (`.empty` with 18 px padding): an icon box, a title and why.
fn no_usage(ui: &mut Ui, theme: &Theme, title: &str, why: &str) {
    let p = &theme.palette;
    ui.vertical_centered(|ui| {
        ui.add_space(8.0);
        let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(12), p.sheet_2);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            CLOUD_SLASH,
            FontId::proportional(22.0),
            p.ink_3,
        );
        ui.add_space(12.0);
        ui.label(
            RichText::new(title)
                .font(theme::semibold_font(15.0))
                .color(p.ink),
        );
        ui.add_space(6.0);
        ui.label(RichText::new(why).color(p.ink_2));
        ui.add_space(8.0);
    });
}
