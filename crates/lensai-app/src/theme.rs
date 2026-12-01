//! The app's look: colour tokens, radii, shadows, spacing, fonts and icons.
//!
//! Every value mirrors the `:root` block of `design/mock/index.html`, the design contract
//! (rule F5). Change the mock first, then this file. `Palette::light` and `Palette::dark` hold one
//! field per CSS token; [`Theme`] adds the radii, shadows and spacing; [`install`] loads the fonts
//! and applies both themes to an egui context, and [`apply`] applies one.

use egui::{
    Color32, Context, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Margin, Shadow, Stroke, Style, TextStyle, Vec2, Visuals,
};
use egui_phosphor::Variant;
use std::collections::BTreeMap;

/// Geist Regular (SIL OFL 1.1, see `assets/fonts/OFL.txt`).
const GEIST_REGULAR: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
/// Geist Medium (SIL OFL 1.1, weight 500: row names, as the mock's `font-weight:500`).
const GEIST_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Geist-Medium.ttf");
/// Geist semi-bold, the mock's 600 weight (headings, names).
const GEIST_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
/// Geist Mono Regular, for hashes, images and YAML.
const GEIST_MONO: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");

/// Font family name of the Phosphor fill variant (select with [`fill_font`]).
const PHOSPHOR_FILL: &str = "phosphor-fill";
/// Font family name of Geist semi-bold (select with [`semibold_font`]).
const SEMIBOLD: &str = "geist-semibold";
/// Font family name of Geist Medium (select with [`medium_font`]).
const MEDIUM: &str = "geist-medium";

/// Phosphor icon codepoints used by the mock, as `&str` glyphs for labels and buttons.
///
/// Regular weight by default; draw an icon with [`fill_font`] to get the fill variant.
pub mod icons {
    #[allow(
        unused_imports,
        reason = "a palette of glyphs for the screens (tasks E and F); not every one is drawn yet"
    )]
    pub use egui_phosphor::regular::{
        ARROW_CLOCKWISE, ARROW_SQUARE_OUT, BELL, BRACKETS_CURLY, CARET_DOWN, CARET_RIGHT,
        CARET_UP_DOWN, CIRCLE, CIRCLE_HALF, CIRCLES_THREE, CLOCK_COUNTER_CLOCKWISE, CUBE, CYLINDER,
        DATABASE, FILE_CODE, FOLDERS, GAUGE, GEAR, GLOBE, GRAPH, HARD_DRIVE, HARD_DRIVES, HOUSE,
        IDENTIFICATION_CARD, KEY, LIGHTNING, LIST, LOCK, LOCK_SIMPLE, MAGNIFYING_GLASS, MOON,
        PACKAGE, PENCIL_SIMPLE, PLUGS_CONNECTED, PLUS, SCROLL, SHARE_NETWORK, SHIELD_CHECK,
        SPARKLE, SQUARES_FOUR, STACK, STACK_SIMPLE, SUN, TERMINAL_WINDOW, TOOLBOX, TRASH, USERS,
        WARNING, X,
    };
    pub use egui_phosphor::regular::{ARROWS_IN_SIMPLE, ARROWS_OUT_SIMPLE, MINUS, SQUARE};
}

/// A colour from `0xRRGGBB`.
const fn rgb(hex: u32) -> Color32 {
    let [_, r, g, b] = hex.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

/// The mock's colour tokens, one field per CSS custom property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// True for the dark palette.
    pub dark: bool,
    /// `--chrome`: window chrome (rail, sidebar, tab bar).
    pub chrome: Color32,
    /// `--sheet`: working surfaces.
    pub sheet: Color32,
    /// `--sheet-2`: hover, insets, table header.
    pub sheet_2: Color32,
    /// `--sheet-3`: pressed, tracks.
    pub sheet_3: Color32,
    /// `--ink`: primary text.
    pub ink: Color32,
    /// `--ink-2`: secondary text.
    pub ink_2: Color32,
    /// `--ink-3`: meta text.
    pub ink_3: Color32,
    /// `--line`: dividers.
    pub line: Color32,
    /// `--line-2`: inputs, strong dividers.
    pub line_2: Color32,
    /// `--accent`: focus, selection, primary.
    pub accent: Color32,
    /// `--accent-ink`: text on the accent.
    pub accent_ink: Color32,
    /// `--accent-soft`: selected row background.
    pub accent_soft: Color32,
    /// `--accent-line`: border on soft accent.
    pub accent_line: Color32,
    /// `--ok`: healthy.
    pub ok: Color32,
    /// `--ok-soft`: healthy pill background.
    pub ok_soft: Color32,
    /// `--warn`: degraded or stale.
    pub warn: Color32,
    /// `--warn-soft`: warning pill background.
    pub warn_soft: Color32,
    /// `--bad`: failing.
    pub bad: Color32,
    /// `--bad-soft`: failing pill background.
    pub bad_soft: Color32,
    /// `--info`: informational.
    pub info: Color32,
    /// `--info-soft`: info pill background.
    pub info_soft: Color32,
    /// `--on-bad`: text on a `bad` fill (destructive buttons).
    pub on_bad: Color32,
    /// The "none" status (never seen, no data): the mock's `.ring-av` default `--h`, which is
    /// `--line-2`.
    pub none: Color32,
}

