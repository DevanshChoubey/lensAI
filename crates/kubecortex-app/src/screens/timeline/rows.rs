//! The Timeline's rows: time and kind, the object, what happened and who wrote it, and for a
//! change a Diff toggle. Everything drawn is a [`TimelineRow`] from `Api::timeline`.

use super::{Key, MOST_ROWS, State};
use crate::screens::pill::{PillTone, pill};
use crate::shell::{ContentCtx, format_hms};
use crate::theme::{self, Theme};
use egui::text::LayoutJob;
use egui::{Label, RichText, Sense, TextFormat, Ui, WidgetInfo, WidgetType};
use kubecortex_api::timeline::{TimelineKind, TimelineRow, TimelineView};
use kubecortex_core::sanitize_log_text;

use crate::screens::Request;

const WHEN: f32 = 84.0;
const OBJECT_SHARE: f32 = 0.3;
/// The least the object column narrows to; its name wraps below that, it is not cut.
const OBJECT_LEAST: f32 = 120.0;
/// The least "What, and by" narrows to before the When column goes.
const WHAT_LEAST: f32 = 160.0;
/// Room taken by the gaps between columns.
const GAPS: f32 = 28.0;

/// A cell of fixed width, so the columns line up.
fn fixed(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            add(ui);
        },
    );
}

/// The chip of a row: its words and tone.
pub(super) fn chip(row: &TimelineRow) -> (&'static str, PillTone) {
    match (row.kind, row.warning) {
        (TimelineKind::Event, true) => ("Event", PillTone::Warn),
        (TimelineKind::Event, false) => ("Event", PillTone::Idle),
        (TimelineKind::Spec, _) => ("Spec", PillTone::Idle),
        (TimelineKind::Status, _) => ("Status", PillTone::Idle),
    }
}

/// `Kind, namespace` or `Kind, cluster-scoped`.
pub(super) fn where_text(row: &TimelineRow) -> String {
    let kind = sanitize_log_text(row.object_kind.clone());
    match &row.namespace {
        Some(ns) => format!("{kind}, {}", sanitize_log_text(ns.clone())),
        None => format!("{kind}, cluster-scoped"),
    }
}

/// The words of a row: an event's reason in bold and its message, or what changed.
pub(super) fn summary_job(ui: &Ui, theme: &Theme, row: &TimelineRow) -> LayoutJob {
    let p = theme.palette;
    let mut job = LayoutJob::default();
    let body = egui::TextStyle::Body.resolve(ui.style());
    let plain = TextFormat::simple(body, p.ink);
    if let Some(reason) = &row.reason {
        job.append(
            &format!("{} ", sanitize_log_text(reason.clone())),
            0.0,
            TextFormat::simple(theme::semibold_font(13.5), p.ink),
        );
    }
    job.append(&sanitize_log_text(row.summary.clone()), 0.0, plain);
    if row.count > 1 {
        job.append(
            &format!(" \u{d7}{}", row.count),
            0.0,
            TextFormat::simple(egui::TextStyle::Body.resolve(ui.style()), p.ink_3),
        );
    }
    job
}

/// The diff of a change as lines: a Secret's is key names and sizes, with no value.
pub(super) fn diff_lines(row: &TimelineRow) -> Vec<(String, DiffTone)> {
    let secret = row.object_kind == "Secret";
    let mut out = Vec::new();
    if secret {
        out.push(("data (key names and sizes only)".to_owned(), DiffTone::Head));
    }
    for l in &row.diff {
        let (path, before, after) = (&l.path, &l.before, &l.after);
        let label = if secret {
            path.strip_prefix("data[")
                .and_then(|p| p.strip_suffix(']'))
                .unwrap_or(path)
                .to_owned()
        } else {
            out.push((sanitize_log_text(path.clone()), DiffTone::Head));
            String::new()
        };
        let show = |v: &str| {
            if label.is_empty() {
                sanitize_log_text(v.to_owned())
            } else {
                format!("{label}: {}", sanitize_log_text(v.to_owned()))
            }
        };
        if let Some(b) = before {
            out.push((format!("-   {}", show(b)), DiffTone::Removed));
        }
        if let Some(a) = after {
            out.push((format!("+   {}", show(a)), DiffTone::Added));
        }
    }
    out
}

/// How a diff line is tinted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DiffTone {
    Head,
    Removed,
    Added,
}

