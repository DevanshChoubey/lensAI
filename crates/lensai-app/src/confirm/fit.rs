//! Keeps a confirmation inside the window: the header and the footer stay in view and the body
//! scrolls when the whole would be taller than the room below the dialog's top.
//!
//! From `.dialog{max-height:calc(88vh - 16px)}` in `design/mock/index.html` (UXW12-1): the scrim's
//! top padding is 12vh, so the dialog may use the rest of the window less a 16 point margin.

use egui::{Id, ScrollArea, Ui};

/// Space kept under the dialog (`- 16px`).
const BOTTOM_MARGIN: f32 = 16.0;
/// The body never shrinks below this, however short the window; the dialog then scrolls as a
/// whole with the window rather than hiding the body.
const MIN_BODY: f32 = 48.0;
/// The footer's height before it has been drawn once: a 32 point button row with its margins.
const FOOTER_GUESS: f32 = 64.0;

/// One dialog's layout for one frame: [`Fit::begin`] before the header, then [`Fit::body`], then
/// [`Fit::footer`].
pub(super) struct Fit {
    id: Id,
    max: f32,
    start: f32,
}

impl Fit {
    /// Starts a dialog whose top edge sits `top` points down a window `screen_height` tall.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn begin(ui: &Ui, id: Id, screen_height: f32, top: f32) -> Self {
        Self {
            id,
            max: (screen_height - top - BOTTOM_MARGIN).max(0.0),
            start: ui.cursor().top(),
        }
    }

    /// Draws the body, in a scroll area once it no longer fits between the header and the footer
    /// within the dialog's limit. A body that fits is drawn as it is, so its layout never lags a
    /// frame behind its content; the switch either way takes effect on the next frame, which is
    /// requested at once.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn body<R>(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        let header = ui.cursor().top() - self.start;
        let footer = ui
            .data(|d| d.get_temp::<f32>(self.footer_key()))
            .unwrap_or(FOOTER_GUESS);
        let room = (self.max - header - footer).max(MIN_BODY);
        let scrolling = ui
            .data(|d| d.get_temp::<bool>(self.scroll_key()))
            .unwrap_or(false);
        let (inner, height) = if scrolling {
            let out = ScrollArea::vertical()
                .id_salt(self.id.with("body"))
                .max_height(room)
                .auto_shrink([false, true])
                .show(ui, add);
            (out.inner, out.content_size.y)
        } else {
            let before = ui.cursor().top();
            let inner = add(ui);
            (inner, ui.cursor().top() - before)
        };
        let scroll = height > room;
        if scroll != scrolling {
            ui.data_mut(|d| d.insert_temp(self.scroll_key(), scroll));
            ui.ctx().request_repaint();
        }
        inner
    }

    /// Draws the footer and remembers its height for the next frame's body.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub(super) fn footer<R>(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        let before = ui.cursor().top();
        let inner = add(ui);
        let height = ui.cursor().top() - before;
        ui.data_mut(|d| d.insert_temp(self.footer_key(), height));
        inner
    }

    fn scroll_key(&self) -> Id {
        self.id.with("body-scrolls")
    }

    fn footer_key(&self) -> Id {
        self.id.with("footer-height")
    }
}
