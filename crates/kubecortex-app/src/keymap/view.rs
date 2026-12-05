//! The two places the table is drawn: the `?` overlay (`.keymap` in `design/mock/index.html`)
//! and the bottom hint bar (`.status .keys`). Both read [`super::BINDINGS`]; neither has a key
//! of its own.

use super::{Action, Group, HintOn, SECTIONS, hints, listed};
use crate::theme::{self, Palette, Theme};
use egui::{
    Align, Align2, Color32, Context, CornerRadius, FontId, Frame, Id, Layout, Margin, Modal,
    RichText, Sense, Stroke, Ui, WidgetInfo, WidgetType, vec2,
};

/// Height of the bottom bar (`grid-template-rows:1fr 28px`).
pub const HINT_BAR_HEIGHT: f32 = 28.0;
/// The overlay's width (`.keymap{width:780px}`).
const WIDTH: f32 = 780.0;
/// What the overlay keeps clear on each side of a narrow window.
const GUTTER: f32 = 32.0;
/// A row of the overlay (`.kr{padding:3px 0}` around a 19 px key cap, less the 3 px gap).
const ROW_HEIGHT: f32 = 22.0;
/// The scrim's distance from the top, as a fraction of the window (`padding-top:12vh`).
const TOP_FRACTION: f32 = 0.12;
/// A key cap's height: a 17 px line and a 1 px border on each side, less the border drawn inside.
const KBD_HEIGHT: f32 = 19.0;
/// The space between a key cap and its words.
const GAP: f32 = 5.0;
/// The overlay's columns to a row (`.kgrid{grid-template-columns:repeat(3,1fr)}`).
const COLUMNS: usize = 3;
/// The scrim colour: `rgba(10,14,18,.42)`; 0.42 of 255 is 107.
pub const SCRIM: Color32 = Color32::from_rgba_unmultiplied_const(10, 14, 18, 107);

/// Paints a key cap (`kbd`) with its top-left at `at` and returns its width: small text in a
/// bordered chip with a hairline under it.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_kbd(ui: &Ui, p: &Palette, at: egui::Pos2, text: &str) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(11.0), p.ink_2);
    let size = vec2((galley.size().x + 10.0).max(18.0), KBD_HEIGHT);
    let rect = egui::Rect::from_min_size(at, size);
    let painter = ui.painter();
    // `box-shadow:0 1px 0 var(--line-2)`.
    painter.rect_filled(
        rect.translate(vec2(0.0, 1.0)),
        CornerRadius::same(4),
        p.line_2,
    );
    painter.rect(
        rect,
        CornerRadius::same(4),
        p.sheet,
        Stroke::new(1.0, p.line_2),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        egui::pos2(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        p.ink_2,
    );
    size.x
}

/// Paints a key cap at the right end of `rect`, centred vertically (`.nav-find kbd{margin-left:auto}`).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub fn paint_kbd_trailing(ui: &Ui, p: &Palette, rect: egui::Rect, text: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(11.0), p.ink_2);
    let width = (galley.size().x + 10.0).max(18.0);
    let at = egui::pos2(
        rect.right() - 8.0 - width,
        rect.center().y - KBD_HEIGHT / 2.0,
    );
    paint_kbd(ui, p, at, text);
}

/// A key cap in the flow of `ui`. Its accessible name is the keys as written.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub fn kbd(ui: &mut Ui, p: &Palette, text: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(11.0), p.ink_2);
    let size = vec2((galley.size().x + 10.0).max(18.0), KBD_HEIGHT + 1.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    paint_kbd(ui, p, rect.min, text);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
}

/// A key cap and the words after it, as in the bottom bar and the palette's footer. It is one
/// widget named "keys: words" so that its words never answer for a screen's own label (a hint
/// "Pods" is not the sidebar's "Pods").
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub fn chip_and_label(ui: &mut Ui, p: &Palette, keys: &str, words: &str) {
    let chip = ui
        .painter()
        .layout_no_wrap(keys.to_owned(), FontId::proportional(11.0), p.ink_2);
    let text = ui
        .painter()
        .layout_no_wrap(words.to_owned(), FontId::proportional(12.0), p.ink_3);
    let chip_width = (chip.size().x + 10.0).max(18.0);
    let size = vec2(chip_width + GAP + text.size().x, KBD_HEIGHT + 1.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    paint_kbd(ui, p, rect.min, keys);
    ui.painter().galley(
        egui::pos2(
            rect.left() + chip_width + GAP,
            rect.center().y - text.size().y / 2.0,
        ),
        text,
        p.ink_3,
    );
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, format!("{keys}: {words}")));
}

