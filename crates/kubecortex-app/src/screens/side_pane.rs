//! The object side pane (`splitHtml`, `paneBar` and `.split.obj` in `design/mock/index.html`),
//! one container for every list that opens a detail: Pods, Deployments, Nodes, Secrets and the
//! generic kind lists.
//!
//! Owner feedback after using the app on a real cluster: "when we click on a pod a right pane
//! should open in single click and double click should expand that pane; currently only double
//! click works; the right pane should be expandable."
//!
//! - **Closed**: the list alone. **Open**: the list, narrowed, and the pane on the right, opened by
//!   a single click, and followed by the arrow keys. **Expanded**: the pane alone as the full
//!   detail page (double click, Enter, the expand button); the collapse button goes back.
//! - Esc steps back one mode ([`Pane::escape`]): expanded to open, open to closed.
//! - The pane's left edge is dragged to resize it: at least [`MIN_WIDTH`] and at most
//!   [`MAX_SHARE`] (80%) of the room, kept for the session in the egui context (like the row density).
//! - Under [`NARROWEST_SPLIT`] points the pane takes the whole width and the list waits behind it.
//!
//! The container knows nothing about what a pane shows: a screen draws its list and its detail
//! through [`Split`] and keeps one [`Pane`] for which row is open.

use crate::theme::{self, Theme};
use egui::{
    Align, Button, Id, Layout, PointerButton, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder,
    WidgetInfo, WidgetType, pos2, vec2,
};
use egui_phosphor::regular::{ARROWS_IN_SIMPLE, ARROWS_OUT_SIMPLE};

/// The pane's share of the window until it is dragged (owner request 2026-12-05: "about 50%").
const DEFAULT_SHARE: f32 = 0.5;
/// The least the list keeps beside a pane nobody dragged: a tick box, a pod's name with its middle
/// cut, and its status. Where the room is under twice this, the two halve it. With it the pane is
/// as wide as in the approved mock, which counts the list's 24 + 24 points of margin and the sheet's
/// right margin as room (`max(50%,min(50vw,100% - 440px))` there).
const LIST_ROOM: f32 = 378.0;
/// Narrowest the pane may be dragged.
pub(crate) const MIN_WIDTH: f32 = 320.0;
/// The most of the available width the pane may take (the mock's `r.width*0.8`; owner request
/// 2026-11-30: "stretchable to 80 percent").
pub(crate) const MAX_SHARE: f32 = 0.8;
/// Below this width the pane takes the whole width, and the list is behind it until it is closed.
pub(crate) const NARROWEST_SPLIT: f32 = 760.0;
/// Height of the pane's header row (`.pane-bar`).
const BAR_HEIGHT: f32 = 32.0;
/// Width of the grab area over the pane's left edge.
const GRIP: f32 = 7.0;
/// ... and this close to it, in points (the mock's 6 px).
const DOUBLE_CLICK_SLOP: f32 = 6.0;

/// How much of the pane's object is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Beside the list.
    #[default]
    Open,
    /// The whole width, the list hidden.
    Expanded,
}

/// What the user did to the pane itself in one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    /// The close button.
    Close,
    /// The expand button, or a double click.
    Expand,
    /// The collapse button.
    Collapse,
}

/// Which row's pane is open, and in which mode. `K` names a row.
#[derive(Debug, Clone)]
pub(crate) struct Pane<K> {
    key: Option<K>,
    mode: Mode,
}

impl<K> Default for Pane<K> {
    fn default() -> Self {
        Self {
            key: None,
            mode: Mode::Open,
        }
    }
}

impl<K: Clone + PartialEq> Pane<K> {
    /// The row whose pane is open.
    pub(crate) fn key(&self) -> Option<&K> {
        self.key.as_ref()
    }

    /// The mode, meaningful while a row is open.
    pub(crate) fn mode(&self) -> Mode {
        self.mode
    }