/// Draws a diff block (`pre.code`).
pub(super) fn diff_block(ui: &mut Ui, theme: &Theme, lines: &[(String, DiffTone)]) {
    let p = theme.palette;
    egui::Frame::new()
        .fill(p.sheet)
        .stroke(egui::Stroke::new(1.0, p.line))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 1.0;
            for (text, tone) in lines {
                let (ink, fill) = match tone {
                    DiffTone::Head => (p.ink_2, egui::Color32::TRANSPARENT),
                    DiffTone::Removed => (p.bad, p.bad_soft),
                    DiffTone::Added => (p.ok, p.ok_soft),
                };
                egui::Frame::new().fill(fill).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(Label::new(RichText::new(text).monospace().color(ink)).wrap());
                });
            }
        });
}

/// Draws the feed's rows.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn table(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    view: &TimelineView,
    _out: &mut Vec<Request>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let width = ui.available_width();
    // Beside a pane the columns narrow, then When goes ("1 column hidden"), as other lists do; no
    // text runs under the pane.
    let when = width >= WHEN + OBJECT_LEAST + WHAT_LEAST + GAPS;
    let fixed_w = if when { WHEN + GAPS } else { GAPS / 2.0 };
    let object_w = (width * OBJECT_SHARE).clamp(OBJECT_LEAST, 340.0);
    let what_w = (width - fixed_w - object_w).max(WHAT_LEAST);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let head = |t: &str| RichText::new(t.to_owned()).font(theme::semibold_font(12.0)).color(p.ink_3);
        if when {
            fixed(ui, WHEN, |ui| {
                ui.label(head("When"));
            });
        }
        fixed(ui, object_w, |ui| {
            ui.label(head("Object"));
        });
        ui.label(head("What, and by"));
        ui.label(RichText::new("(i)").color(p.ink_3)).on_hover_text(
            "The field manager that wrote a change (from managedFields). Not a person. The API server does not say who wrote an event, so none is shown for events.",
        );
    });
    ui.separator();
    for row in view.rows.iter().take(MOST_ROWS) {
        draw_row(ui, ctx, state, row, (when, object_w, what_w));
    }
    if !when {
        ui.add(
            Label::new(RichText::new("1 column hidden").size(12.0).color(p.ink_3))
                .selectable(false),
        )
        .on_hover_text("When. Close the pane or make it narrower to see it.");
    }
}

fn draw_row(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    row: &TimelineRow,
    (when, object_w, what_w): (bool, f32, f32),
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let (label, tone) = chip(row);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if when {
            fixed(ui, WHEN, |ui| {
                ui.label(RichText::new(format_hms(row.at, ctx.view.zone)).color(p.ink_2));
                pill(ui, &p, tone, label);
            });
        }
        fixed(ui, object_w, |ui| {
            let name = sanitize_log_text(row.object_name.clone());
            let r = ui.add(
                Label::new(
                    RichText::new(&name)
                        .font(theme::semibold_font(13.5))
                        .color(p.ink),
                )
                .selectable(false)
                .wrap()
                .sense(Sense::click()),
            );
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
            let key = Key::Object {
                namespace: row.namespace.clone(),
                kind: row.object_kind.clone(),
                name: row.object_name.clone(),
            };
            if r.double_clicked() {
                state.pane.expand(key);
            } else if r.clicked() {
                state.pane.select(key);
            }
            ui.label(RichText::new(where_text(row)).size(11.5).color(p.ink_3));
        });
        fixed(ui, what_w, |ui| {
            ui.add(Label::new(summary_job(ui, &theme, row)).wrap());
            if !row.diff.is_empty() {
                let open = state.diffs.contains(&row.id);
                let text = format!(
                    "{} Diff",
                    if open {
                        egui_phosphor::regular::CARET_DOWN
                    } else {
                        egui_phosphor::regular::CARET_RIGHT
                    }
                );
                let r = ui.add(egui::Button::new(RichText::new(text).color(p.ink_2)).frame(false));
                r.widget_info(|| {
                    WidgetInfo::selected(
                        WidgetType::Button,
                        true,
                        open,
                        format!("Diff of {}", row.object_name),
                    )
                });
                if r.clicked() && !state.diffs.remove(&row.id) {
                    state.diffs.insert(row.id.clone());
                }
            }
            if let Some(by) = &row.by {
                ui.label(
                    RichText::new(sanitize_log_text(by.clone()))
                        .monospace()
                        .size(11.5)
                        .color(p.ink_2),
                );
            }
            if !row.diff.is_empty() && state.diffs.contains(&row.id) {
                ui.add_space(2.0);
                diff_block(ui, &theme, &diff_lines(row));
            }
        });
    });
    ui.separator();
}