/// Draws the bottom bar for the screen `on`: its keys on the left, without the `hidden` actions,
/// and `right` (the scope, the context and the connection button, `shell::status_right`) drawn
/// right to left at the right.
pub fn hint_bar(
    ui: &mut Ui,
    theme: &Theme,
    on: HintOn,
    hidden: &[Action],
    right: impl FnOnce(&mut Ui),
) {
    let chips: Vec<(&str, &str)> = hints(on)
        .filter(|b| !hidden.contains(&b.action))
        .map(|b| (b.display, b.word(on)))
        .collect();
    chip_bar(ui, theme, &chips, right);
}

/// Draws the bottom bar with exactly these `(keys, words)` chips, left to right, then `right`
/// right to left at the right. For a screen whose keys depend on its state (Wave 19 U24).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub fn chip_bar(ui: &mut Ui, theme: &Theme, chips: &[(&str, &str)], right: impl FnOnce(&mut Ui)) {
    let p = theme.palette;
    egui::Panel::bottom("keymap-hint-bar")
        .exact_size(HINT_BAR_HEIGHT)
        .resizable(false)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(p.chrome)
                .inner_margin(Margin::symmetric(14, 0)),
        )
        .show(ui, |ui| {
            // `.status{border-top:1px solid var(--line)}`.
            let rect = ui.max_rect();
            let top = rect.top() - 0.5;
            ui.painter()
                .hline(rect.x_range().expand(14.0), top, Stroke::new(1.0, p.line));
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for (keys, words) in chips {
                    chip_and_label(ui, &p, keys, words);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    right(ui);
                });
            });
        });
}

/// Draws the keyboard map as a modal. True when the user asked to close it by clicking outside.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub fn overlay(ctx: &Context, theme: &Theme) -> bool {
    let p = theme.palette;
    let screen = ctx.content_rect();
    let width = WIDTH.min(screen.width() - GUTTER).max(0.0);
    let id = Id::new("keymap-overlay");
    let area = Modal::default_area(id).anchor(
        Align2::CENTER_TOP,
        vec2(0.0, screen.height() * TOP_FRACTION),
    );
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .shadow(theme.shadows.modal);
    let response = Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(SCRIM)
        .show(ctx, |ui| {
            ui.set_width(width);
            Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 20,
                    top: 18,
                    bottom: 8,
                })
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Keyboard map")
                            .font(theme::semibold_font(14.0))
                            .color(p.ink),
                    );
                });
            Frame::new()
                .inner_margin(Margin {
                    left: 20,
                    right: 20,
                    top: 0,
                    bottom: 20,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 20.0;
                    // Three columns to a row, as the mock's `.kgrid` wraps them: the table's
                    // groups, then the tab keys' sections.
                    ui.columns(COLUMNS, |columns| {
                        for (column, group) in columns.iter_mut().zip(Group::ALL) {
                            let rows = listed(group).map(|b| (b.display, b.label));
                            group_column(column, &p, group.title(), rows);
                        }
                    });
                    ui.add_space(14.0);
                    ui.columns(COLUMNS, |columns| {
                        for (column, section) in columns.iter_mut().zip(SECTIONS) {
                            let rows = section.rows.iter().map(|r| (r.display, r.label));
                            group_column(column, &p, section.title, rows);
                        }
                    });
                });
        });
    response.should_close()
}

/// One column: a heading and a row per (keys, words).
fn group_column<'a>(
    ui: &mut Ui,
    p: &Palette,
    title: &str,
    rows: impl Iterator<Item = (&'a str, &'a str)>,
) {
    // `.kr{padding:3px 0}`: rows 25 px apart.
    ui.spacing_mut().item_spacing.y = 3.0;
    ui.label(
        RichText::new(title)
            .font(theme::semibold_font(13.0))
            .color(p.ink),
    );
    ui.add_space(8.0);
    for (display, label) in rows {
        let size = vec2(ui.available_width(), ROW_HEIGHT);
        // The key cap first, from the right, so a long label is cut short rather than drawn
        // under it.
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            kbd(ui, p, display);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let words = RichText::new(label).size(12.0).color(p.ink_2);
                ui.add(egui::Label::new(words).truncate());
            });
        });
    }
}