    /// Whether the pane is expanded over the list.
    pub(crate) fn is_expanded(&self) -> bool {
        self.key.is_some() && self.mode == Mode::Expanded
    }

    /// A single click or an arrow key: the pane shows `key`, keeping the mode it was in.
    pub(crate) fn select(&mut self, key: K) {
        if self.key.is_none() {
            self.mode = Mode::Open;
        }
        self.key = Some(key);
    }

    /// A double click or Enter: the pane shows `key`, expanded.
    pub(crate) fn expand(&mut self, key: K) {
        self.key = Some(key);
        self.mode = Mode::Expanded;
    }

    /// Closes the pane.
    pub(crate) fn close(&mut self) {
        self.key = None;
        self.mode = Mode::Open;
    }

    /// Esc: an expanded pane goes back beside the list, an open one closes. Returns whether
    /// the pane closed.
    pub(crate) fn escape(&mut self) -> bool {
        if self.key.is_some() && self.mode == Mode::Expanded {
            self.mode = Mode::Open;
            false
        } else {
            self.close();
            true
        }
    }

    /// Carries out what the user did to the pane's header.
    pub(crate) fn apply(&mut self, event: Event) {
        match event {
            Event::Close => self.close(),
            Event::Expand => self.mode = Mode::Expanded,
            Event::Collapse => self.mode = Mode::Open,
        }
    }

    /// Closes the pane when its row is `key` (the row is gone, or no longer in this context).
    pub(crate) fn close_if(&mut self, gone: impl Fn(&K) -> bool) {
        if self.key.as_ref().is_some_and(gone) {
            self.close();
        }
    }
}

fn narrow_id() -> Id {
    Id::new("lens-side-pane-narrow")
}

/// Whether this frame's pane covers the list (the window is too narrow for both): the pane's
/// header then carries a way back to the list (Wave 19, U20).
pub(crate) fn covers_list(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(narrow_id()))
        .unwrap_or(false)
}

/// Says, in a test, whether the pane covers the list this frame.
#[cfg(test)]
pub(crate) fn set_covers_list(ctx: &egui::Context, covers: bool) {
    ctx.data_mut(|d| d.insert_temp(narrow_id(), covers));
}

/// Where this frame's pane was drawn, for a layout test.
#[cfg(test)]
pub(crate) fn drawn_at(ctx: &egui::Context) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<Rect>(Id::new("lens-side-pane-rect")))
}

/// The header row of the pane whose content `ui` is drawing (`ui` is the pane's own scope).
pub(crate) fn bar_rect(ui: &Ui) -> Rect {
    Rect::from_min_size(ui.max_rect().min, vec2(ui.max_rect().width(), BAR_HEIGHT))
}

fn width_id() -> Id {
    Id::new("lens-side-pane-width")
}

fn pick_id() -> Id {
    Id::new("lens-side-pane-pick")
}

/// The width a pane in `room` points of width is drawn at: the dragged width, kept inside the
/// limits (clamped on use, not only on drag, so a smaller window never overflows).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn clamp_width(width: f32, room: f32) -> f32 {
    width.min(room * MAX_SHARE).max(MIN_WIDTH)
}

/// The width a pane nobody dragged takes of `room` points, in a window `window` points wide.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn default_width(window: f32, room: f32) -> f32 {
    (window * DEFAULT_SHARE)
        .min(room - LIST_ROOM)
        .max(room * DEFAULT_SHARE)
}

/// The width the pane was dragged to this session, if it was.
fn dragged_width(ctx: &egui::Context) -> Option<f32> {
    ctx.data(|d| d.get_temp::<f32>(width_id()))
}

/// Where and when a row was last clicked, to recognise a double click whose second click lands
/// on the pane that the first one opened.
#[derive(Debug, Clone, Copy)]
struct Pick {
    time: f64,
    pos: Pos2,
}

