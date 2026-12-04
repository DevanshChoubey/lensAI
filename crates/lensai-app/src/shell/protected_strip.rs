//! The protected-context strip across the top of the content (Wave 19, U4, owner decision 3): a
//! neutral strip (sheet fill, the lock icon, a bar in the context's own colour) that says the
//! context is protected. It is not the accent colour, which reads as a selection, and not an error
//! colour, because a protected context is not an error.

use super::ContextView;
use crate::theme::{self, Palette, Theme};
use egui::{
    Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    WidgetType,
};

/// Height of the strip: 12 px text, 6 px above and below, and the rule under it.
const HEIGHT: f32 = 30.0;
/// Width of the bar in the context's colour (`box-shadow: inset 3px 0 0 var(--pc)`).
const BAR: f32 = 3.0;

/// The strip's fill and the colour of its bar: the neutral sheet fill (the mock's `--sheet-2`)
/// and the context's own colour.
const fn colours(p: &Palette, context: &ContextView) -> (Color32, Color32) {
    (p.sheet_2, context.color)
}

/// The words of the strip (the mock's).
pub(super) fn words(name: &str) -> String {
    format!(
        "{name} is protected. Changes go through a pull request, so nothing is applied from here."
    )
}

/// Draws the strip for `context` when it is protected.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show(ui: &mut Ui, theme: &Theme, context: &ContextView) {
    let p = &theme.palette;
    if !context.protected {
        return;
    }
    let text = words(&context.full);
    let width = ui.available_width() - f32::from(super::bar::SHEET_RIGHT);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text));
    let painter = ui.painter();
    let (fill, bar) = colours(p, context);
    let radius = CornerRadius::same(theme.radii.m);
    painter.rect(
        rect,
        radius,
        fill,
        Stroke::new(1.0, p.line_2),
        StrokeKind::Inside,
    );
    painter.rect_filled(
        Rect::from_min_size(
            rect.min + Vec2::new(5.0, 7.0),
            Vec2::new(BAR, rect.height() - 14.0),
        ),
        2,
        bar,
    );
    let icon_at = rect.left_center() + Vec2::new(16.0 + 7.0, 0.0);
    painter.text(
        icon_at,
        Align2::CENTER_CENTER,
        theme::icons::LOCK_SIMPLE,
        egui::FontId::proportional(14.0),
        p.ink_2,
    );
    let galley = painter.layout_no_wrap(text.clone(), egui::FontId::proportional(12.0), p.ink);
    painter.galley(
        rect.left_center() + Vec2::new(16.0 + 14.0 + 8.0, -galley.size().y / 2.0),
        galley,
        p.ink,
    );
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    // derived: design/mock/NOTES.md decision 3 (approved): neutral, "sheet fill, lock, a bar in the
    // context's own colour", not the accent-soft strip that read as a selection or an error.
    #[test]
    fn the_strip_is_neutral_with_a_bar_in_the_contexts_colour() {
        for theme in [Theme::light(), Theme::dark()] {
            let p = theme.palette;
            let context = ContextView {
                color: Color32::from_rgb(0x2F, 0x7F, 0xA8),
                ..test_context()
            };
            let (fill, bar) = colours(&p, &context);
            assert_eq!(fill, p.sheet_2);
            assert_ne!(fill, p.accent_soft);
            assert_ne!(fill, p.bad_soft);
            assert_eq!(bar, Color32::from_rgb(0x2F, 0x7F, 0xA8));
        }
    }

    fn test_context() -> ContextView {
        use lensai_core::{ContextId, ContextInfo};
        let info = ContextInfo {
            id: ContextId("prod-payments".to_owned()),
            cluster: "prod-payments".to_owned(),
            server: "https://10.4.0.1:6443".to_owned(),
            user: "demo".to_owned(),
            namespace: None,
            source: "~/.kube/config".into(),
            is_current: false,
        };
        ContextView::from_info(0, &info, true, super::super::RailStatus::not_opened())
    }

    #[test]
    fn the_words_are_the_mocks() {
        assert_eq!(
            words("prod-payments"),
            "prod-payments is protected. Changes go through a pull request, so nothing is applied from here."
        );
    }
}