impl Palette {
    /// The light palette (`:root`).
    pub const fn light() -> Self {
        Self {
            dark: false,
            chrome: rgb(0x00F5_F6F8),
            sheet: rgb(0x00FF_FFFF),
            sheet_2: rgb(0x00F4_F5F8),
            sheet_3: rgb(0x00EC_EEF2),
            ink: rgb(0x000F_1419),
            ink_2: rgb(0x004A_5562),
            ink_3: rgb(0x005F_6B7A),
            line: rgb(0x00E5_E8ED),
            line_2: rgb(0x00D6_DBE2),
            accent: rgb(0x00B0_236C),
            accent_ink: rgb(0x00FF_FFFF),
            accent_soft: rgb(0x00FB_EAF3),
            accent_line: rgb(0x00F0_C3DB),
            ok: rgb(0x0014_7A4E),
            ok_soft: rgb(0x00E3_F5EC),
            warn: rgb(0x008A_5204),
            warn_soft: rgb(0x00FD_F1DC),
            bad: rgb(0x00C0_352B),
            bad_soft: rgb(0x00FC_E8E6),
            info: rgb(0x0025_63A6),
            info_soft: rgb(0x00E6_EFFA),
            on_bad: rgb(0x00FF_FFFF),
            none: rgb(0x00D6_DBE2),
        }
    }

    /// The dark palette (`:root[data-theme="dark"]`).
    pub const fn dark() -> Self {
        Self {
            dark: true,
            chrome: rgb(0x000C_0E11),
            sheet: rgb(0x0012_1519),
            sheet_2: rgb(0x0018_1C21),
            sheet_3: rgb(0x0020_252C),
            ink: rgb(0x00E8_EBEF),
            ink_2: rgb(0x00AE_B6C1),
            ink_3: rgb(0x008C_96A4),
            line: rgb(0x0022_272E),
            line_2: rgb(0x002E_343D),
            accent: rgb(0x00F2_7AB9),
            accent_ink: rgb(0x001A_0C14),
            accent_soft: rgb(0x002C_1623),
            accent_line: rgb(0x005A_2A45),
            ok: rgb(0x005C_CB98),
            ok_soft: rgb(0x0012_291F),
            warn: rgb(0x00E9_AE57),
            warn_soft: rgb(0x002E_2312),
            // Wave 19 U4: no longer pink-red, so it does not read as the accent.
            bad: rgb(0x00EF_8A6B),
            bad_soft: rgb(0x0034_1A10),
            info: rgb(0x007D_B2EC),
            info_soft: rgb(0x0013_2538),
            on_bad: rgb(0x001A_0E0D),
            none: rgb(0x002E_343D),
        }
    }
}

/// How many colours the categorical chart palette has (`--c19-0` to `--c19-7`).
pub const SERIES_COLORS: usize = 8;

/// Width of the accent bar on a selected row, conversation or dropdown choice (Wave 19 U4: the
/// mock's `inset 3px 0 0 var(--accent)`).
pub const SELECTED_BAR_WIDTH: f32 = 3.0;

impl Palette {
    /// The fill of a selected row, conversation or dropdown choice (Wave 19 U4: `--sheet-3`, not
    /// the raspberry `accent_soft`). Draw [`Palette::selected_bar`] down its left edge,
    /// [`SELECTED_BAR_WIDTH`] wide.
    pub const fn selected_fill(&self) -> Color32 {
        self.sheet_3
    }

    /// The bar on the left edge of a selected row (`--accent`), [`SELECTED_BAR_WIDTH`] wide.
    pub const fn selected_bar(&self) -> Color32 {
        self.accent
    }