/// Call when a row was clicked (open or not): the second click of a double click may land on the
/// pane the first one opened, where the table never sees it.
pub(crate) fn picked(ctx: &egui::Context) {
    let pick = ctx.input(|i| {
        i.pointer
            .interact_pos()
            .map(|pos| Pick { time: i.time, pos })
    });
    if let Some(pick) = pick {
        ctx.data_mut(|d| d.insert_temp(pick_id(), pick));
    }
}

/// Whether this frame has the second click of a double click, at `pos`, on something that is not
/// the list (the first click's row has moved under the pane).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn second_click_in(ctx: &egui::Context, area: Rect) -> bool {
    let Some(pick) = ctx.data(|d| d.get_temp::<Pick>(pick_id())) else {
        return false;
    };
    // The window egui itself uses for a double click.
    let window = ctx.options(|o| o.input_options.max_double_click_delay);
    ctx.input(|i| {
        i.pointer.button_double_clicked(PointerButton::Primary)
            && i.pointer.interact_pos().is_some_and(|pos| {
                area.contains(pos)
                    && (pos - pick.pos).length() <= DOUBLE_CLICK_SLOP
                    && i.time - pick.time <= window
            })
    })
}

/// The rectangles of one frame's layout, and what to draw in them.
pub(crate) struct Split {
    /// Where the list goes; `None` when the pane has the whole width.
    pub list: Option<Rect>,
    /// Where the pane goes.
    pub pane: Rect,
    mode: Mode,
    /// The window is too narrow for both: the pane has the whole width in either mode.
    narrow: bool,
    /// This frame's click is the second one of a double click that landed on the pane.
    second_click: bool,
}

/// Lays out the space left in `ui`: `mode` is the open pane's mode.
pub(crate) fn begin(ui: &Ui, mode: Mode) -> Split {
    begin_wanting(ui, mode, 0.0)
}

/// Like [`begin`], for a pane whose content wants `wanted` points of width (a table that would
/// clip its columns in the default): until the user drags the pane, it is that wide, within the
/// limits. A dragged width is the user's and is kept.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn begin_wanting(ui: &Ui, mode: Mode, wanted: f32) -> Split {
    let full = ui.available_rect_before_wrap();
    let narrow = full.width() < NARROWEST_SPLIT;
    ui.ctx().data_mut(|d| d.insert_temp(narrow_id(), narrow));
    if narrow || mode == Mode::Expanded {
        return Split {
            list: None,
            pane: full,
            mode,
            narrow,
            second_click: false,
        };
    }
    let dragged = dragged_width(ui.ctx());
    let window = ui.ctx().content_rect().width();
    let width = clamp_width(
        dragged.unwrap_or_else(|| default_width(window, full.width()).max(wanted)),
        full.width(),
    );
    let pane = Rect::from_min_max(pos2(full.right() - width, full.top()), full.max);
    let list = Rect::from_min_max(full.min, pos2(pane.left(), full.bottom()));
    Split {
        list: Some(list),
        pane,
        mode,
        narrow,
        second_click: second_click_in(ui.ctx(), pane),
    }
}

impl Split {
    /// Draws the list in its rectangle, when there is one. The list's own `ui` is limited to it.
    pub(crate) fn list_ui(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
        if let Some(list) = self.list {
            ui.scope_builder(UiBuilder::new().max_rect(list), add);
        }
    }

