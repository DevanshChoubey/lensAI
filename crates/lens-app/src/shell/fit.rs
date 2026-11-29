//! Names that fit their place: a middle ellipsis by width, with the full name on hover (UXR-C1,
//! UXR-L1, UXR-O2 in `docs/plans/ux-recheck.md`).
//!
//! Which characters stay is decided in `lens-core` ([`lens_core::middle_ellipsis`], rule C5);
//! this module only measures how many fit in the width the layout gives.

use super::ContextView;
use egui::{Color32, FontId, Painter, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use lens_core::middle_ellipsis;

/// How many characters a context name keeps where the mock cuts it by count: the scope chip, the
/// status bar and a page's "on <context>" line (`mid(c.name, 32)` in `design/mock/index.html`).
pub const CONTEXT_CHIP_CHARS: usize = 32;

impl ContextView {
    /// The display name cut in the middle to at most `max_chars` characters.
    pub fn name_cut(&self, max_chars: usize) -> String {
        middle_ellipsis(&self.name, max_chars)
    }

    /// The tooltip for a context's name: the display name, and the kubeconfig name as written
    /// on a second line when it differs.
    pub fn name_tip(&self) -> String {
        if self.full == self.name {
            self.name.clone()
        } else {
            format!("{}\n{}", self.name, self.full)
        }
    }
}

/// The longest middle-ellipsis form of `text` (from [`lens_core::middle_ellipsis`]) whose width in
/// `font` is at most `max_width`. The whole text when it fits; at least the ellipsis alone.
pub fn mid_fit(painter: &Painter, text: &str, font: &FontId, max_width: f32) -> String {
    let width = |s: &str| {
        painter
            .layout_no_wrap(s.to_owned(), font.clone(), Color32::PLACEHOLDER)
            .size()
            .x
    };
    if width(text) <= max_width {
        return text.to_owned();
    }
    let count = text.chars().count();
    // The widest cut that fits: widths grow with the kept count, so search it.
    let (mut lo, mut hi) = (1_usize, count.saturating_sub(1));
    while lo < hi {
        let probe = lo + (hi - lo).div_ceil(2);
        if width(&middle_ellipsis(text, probe)) <= max_width {
            lo = probe;
        } else {
            hi = probe - 1;
        }
    }
    middle_ellipsis(text, lo)
}

/// Draws `text` as one line no wider than `max_width`, cut in the middle when it does not fit.
/// When cut, hovering shows `tip` (or the whole text).
pub fn mid_label(
    ui: &mut Ui,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
    tip: Option<&str>,
) -> Response {
    let shown = mid_fit(ui.painter(), text, &font, max_width.max(0.0));
    let galley = ui.painter().layout_no_wrap(shown.clone(), font, color);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(galley.size().x, galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    let cut = shown != text;
    // The accessible text is the drawn form, as an egui label's is; the tooltip has it whole.
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &shown));
    match tip {
        Some(tip) => response.on_hover_text(tip),
        None if cut => response.on_hover_text(text),
        None => response,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // derived: UXR-C1 ("never cut without a tooltip", "middle ellipsis") and the mock's `mid`.
    // The long name must come back no wider than the width given and keep both ends.
    #[test]
    fn a_long_name_is_cut_in_the_middle_to_the_width() {
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            let font = FontId::proportional(13.0);
            let name = "team-a-shared-services-admin@corp-k8s-07.example.internal";
            let shown = mid_fit(ui.painter(), name, &font, 150.0);
            let width = ui
                .painter()
                .layout_no_wrap(shown.clone(), font.clone(), Color32::WHITE)
                .size()
                .x;
            assert!(width <= 150.0, "{shown} is {width} wide");
            assert!(shown.starts_with("team-"), "{shown}");
            assert!(shown.ends_with(".internal"), "{shown}");
            assert!(shown.contains('\u{2026}'), "{shown}");
            assert_eq!(mid_fit(ui.painter(), "kind-dev", &font, 150.0), "kind-dev");
        });
        harness.run();
    }
}
