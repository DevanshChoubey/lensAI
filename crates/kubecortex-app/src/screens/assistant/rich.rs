//! Small drawing helpers of the panel: inline code in a model's text, the source chip, a rule down
//! the left of a block, and the mock's buttons.

use crate::shell::ClockZone;
use crate::theme::{self, Theme};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Button, Color32, CornerRadius, FontFamily, FontId, Margin, Response, RichText, Sense, Shape,
    Stroke, Ui, vec2,
};
use egui_phosphor::regular::LINK_SIMPLE;
use kubecortex_core::Source;

/// Text with `` `code` `` spans in the mono face (the mock's `<code>`). The text is the model's
/// or the engine's, drawn as it came; only the spans are set apart.
pub(super) fn code_job(text: &str, theme: &Theme, color: Color32) -> LayoutJob {
    let p = &theme.palette;
    let plain = TextFormat {
        font_id: FontId::proportional(13.0),
        color,
        ..TextFormat::default()
    };
    let code = TextFormat {
        font_id: FontId::new(12.0, FontFamily::Monospace),
        color: p.ink,
        background: p.sheet_3,
        ..TextFormat::default()
    };
    let mut job = LayoutJob::default();
    for (i, part) in text.split('`').enumerate() {
        if part.is_empty() {
            continue;
        }
        job.append(
            part,
            0.0,
            if i % 2 == 1 {
                code.clone()
            } else {
                plain.clone()
            },
        );
    }
    job
}

/// A paragraph of the model's words with inline code.
pub(super) fn paragraph(ui: &mut Ui, theme: &Theme, text: &str, color: Color32) {
    ui.add(egui::Label::new(code_job(text, theme, color)).wrap());
}

/// A paragraph that starts with a bold `lead` (`<b>Not established:</b> ...`), on one wrapped line.
pub(super) fn paragraph_led(ui: &mut Ui, theme: &Theme, lead: &str, text: &str, color: Color32) {
    let mut job = LayoutJob::default();
    job.append(
        lead,
        0.0,
        TextFormat {
            font_id: theme::semibold_font(13.0),
            color,
            ..TextFormat::default()
        },
    );
    job.append(" ", 0.0, TextFormat::default());
    let body = code_job(text, theme, color);
    let offset = job.text.len();
    job.text.push_str(&body.text);
    for mut section in body.sections {
        section.byte_range = section.byte_range.start + offset..section.byte_range.end + offset;
        job.sections.push(section);
    }
    ui.add(egui::Label::new(job).wrap());
}

/// Draws `content`, then a rule down its left side (`.not-est`, `.no-src`).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn left_rule(ui: &mut Ui, color: Color32, dashed: bool, content: impl FnOnce(&mut Ui)) {
    let inner = egui::Frame::new()
        .inner_margin(Margin {
            left: 13,
            right: 0,
            top: 2,
            bottom: 2,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            content(ui);
        });
    let rect = inner.response.rect;
    let x = rect.min.x + 1.5;
    let line = [egui::pos2(x, rect.min.y), egui::pos2(x, rect.max.y)];
    let stroke = Stroke::new(3.0, color);
    if dashed {
        ui.painter()
            .extend(Shape::dashed_line(&line, stroke, 5.0, 3.0));
    } else {
        ui.painter().line_segment(line, stroke);
    }
}

/// A source chip (`.cite`): the link icon, the engine's label and the read's own freshness. `true`
/// when clicked. Stale freshness is drawn in the warning colour.
pub(super) fn chip(ui: &mut Ui, theme: &Theme, source: &Source, fresh: &str, stale: bool) -> bool {
    let p = &theme.palette;
    let mut job = LayoutJob::default();
    let main = TextFormat {
        font_id: FontId::proportional(12.0),
        color: p.info,
        ..TextFormat::default()
    };
    job.append(&format!("{LINK_SIMPLE} {}", source.label), 0.0, main);
    job.append(
        fresh,
        4.0,
        TextFormat {
            font_id: FontId::proportional(11.0),
            color: if stale { p.warn } else { p.ink_3 },
            ..TextFormat::default()
        },
    );
    let response = ui
        .add(egui::Label::new(job).sense(Sense::click()))
        .on_hover_text(format!(
            "Open this in the app. The assistant read it {fresh}."
        ))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.clicked()
}

/// A plain button (`.btn`).
pub(super) fn button(ui: &mut Ui, label: &str) -> Response {
    ui.add(Button::new(RichText::new(label).strong().size(13.0)).min_size(vec2(0.0, 30.0)))
}

/// A plain button with an icon in front.
pub(super) fn icon_button(ui: &mut Ui, icon: &str, label: &str) -> Response {
    ui.add(
        Button::new(RichText::new(format!("{icon} {label}")).strong().size(13.0))
            .min_size(vec2(0.0, 30.0)),
    )
}

/// The accent button (`.btn.primary`).
pub(super) fn primary(ui: &mut Ui, theme: &Theme, label: &str, enabled: bool) -> Response {
    let p = &theme.palette;
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(label).strong().size(13.0).color(p.accent_ink))
            .fill(p.accent)
            .stroke(Stroke::new(1.0, p.accent))
            .corner_radius(CornerRadius::same(theme.radii.m))
            .min_size(vec2(0.0, 30.0)),
    )
}

/// A bold 12-point label in the muted ink (`.who`).
pub(super) fn who(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(theme.palette.ink_3));
}

/// A 12-point muted line.
pub(super) fn muted(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(theme.palette.ink_3));
}

/// The first letter in capitals, for an engine reason that starts a sentence.
pub(super) fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// A freshness word for a chip, with whether it is stale.
pub(super) fn chip_of(ui: &mut Ui, theme: &Theme, source: &Source, zone: ClockZone) -> bool {
    let fresh = super::words::fresh(source.freshness, zone);
    let stale = matches!(source.freshness, kubecortex_core::Freshness::Stale { .. });
    chip(ui, theme, source, &fresh, stale)
}

/// Bold ink text at 13 points.
pub(super) fn strong(theme: &Theme, text: &str) -> RichText {
    RichText::new(text)
        .font(theme::semibold_font(13.0))
        .color(theme.palette.ink)
}