    /// The categorical chart palette (`--c19-0` to `--c19-7`, Wave 19 U4): eight colours with no
    /// red or pink, so a series is never mistaken for a failure or for the selection.
    pub const fn series(&self) -> [Color32; SERIES_COLORS] {
        if self.dark {
            [
                rgb(0x007D_B2EC),
                rgb(0x004F_C1B0),
                rgb(0x00A9_94F0),
                rgb(0x00B5_C060),
                rgb(0x009A_A8B8),
                rgb(0x00D9_A54A),
                rgb(0x006C_C4E8),
                rgb(0x00C2_B39C),
            ]
        } else {
            [
                rgb(0x0025_63A6),
                rgb(0x000F_7A6E),
                rgb(0x006B_4FC8),
                rgb(0x006E_7A1F),
                rgb(0x0056_636F),
                rgb(0x008A_5A00),
                rgb(0x002F_7FA8),
                rgb(0x007A_6A55),
            ]
        }
    }

    /// The colour of chart series `index`; series past the eighth start the palette again.
    pub fn series_color(&self, index: usize) -> Color32 {
        // `index % SERIES_COLORS` is always in range; the fallback only keeps the lookup total.
        self.series()
            .get(index % SERIES_COLORS)
            .copied()
            .unwrap_or(self.ink_3)
    }
}

/// Whether chart series `index` is drawn dashed: every second one, so colour is never the only
/// way to tell two series apart (Wave 19 U4 and U27).
pub const fn series_dashed(index: usize) -> bool {
    index % 2 == 1
}

/// The colours of the mock's `CONTEXTS` array, in order (`kind-dev`, `staging-eu`,
/// `prod-payments`, `edge-lab`). They are per-context choices, the same in both themes; a user's
/// own context colours come from settings later.
pub const CONTEXT_COLORS: [Color32; lensai_core::COLOR_SLOTS] = [
    rgb(0x002B_6390),
    rgb(0x001C_7550),
    rgb(0x00A3_166F),
    rgb(0x009A_5C06),
    rgb(0x005B_4BB7),
    rgb(0x000F_7482),
    rgb(0x00B2_3B2E),
    rgb(0x004D_5B6B),
];

/// Text on a context's coloured badge (`.ring-av .av{color:#fff}`), the same in both themes.
pub const CONTEXT_INK: Color32 = rgb(0x00FF_FFFF);

/// Corner radii in points (`--r-s`, `--r-m`, `--r-l`, `--r-xl`, and the pill).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Radii {
    /// `--r-s`: 6 (Wave 22, Y5).
    pub s: u8,
    /// `--r-m`: 8.
    pub m: u8,
    /// `--r-l`: 12.
    pub l: u8,
    /// `--r-xl`: 16, the sheet's top-left corner.
    pub xl: u8,
    /// The pill (`border-radius:999px`): fully round buttons and fields. egui's corner radius is
    /// a `u8`, and it clamps a radius to half the shorter side, so the largest value is "999".
    pub pill: u8,
}

impl Radii {
    /// The mock's radii.
    pub const fn mock() -> Self {
        Self {
            s: 6,
            m: 8,
            l: 12,
            xl: 16,
            pill: u8::MAX,
        }
    }
}

/// Elevation shadows. egui draws one layer with an unsigned spread, so each token keeps the
/// mock's most visible layer and drops the negative spread (`-4px`, `-16px`); alphas are the CSS
/// alphas times 255, rounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shadows {
    /// `--sh-1`: `0 1px 2px` (resting card).
    pub sh_1: Shadow,
    /// `--sh-2`: `0 4px 12px` (popover, tooltip).
    pub sh_2: Shadow,
    /// `--shadow`: `0 24px 48px` light, `0 24px 60px` dark (modal).
    pub modal: Shadow,
}

impl Shadows {
    /// Light-theme shadows (ink-tinted).
    pub const fn light() -> Self {
        Self {
            sh_1: shadow(1, 2, 13, true),
            sh_2: shadow(4, 12, 20, true),
            modal: shadow(24, 48, 71, true),
        }
    }

    /// Dark-theme shadows (black).
    pub const fn dark() -> Self {
        Self {
            sh_1: shadow(1, 2, 102, false),
            sh_2: shadow(6, 16, 153, false),
            modal: shadow(24, 60, 204, false),
        }
    }
}

