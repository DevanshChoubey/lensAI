//! An object's name in a list: cut in the middle when the column is narrow, so two names that
//! differ only at the end ("...-lm5sd", "...-x2v9p") still read apart (owner request 2026-12-05).

use crate::shell::mid_fit;
use egui::{Color32, FontId, Label, Response, RichText, TextStyle, Ui, WidgetInfo, WidgetType};

/// The font of a name that has none of its own.
pub(super) fn body(ui: &Ui) -> FontId {
    TextStyle::Body.resolve(ui.style())
}

/// Draws `name` on one line in the room left in `ui`. A cut name shows in full on hover; screen
/// readers always get it whole.
pub(super) fn name_cell(ui: &mut Ui, name: &str, font: FontId, color: Color32) -> Response {
    let shown = mid_fit(ui.painter(), name, &font, ui.available_width());
    let text = RichText::new(&shown).font(font).color(color);
    let response = ui.add(Label::new(text).selectable(false).extend());
    whole_name(response, name, &shown)
}

/// Gives a label drawn as `shown` its whole `name`, for screen readers and on hover.
pub(super) fn whole_name(response: Response, name: &str, shown: &str) -> Response {
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, name));
    if shown == name {
        response
    } else {
        response.on_hover_text(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    // provenance: derived from the owner's request 2026-12-05: two pods whose names differ only
    // at the end must read apart in a narrow list, and the whole name stays available.
    #[test]
    fn names_that_differ_only_at_the_end_read_apart_when_cut() {
        const NAMES: [&str; 2] = [
            "payments-gateway-66b4d7c8f-lm5sd",
            "payments-gateway-66b4d7c8f-x2v9p",
        ];
        let mut harness = Harness::new_ui(|ui| {
            ui.set_max_width(170.0);
            let font = body(ui);
            let [a, b] = NAMES.map(|name| mid_fit(ui.painter(), name, &font, 170.0));
            assert_ne!(a, b);
            assert!(a.ends_with("lm5sd") && b.ends_with("x2v9p"), "{a} {b}");
            for name in NAMES {
                let drawn = name_cell(ui, name, font.clone(), Color32::BLACK);
                assert!(drawn.rect.width() <= 170.0);
            }
        });
        harness.run();
        harness.get_by_label(NAMES[0]);
        harness.get_by_label(NAMES[1]);
    }
}
