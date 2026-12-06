//! The toast (`.toast` in `design/mock/index.html`): a dark pill at the bottom centre, drawn above
//! everything, so it moves clear of an open dialog and never covers the top bar.

use crate::shell::window_frame::TOP_BAND;
use crate::theme::Theme;
use egui::{Align2, Area, Context, CornerRadius, Frame, Id, Margin, Order, Rect, RichText, vec2};

/// How far the toast sits above the window's bottom edge (`.toast` in the mock).
const TOAST_UP: f32 = 44.0;
/// The gap between the toast and an open dialog it moves clear of.
const TOAST_GAP: f32 = 12.0;
/// The space kept either side of the toast: it wraps only where the window is narrower.
const TOAST_SIDE: f32 = 32.0;

/// `.toast`: a dark pill at the bottom centre, 44 points up. It moves clear of an open dialog
/// and stays below the top bar (see [`toast_up`]).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn toast(ctx: &Context, theme: &Theme, text: &str) {
    let p = theme.palette;
    let id = Id::new("confirm-toast");
    let up = toast_up(ctx, id);
    let wrap = (ctx.content_rect().width() - 2.0 * TOAST_SIDE).max(0.0);
    Area::new(id)
        .order(Order::Tooltip)
        .interactable(false)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -up))
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.ink)
                .corner_radius(CornerRadius::same(theme.radii.l))
                .shadow(theme.shadows.sh_2)
                .inner_margin(Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    // One line where the window allows: a long socket path otherwise wrapped
                    // into a toast tall enough to find no room beside the dialog.
                    ui.set_max_width(wrap);
                    ui.label(RichText::new(text).color(p.sheet));
                });
        });
}

/// How far above the window's bottom edge the toast's bottom goes (sizes from the last frame, as
/// egui keeps them).
fn toast_up(ctx: &Context, id: Id) -> f32 {
    let screen = ctx.content_rect();
    let (last, dialog) = ctx.memory(|m| {
        let dialog = m.top_modal_layer().and_then(|layer| m.area_rect(layer.id));
        (m.area_rect(id), dialog)
    });
    match (last, dialog) {
        (Some(last), Some(dialog)) => clear_of(screen, last.size().y, last.size().x, dialog),
        (None, _) | (_, None) => TOAST_UP,
    }
}

/// Where a toast `height` tall and `width` wide goes in `screen` with `dialog` open, as the
/// distance from the screen's bottom edge to the toast's bottom. In order:
/// 1. 44 points up, as the mock has it, when that does not touch the dialog;
/// 2. below the dialog, `TOAST_GAP` from it and from the bottom edge;
/// 3. above the dialog, `TOAST_GAP` from it and below the top bar (`TOP_BAND`), which holds the
///    tabs and the window buttons;
/// 4. in whatever space is left between the dialog and the bottom edge, or between the top bar
///    and the dialog, centred in it, when the toast fits there with smaller gaps;
/// 5. otherwise, with no spot that covers neither, just below the top bar over the dialog's
///    head. That is the least bad place: the dialog keeps its buttons at its foot and says what
///    it is in its title, which stays readable once the toast fades, while the top bar holds
///    the window's Close and the tabs, which must stay usable while the dialog is open.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn clear_of(screen: Rect, height: f32, width: f32, dialog: Rect) -> f32 {
    let top = screen.min.y + TOP_BAND;
    let at = |up: f32| {
        Rect::from_min_size(
            egui::pos2(screen.center().x - width / 2.0, screen.max.y - up - height),
            vec2(width, height),
        )
    };
    if !at(TOAST_UP).intersects(dialog) && at(TOAST_UP).min.y >= top {
        return TOAST_UP;
    }
    let below = screen.max.y - (dialog.max.y + TOAST_GAP + height);
    if below >= TOAST_GAP {
        return below;
    }
    if dialog.min.y - TOAST_GAP - height >= top {
        return screen.max.y - (dialog.min.y - TOAST_GAP);
    }
    let room_below = screen.max.y - dialog.max.y;
    if room_below >= height {
        return (room_below - height) / 2.0;
    }
    let room_above = dialog.min.y - top;
    if room_above >= height {
        return screen.max.y - dialog.min.y + (room_above - height) / 2.0;
    }
    screen.max.y - top - height
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    // provenance: derived from the order written on `clear_of` and the mock's `.toast` (44 points
    // up) and `.topbar{min-height:46px}`; a 1280 x 760 window, a toast 35 points tall.
    const SCREEN: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 760.0));

    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    fn spot(up: f32, height: f32) -> Rect {
        Rect::from_min_max(pos2(0.0, 760.0 - up - height), pos2(1280.0, 760.0 - up))
    }

    #[test]
    fn with_no_dialog_in_the_way_it_stays_44_points_up() {
        let dialog = Rect::from_min_max(pos2(369.0, 91.0), pos2(911.0, 500.0));
        assert_eq!(clear_of(SCREEN, 35.0, 500.0, dialog), 44.0);
    }

    #[test]
    fn a_tall_dialog_puts_it_in_the_space_between_the_bar_and_the_dialog() {
        // 46 to 91 is 45 points: no room for 12 + 35 + 12 above, nor below (745.8 to 760), but
        // the 35 point toast fits centred in the 45: top at 51, so 760 - 86 = 674 up.
        let dialog = Rect::from_min_max(pos2(369.0, 91.0), pos2(911.0, 745.8));
        let up = clear_of(SCREEN, 35.0, 500.0, dialog);
        assert_eq!(up, 674.0);
        let at = spot(up, 35.0);
        assert!(at.min.y >= 46.0 && at.max.y <= 91.0, "{at:?}");
    }

    #[test]
    fn with_room_nowhere_it_sits_just_below_the_bar() {
        // A 69 point toast fits neither in 46..91 nor in 745.8..760: its top goes at 46.
        let dialog = Rect::from_min_max(pos2(369.0, 91.0), pos2(911.0, 745.8));
        let up = clear_of(SCREEN, 69.0, 500.0, dialog);
        assert_eq!(spot(up, 69.0).min.y, 46.0);
    }
}