/// A single-layer shadow offset `y` down, `blur` wide, with the given alpha. `tinted` uses the
/// light theme's ink `rgb(15,20,25)`, otherwise black.
const fn shadow(y: i8, blur: u8, alpha: u8, tinted: bool) -> Shadow {
    let color = if tinted {
        Color32::from_rgba_unmultiplied_const(15, 20, 25, alpha)
    } else {
        Color32::from_rgba_unmultiplied_const(0, 0, 0, alpha)
    };
    Shadow {
        offset: [0, y],
        blur,
        spread: 0,
        color,
    }
}

/// Spacing and sizes in points. Layout values, so floats are fine here (rule A8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    /// Gap between neighbouring widgets, horizontally.
    pub item_x: f32,
    /// Gap between neighbouring widgets, vertically.
    pub item_y: f32,
    /// Button padding, horizontal.
    pub button_x: f32,
    /// Button padding, vertical.
    pub button_y: f32,
    /// Minimum height of a clickable control.
    pub control_height: f32,
    /// Indent of nested content.
    pub indent: f32,
    /// Window inner margin on all sides.
    pub window_margin: i8,
}

impl Spacing {
    /// The mock's rhythm: 13px body, 28px controls, 8px gaps.
    pub const fn mock() -> Self {
        Self {
            item_x: 8.0,
            item_y: 6.0,
            button_x: 10.0,
            button_y: 4.0,
            control_height: 28.0,
            indent: 16.0,
            window_margin: 12,
        }
    }
}

/// Everything [`apply`] needs: one palette plus the shared radii, shadows and spacing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Colour tokens.
    pub palette: Palette,
    /// Corner radii.
    pub radii: Radii,
    /// Elevation shadows.
    pub shadows: Shadows,
    /// Spacing and control sizes.
    pub spacing: Spacing,
}

impl Theme {
    /// The light theme.
    pub const fn light() -> Self {
        Self {
            palette: Palette::light(),
            radii: Radii::mock(),
            shadows: Shadows::light(),
            spacing: Spacing::mock(),
        }
    }

    /// The dark theme.
    pub const fn dark() -> Self {
        Self {
            palette: Palette::dark(),
            radii: Radii::mock(),
            shadows: Shadows::dark(),
            spacing: Spacing::mock(),
        }
    }

    /// The egui theme slot this theme fills.
    fn slot(&self) -> egui::Theme {
        if self.palette.dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        }
    }
}

/// Body text size in points (the mock's `font-size:13px`).
const BODY_SIZE: f32 = 13.0;

/// The egui text styles with the mock's sizes: body 13, small 11, mono 12, heading 20 (`h1`).
fn text_styles() -> BTreeMap<TextStyle, FontId> {
    BTreeMap::from([
        (
            TextStyle::Small,
            FontId::new(11.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Body,
            FontId::new(BODY_SIZE, FontFamily::Proportional),
        ),
        (
            TextStyle::Button,
            FontId::new(BODY_SIZE, FontFamily::Proportional),
        ),
        (
            TextStyle::Heading,
            FontId::new(20.0, FontFamily::Name(SEMIBOLD.into())),
        ),
        (
            TextStyle::Monospace,
            FontId::new(12.0, FontFamily::Monospace),
        ),
    ])
}

/// The egui `Style` for one theme.
fn style_for(theme: &Theme) -> Style {
    let p = &theme.palette;
    let r = &theme.radii;
    let s = &theme.spacing;
    let mut visuals = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = p.chrome;
    visuals.window_fill = p.sheet;
    visuals.extreme_bg_color = p.sheet;
    visuals.faint_bg_color = p.sheet_2;
    visuals.code_bg_color = p.sheet_2;
    visuals.window_stroke = Stroke::new(1.0, p.line);
    visuals.window_shadow = theme.shadows.modal;
    visuals.popup_shadow = theme.shadows.sh_2;
    visuals.window_corner_radius = CornerRadius::same(r.l);
    visuals.menu_corner_radius = CornerRadius::same(r.m);
    visuals.hyperlink_color = p.accent;
    // Wave 22, Y7: a hand over buttons, checkboxes and selectable labels; egui leaves disabled ones
    // and plain text on the arrow. Custom widgets: see `hand_over_clickables`.
    visuals.interact_cursor = Some(CursorIcon::PointingHand);
    visuals.warn_fg_color = p.warn;
    visuals.error_fg_color = p.bad;
    visuals.override_text_color = None;
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.0, p.accent_ink);

    let w = &mut visuals.widgets;
    let corner = CornerRadius::same(r.m);
    w.noninteractive.bg_fill = p.sheet;
    w.noninteractive.weak_bg_fill = p.sheet;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.ink_2);
    w.inactive.bg_fill = p.sheet_2;
    w.inactive.weak_bg_fill = p.sheet_2;
    w.inactive.bg_stroke = Stroke::new(1.0, p.line_2);
    w.inactive.fg_stroke = Stroke::new(1.0, p.ink);
    w.hovered.bg_fill = p.sheet_3;
    w.hovered.weak_bg_fill = p.sheet_3;
    w.hovered.bg_stroke = Stroke::new(1.0, p.line_2);
    w.hovered.fg_stroke = Stroke::new(1.5, p.ink);
    w.active.bg_fill = p.sheet_3;
    w.active.weak_bg_fill = p.sheet_3;
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.5, p.ink);
    w.open.bg_fill = p.sheet_2;
    w.open.weak_bg_fill = p.sheet_2;
    w.open.bg_stroke = Stroke::new(1.0, p.line_2);
    w.open.fg_stroke = Stroke::new(1.0, p.ink);
    for state in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        state.corner_radius = corner;
    }

    let mut style = Style {
        visuals,
        text_styles: text_styles(),
        ..Style::default()
    };
    style.spacing.item_spacing = Vec2::new(s.item_x, s.item_y);
    style.spacing.button_padding = Vec2::new(s.button_x, s.button_y);
    style.spacing.interact_size.y = s.control_height;
    style.spacing.indent = s.indent;
    style.spacing.window_margin = Margin::same(s.window_margin);
    style
}