    /// Draws the pane: its background and left rule, the header row (expand or collapse, close
    /// named `close_label`; the kind (`_kind`) is no longer drawn there, the head below says what
    /// the object is: Wave 19, U12), the content from `add`, and over the left edge the handle that
    /// resizes it. Returns what the user did to the header, or [`Event::Expand`] for the second
    /// click of a double click; in that frame the content takes no clicks.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(crate) fn pane_ui(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        (_kind, close_label): (&str, &str),
        add: impl FnOnce(&mut Ui),
    ) -> Option<Event> {
        let p = &theme.palette;
        // An expanded pane is the page itself: no raised sheet and no rule.
        if self.mode == Mode::Open {
            ui.painter().rect_filled(self.pane, 0.0, p.sheet);
            // One whole device pixel: a rule on a fractional x is drawn at half strength.
            let ppp = ui.ctx().pixels_per_point();
            let x = ((self.pane.left() * ppp).floor() + 0.5) / ppp;
            ui.painter()
                .vline(x, self.pane.y_range(), Stroke::new(1.0 / ppp, p.line));
        }
        let mut event = None;
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::new("lens-side-pane-rect"), self.pane));
        ui.scope_builder(UiBuilder::new().max_rect(self.pane), |ui| {
            event = self.bar(ui, theme, close_label);
            if self.second_click {
                ui.disable();
                event = Some(Event::Expand);
            }
            add(ui);
        });
        self.handle(ui, theme);
        event
    }

    /// The header row: the buttons at the right; the left is free for a back link (U20).
    fn bar(&self, ui: &mut Ui, theme: &Theme, close_label: &str) -> Option<Event> {
        let mut event = None;
        let rect = Rect::from_min_size(self.pane.min, vec2(self.pane.width(), BAR_HEIGHT));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(rect.shrink2(vec2(8.0, 0.0)))
                .layout(Layout::right_to_left(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if bar_button(ui, theme, theme::icons::X, close_label, "Close (Esc)") {
                    event = Some(Event::Close);
                }
                if !self.narrow {
                    let (glyph, name, hint, next) = match self.mode {
                        Mode::Open => (
                            ARROWS_OUT_SIMPLE,
                            "Expand",
                            "Expand to the full page (Enter, double click)",
                            Event::Expand,
                        ),
                        Mode::Expanded => (
                            ARROWS_IN_SIMPLE,
                            "Collapse",
                            "Collapse to list and pane (Esc)",
                            Event::Collapse,
                        ),
                    };
                    if bar_button(ui, theme, glyph, name, hint) {
                        event = Some(next);
                    }
                }
            },
        );
        // The content starts under the bar.
        ui.advance_cursor_after_rect(Rect::from_min_size(
            self.pane.min,
            vec2(self.pane.width(), BAR_HEIGHT),
        ));
        event
    }

    /// The handle over the pane's left edge. Drawn after the content so it wins the hit test.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    fn handle(&self, ui: &mut Ui, theme: &Theme) {
        if self.list.is_none() || self.mode == Mode::Expanded {
            return;
        }
        let strip = Rect::from_x_y_ranges(
            (self.pane.left() - GRIP / 2.0)..=(self.pane.left() + GRIP / 2.0),
            self.pane.y_range(),
        );
        let id = ui.id().with("side-pane-grip");
        let response = ui
            .interact(strip, id, Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Resize the pane"));
        // A press that moves nothing is not a resize: the pane keeps following the window.
        if response.dragged()
            && response.drag_delta() != egui::Vec2::ZERO
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let room = self.pane.right() - self.list.map_or(self.pane.left(), |l| l.left());
            let wanted = self.pane.right() - pointer.x;
            ui.ctx()
                .data_mut(|d| d.insert_temp(width_id(), clamp_width(wanted, room)));
            ui.ctx().request_repaint();
        }
        if response.hovered() || response.dragged() {
            ui.painter().vline(
                self.pane.left(),
                self.pane.y_range(),
                Stroke::new(3.0, theme.palette.accent),
            );
        }
    }
}

/// One icon button of the header row. True when clicked.
fn bar_button(ui: &mut Ui, theme: &Theme, glyph: &str, name: &str, hint: &str) -> bool {
    let response = ui.add(
        Button::new(RichText::new(glyph).size(15.0).color(theme.palette.ink_2))
            .frame(false)
            .min_size(vec2(28.0, 28.0)),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    response.on_hover_text(hint).clicked()
}

#[cfg(test)]
mod tests;
