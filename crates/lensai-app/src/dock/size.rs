//! The dock's height (UXR-K2): a grip on its top edge drags it between [`MIN_HEIGHT`] and three
//! quarters of the window, and a double-click on the grip or Maximise fills the window but for
//! the bars above (the mock's `dockDrag` and `calc(100vh - 150px)`).

use super::{Dock, OPEN_HEIGHT};
use egui::{CursorIcon, Rect, Sense, Ui, WidgetInfo, WidgetType};

/// The lowest a dragged dock goes (`Math.max(120, …)`).
pub(super) const MIN_HEIGHT: f32 = 120.0;
/// What a maximised dock leaves above it (`calc(100vh - 150px)`).
const MAX_GAP: f32 = 150.0;
/// The grip's height on the top edge.
const GRIP: f32 = 6.0;

/// A dragged height kept between [`MIN_HEIGHT`] and three quarters of `window`.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn clamp(wanted: f32, window: f32) -> f32 {
    wanted.min(window * 0.75).max(MIN_HEIGHT)
}

/// The maximised height in a window `window` high.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn maximised(window: f32) -> f32 {
    (window - MAX_GAP).max(OPEN_HEIGHT.min(window))
}

impl Dock {
    /// The open dock's height in a window `window` high.
    pub(super) fn open_height(&self, window: f32) -> f32 {
        if self.maximised {
            maximised(window)
        } else {
            clamp(self.height, window)
        }
    }

    /// Maximise, or restore the dragged height.
    pub(super) fn toggle_maximised(&mut self) {
        self.maximised = !self.maximised;
    }

    /// Whether the dock is maximised.
    pub(super) fn is_maximised(&self) -> bool {
        self.maximised
    }
}

/// The grip along the top of `panel`: dragging sets the height, a double-click maximises.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn grip(ui: &Ui, dock: &mut Dock, panel: Rect, window: f32) {
    let rect = Rect::from_min_max(panel.min, egui::pos2(panel.max.x, panel.min.y + GRIP));
    let response = ui.interact(
        rect,
        egui::Id::new("terminal-dock-grip"),
        Sense::click_and_drag(),
    );
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Resize the terminal dock"));
    let response = response
        .on_hover_cursor(CursorIcon::ResizeVertical)
        .on_hover_text("Drag to resize, double-click to maximise");
    if response.double_clicked() {
        dock.toggle_maximised();
    } else if response.dragged() {
        let from = dock.open_height(window);
        dock.height = clamp(from - response.drag_delta().y, window);
        dock.maximised = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // derived: the mock's `dockDrag`, `Math.max(120, Math.min(innerHeight*0.75, …))`. A 900 point
    // window: three quarters is 675.
    #[test]
    fn a_dragged_height_stays_between_120_and_three_quarters() {
        assert!((clamp(40.0, 900.0) - 120.0).abs() < f32::EPSILON);
        assert!((clamp(400.0, 900.0) - 400.0).abs() < f32::EPSILON);
        assert!((clamp(800.0, 900.0) - 675.0).abs() < f32::EPSILON);
    }

    // derived: `calc(100vh - 150px)`: 900 - 150 = 750.
    #[test]
    fn maximised_leaves_150_above() {
        assert!((maximised(900.0) - 750.0).abs() < f32::EPSILON);
    }
}