/// Id of the list of widgets that act but keep the arrow (see [`keep_arrow`]).
const KEEP_ARROW: &str = "keep-arrow-ids";

/// Marks a widget as one that senses clicks or drags but is not a control (the bar's empty
/// space that moves the window), so [`hand_over_clickables`] leaves the arrow over it. Call it
/// each frame the widget is drawn.
pub fn keep_arrow(ctx: &Context, id: egui::Id) {
    ctx.data_mut(|d| {
        let ids = d.get_temp_mut_or_default::<Vec<egui::Id>>(egui::Id::new(KEEP_ARROW));
        if !ids.contains(&id) {
            ids.push(id);
        }
    });
}

/// The hand pointer for custom widgets (Wave 22, Y7). egui's `interact_cursor` only reaches its
/// own `Button`; a row or tile drawn by hand with `Sense::click()` gets no hand from it. Call
/// this once at the end of every frame: when the pointer is over an enabled widget that senses
/// clicks, and nothing has chosen a cursor (a text field says text, a resize handle says
/// resize, a link says hand), the hand is set. Disabled widgets and plain text keep the arrow.
pub fn hand_over_clickables(ctx: &Context) {
    let keep: Vec<egui::Id> = ctx
        .data_mut(|d| d.remove_temp::<Vec<egui::Id>>(egui::Id::new(KEEP_ARROW)))
        .unwrap_or_default();
    if ctx.output(|o| o.cursor_icon) != CursorIcon::Default {
        return;
    }
    let hovered: Vec<egui::Id> =
        ctx.viewport(|v| v.interact_widgets.hovered.iter().copied().collect());
    let acts = hovered.into_iter().any(|id| {
        !keep.contains(&id)
            && ctx
                .read_response(id)
                .is_some_and(|r| r.enabled() && r.sense.senses_click())
    });
    if acts {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
}

/// A round icon button (Wave 22, Y5): a sheet fill, a hairline edge and the 1 px soft shadow, a
/// full pill. `glyph` is a Phosphor icon, `label` the tooltip and accessible name. The bar reuses
/// it for its toolbar buttons.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub fn round_icon_button(
    ui: &mut egui::Ui,
    theme: &Theme,
    glyph: &str,
    label: &str,
    size: f32,
) -> egui::Response {
    let p = &theme.palette;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(theme.radii.pill);
        let painter = ui.painter();
        painter.add(theme.shadows.sh_1.as_shape(rect, radius));
        let fill = if response.hovered() {
            p.sheet_3
        } else {
            p.sheet
        };
        painter.rect_filled(rect, radius, fill);
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, p.line),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            glyph,
            FontId::proportional(size * 0.5),
            p.ink_2,
        );
    }
    response.on_hover_text(label)
}

/// Apply `theme` to the egui theme slot it belongs to (dark or light). If that slot is the one in
/// use, the change shows on the next frame.
pub fn apply(ctx: &Context, theme: &Theme) {
    ctx.set_style_of(theme.slot(), style_for(theme));
}

/// The font definitions: Geist first in Proportional, Geist Mono first in Monospace, egui's
/// defaults kept behind them as fallback, Phosphor regular as an icon fallback, plus the named
/// families for Geist semi-bold and Phosphor fill.
pub fn font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    for (name, bytes) in [
        ("geist", GEIST_REGULAR),
        (MEDIUM, GEIST_MEDIUM),
        (SEMIBOLD, GEIST_SEMIBOLD),
        ("geist-mono", GEIST_MONO),
    ] {
        fonts
            .font_data
            .insert(name.to_owned(), FontData::from_static(bytes).into());
    }
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "geist".to_owned());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "geist-mono".to_owned());
    for weight in [MEDIUM, SEMIBOLD] {
        let mut family = vec![weight.to_owned()];
        family.extend(
            fonts
                .families
                .get(&FontFamily::Proportional)
                .cloned()
                .unwrap_or_default(),
        );
        fonts
            .families
            .insert(FontFamily::Name(weight.into()), family);
    }
    egui_phosphor::add_to_fonts(&mut fonts, Variant::Regular);
    egui_phosphor::add_font_bytes_as_family(&mut fonts, PHOSPHOR_FILL, Variant::Fill.font_bytes());
    fonts
}

/// A font for Phosphor fill icons at `size` points.
pub fn fill_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(PHOSPHOR_FILL.into()))
}

/// A Geist Medium font at `size` points (the mock's 500 weight: row names, button labels).
pub fn medium_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM.into()))
}

/// A Geist semi-bold font at `size` points (the mock's 600 weight).
pub fn semibold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// One-time setup at startup: load the fonts and apply the light and dark themes, so egui's own
/// system-theme following (the default preference) picks the right one and follows changes.
pub fn install(ctx: &Context) {
    ctx.set_fonts(font_definitions());
    apply(ctx, &Theme::light());
    apply(ctx, &Theme::dark());
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from design/mock/index.html :root (the design contract, rule F5)
    #[test]
    fn light_tokens_match_the_mock() {
        let p = Palette::light();
        assert_eq!(p.chrome, Color32::from_rgb(0xF5, 0xF6, 0xF8));
        assert_eq!(p.ink, Color32::from_rgb(0x0F, 0x14, 0x19));
        assert_eq!(p.accent, Color32::from_rgb(0xB0, 0x23, 0x6C));
        assert_eq!(p.ok, Color32::from_rgb(0x14, 0x7A, 0x4E));
        assert_eq!(p.bad_soft, Color32::from_rgb(0xFC, 0xE8, 0xE6));
    }

    // provenance: derived from design/mock/index.html :root[data-theme="dark"] (rule F5)
    #[test]
    fn dark_tokens_match_the_mock() {
        let p = Palette::dark();
        assert!(p.dark);
        assert_eq!(p.sheet, Color32::from_rgb(0x12, 0x15, 0x19));
        assert_eq!(p.accent, Color32::from_rgb(0xF2, 0x7A, 0xB9));
        assert_eq!(p.accent_line, Color32::from_rgb(0x5A, 0x2A, 0x45));
        assert_eq!(p.info, Color32::from_rgb(0x7D, 0xB2, 0xEC));
    }

    // provenance: derived from design/mock/index.html, Wave 19 block (U4): the dark `--bad` is
    // #EF8A6B with `--bad-soft` #341A10; the light ones are unchanged.
    #[test]
    fn dark_bad_moves_off_the_accent_and_light_bad_stays() {
        assert_eq!(Palette::dark().bad, Color32::from_rgb(0xEF, 0x8A, 0x6B));
        assert_eq!(
            Palette::dark().bad_soft,
            Color32::from_rgb(0x34, 0x1A, 0x10)
        );
        assert_eq!(Palette::light().bad, Color32::from_rgb(0xC0, 0x35, 0x2B));
    }

    // provenance: derived from the mock's `--c19-0..7` (light, then dark) and the selected row rule
    // `background:var(--sheet-3)` with `inset 3px 0 0 var(--accent)`.
    #[test]
    fn selection_and_series_tokens_match_the_mock() {
        let (l, d) = (Palette::light(), Palette::dark());
        assert_eq!(l.selected_fill(), l.sheet_3);
        assert_eq!(d.selected_bar(), d.accent);
        assert!((SELECTED_BAR_WIDTH - 3.0).abs() < f32::EPSILON);
        assert_eq!(l.series_color(0), Color32::from_rgb(0x25, 0x63, 0xA6));
        assert_eq!(l.series_color(7), Color32::from_rgb(0x7A, 0x6A, 0x55));
        assert_eq!(d.series_color(2), Color32::from_rgb(0xA9, 0x94, 0xF0));
        assert_eq!(d.series_color(7), Color32::from_rgb(0xC2, 0xB3, 0x9C));
        assert_eq!(
            l.series_color(8),
            l.series_color(0),
            "the ninth series starts again"
        );
        assert!(!series_dashed(0) && series_dashed(1) && !series_dashed(2));
    }

    // provenance: derived from the brief for U4: a categorical palette with no red or pink. A hue
    // is red or pink when red clearly leads both other channels (r > g + 60 and r > b + 60; the brown #8A5A00 leads by 48) or
    // red and blue both lead green by 60 (magenta); each mock colour is checked by that hand rule.
    #[test]
    fn no_series_colour_is_red_or_pink() {
        for p in [Palette::light(), Palette::dark()] {
            for c in p.series() {
                let (r, g, b) = (i32::from(c.r()), i32::from(c.g()), i32::from(c.b()));
                assert!(!(r > g + 60 && r > b + 60), "{c:?} is red");
                assert!(!(r > g + 60 && b > g + 60), "{c:?} is pink");
            }
        }
    }

    // provenance: derived from the CONTEXTS array and :root radii/shadows in design/mock/index.html
    #[test]
    fn context_colours_radii_and_shadows_match_the_mock() {
        assert_eq!(CONTEXT_COLORS[2], Color32::from_rgb(0xA3, 0x16, 0x6F));
        assert_eq!(
            Radii::mock(),
            Radii {
                s: 6,
                m: 8,
                l: 12,
                xl: 16,
                pill: 255
            }
        );
        // --sh-1 light: rgba(15,20,25,.05) -> alpha 0.05 * 255 = 12.75 -> 13
        let sh = Shadows::light().sh_1;
        assert_eq!((sh.offset, sh.blur, sh.color.a()), ([0, 1], 2, 13));
    }

    fn pointer_harness(
        add: impl FnMut(&mut egui::Ui) + 'static,
    ) -> egui_kittest::Harness<'static, ()> {
        let mut add = add;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(Vec2::new(300.0, 120.0))
            .build_ui(move |ui| {
                add(ui);
                hand_over_clickables(ui.ctx());
            });
        install(&harness.ctx);
        harness.run();
        harness
    }

    fn cursor_over(harness: &mut egui_kittest::Harness<'_, ()>, at: egui::Pos2) -> CursorIcon {
        harness.hover_at(at);
        harness.run();
        harness.output().platform_output.cursor_icon
    }

    // provenance: derived from Wave 22 Y7 (design/mock/NOTES.md): "a hand pointer on everything
    // that acts, the arrow on disabled controls and plain text, the text cursor in fields".
    #[test]
    fn the_pointer_is_a_hand_on_a_button_and_an_arrow_on_text_and_disabled_controls() {
        let mut text = String::new();
        let mut harness = pointer_harness(move |ui| {
            ui.horizontal(|ui| {
                let _ = ui.button("Act");
                ui.add_enabled(false, egui::Button::new("Off"));
                ui.add(egui::Label::new("Plain words").selectable(false));
                ui.label("Copy me");
                ui.text_edit_singleline(&mut text);
            });
        });
        use egui_kittest::kittest::{NodeT, Queryable};
        let centre = |harness: &egui_kittest::Harness<'_, ()>, label: &str| {
            let b = harness
                .get_by_label(label)
                .accesskit_node()
                .raw_bounds()
                .expect("bounds");
            #[expect(clippy::cast_possible_truncation, reason = "test geometry")]
            egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
        };
        let act = centre(&harness, "Act");
        let off = centre(&harness, "Off");
        let plain = centre(&harness, "Plain words");
        assert_eq!(cursor_over(&mut harness, act), CursorIcon::PointingHand);
        assert_eq!(cursor_over(&mut harness, off), CursorIcon::Default);
        assert_eq!(cursor_over(&mut harness, plain), CursorIcon::Default);
        // A selectable label (egui's default, so a pod name can be copied) shows the text cursor.
        let copy = centre(&harness, "Copy me");
        assert_eq!(cursor_over(&mut harness, copy), CursorIcon::Text);
        let field = harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .accesskit_node()
            .raw_bounds()
            .expect("bounds");
        #[expect(clippy::cast_possible_truncation, reason = "test geometry")]
        let in_field = egui::pos2(
            ((field.x0 + field.x1) / 2.0) as f32,
            ((field.y0 + field.y1) / 2.0) as f32,
        );
        assert_eq!(cursor_over(&mut harness, in_field), CursorIcon::Text);
    }

    // provenance: derived from Wave 22 Y7: a row drawn by hand with `Sense::click()` acts, so it
    // gets the hand (egui's own interact_cursor reaches only its Button); a handle that only
    // drags, or a region marked `keep_arrow`, keeps the arrow.
    #[test]
    fn a_hand_drawn_clickable_gets_the_hand_and_a_marked_region_keeps_the_arrow() {
        let mut harness = pointer_harness(|ui| {
            let (_, row) = ui.allocate_exact_size(Vec2::new(100.0, 30.0), egui::Sense::click());
            let _ = row;
            let (_, bar) =
                ui.allocate_exact_size(Vec2::new(100.0, 30.0), egui::Sense::click_and_drag());
            keep_arrow(ui.ctx(), bar.id);
            ui.allocate_exact_size(Vec2::new(100.0, 30.0), egui::Sense::drag());
        });
        let row = egui::pos2(20.0, 15.0);
        let bar = egui::pos2(20.0, 15.0 + 30.0 + 8.0 + 15.0);
        let handle = egui::pos2(20.0, 15.0 + 2.0 * 38.0 + 8.0);
        assert_eq!(cursor_over(&mut harness, row), CursorIcon::PointingHand);
        assert_eq!(cursor_over(&mut harness, bar), CursorIcon::Default);
        assert_eq!(cursor_over(&mut harness, handle), CursorIcon::Default);
    }

    // provenance: derived from Wave 22 Y5 (design/mock/NOTES.md, "corners larger throughout"):
    // the mock's small, medium, large and extra-large radii, and a pill that clamps to half the side.
    #[test]
    fn the_pill_is_the_largest_radius_and_applies_to_the_widget_corners() {
        let r = Radii::mock();
        assert_eq!((r.s, r.m, r.l, r.xl), (6, 8, 12, 16));
        assert!(r.pill > r.xl);
        let ctx = Context::default();
        install(&ctx);
        let style = ctx.style_of(egui::Theme::Dark);
        assert_eq!(style.visuals.window_corner_radius, CornerRadius::same(12));
        assert_eq!(style.visuals.menu_corner_radius, CornerRadius::same(8));
        assert_eq!(
            style.visuals.interact_cursor,
            Some(CursorIcon::PointingHand)
        );
    }

    #[test]
    fn apply_sets_the_surfaces_from_the_palette() {
        let ctx = Context::default();
        install(&ctx);
        let dark = ctx.style_of(egui::Theme::Dark);
        assert_eq!(dark.visuals.panel_fill, Palette::dark().chrome);
        assert_eq!(dark.visuals.selection.bg_fill, Palette::dark().accent);
        let light = ctx.style_of(egui::Theme::Light);
        assert_eq!(light.visuals.window_fill, Palette::light().sheet);
        assert_eq!(light.text_styles[&TextStyle::Body].size, 13.0);
    }

    #[test]
    fn fonts_put_geist_first_and_keep_the_egui_fallback() {
        let fonts = font_definitions();
        let prop = &fonts.families[&FontFamily::Proportional];
        assert_eq!(prop.first().map(String::as_str), Some("geist"));
        assert!(prop.len() > 2, "egui default fonts stay as fallback");
        let mono = &fonts.families[&FontFamily::Monospace];
        assert_eq!(mono.first().map(String::as_str), Some("geist-mono"));
        assert!(
            fonts
                .families
                .contains_key(&FontFamily::Name(PHOSPHOR_FILL.into()))
        );
    }

    #[test]
    fn medium_is_its_own_family_with_the_fallback_behind_it() {
        // provenance: observed: design/mock/index.html, `.set-row` names and `.btn` are
        // `font-weight:500`; docs/plans/decisions.md "Geist Medium" row adds the weight.
        let fonts = font_definitions();
        let medium = &fonts.families[&FontFamily::Name(MEDIUM.into())];
        assert_eq!(medium.first().map(String::as_str), Some(MEDIUM));
        assert!(medium.iter().any(|name| name == "geist"));
        assert_eq!(medium_font(13.0).family, FontFamily::Name(MEDIUM.into()));
        assert_ne!(GEIST_MEDIUM, GEIST_REGULAR);
        assert!(
            GEIST_MEDIUM.len() > 1000,
            "the embedded file is a real font"
        );
    }
}
