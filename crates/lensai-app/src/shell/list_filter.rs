//! The list filter (Wave 14, the mock's `lfField`): one field per list screen, in the header row.
//! `/` puts the cursor in it; Esc clears it, and a second Esc leaves it, so a third reaches the
//! list (the side pane). While it has text it is tinted and shows "N of M" and a clear button.
//!
//! The text is the shell's, kept per context and screen ([`super::Shell`]), so a filter typed on
//! one tab never shows on another or after a context switch. Matching is the screen's; this only
//! draws (rule C5: the counts are the rows the screen holds).
//!
//! Since Wave 20 the field is also the namespace control: it draws the namespace tokens, and the
//! namespace list under it, with [`ns_field`] (shared with the header, for a screen with no list
//! filter).

use super::scope::ns_field;
use crate::theme::Theme;
use egui::{Align, Id, Layout, Rect, Ui, UiBuilder};

/// What the field says about the list it filters.
#[derive(Debug, Clone, Copy)]
pub struct FilterSpec<'a> {
    /// The rows, plural: "pods". The field is named "Filter pods".
    pub noun: &'a str,
    /// Rows the filter lets through.
    pub shown: usize,
    /// Rows in the list.
    pub total: usize,
    /// Whether the namespace is matched too (the list spans namespaces).
    pub by_namespace: bool,
    /// The placeholder, naming what is matched, for a list that matches more than the name and
    /// the namespace ("Filter by name, kind or namespace"). `None` is the Wave 14 wording, from
    /// `by_namespace`.
    pub hint: Option<&'a str>,
    /// Whether `↓` and `Enter` in the field move to the rows: the field lets go of the keyboard
    /// and [`super::ContentCtx::filter_field`] returns true, for the screen to step its selection
    /// to the first row shown (the mock's `moveSel(1)`).
    pub to_rows: bool,
}

/// Whether `filter` is empty or one of `fields` contains it, ignoring case (the mock's `lfAny`).
/// The screen passes only what its row shows, so nothing else (a Secret's keys or values) can
/// ever match.
pub fn matches_any<'a>(filter: &str, fields: impl IntoIterator<Item = &'a str>) -> bool {
    let needle = filter.trim().to_lowercase();
    needle.is_empty()
        || fields
            .into_iter()
            .any(|field| field.to_lowercase().contains(&needle))
}

/// Below this much room in the header row the field goes under it, at the top of the list.
const MIN_ROOM: f32 = ns_field::MIN_WIDTH;

/// Where a `/` press waits for the field.
const FOCUS: &str = "list-filter-focus";

/// Asks the list filter drawn this frame for the keyboard (the `/` key).
pub fn request_focus(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new(FOCUS), true));
}

/// Drops a `/` press no field took (a screen without one), so it does not focus a later one. It
/// is called once a frame after the screen is drawn, so it also finishes the frame's bookkeeping
/// for the namespace field: a screen that changed between having a list filter and not drew one
/// field too many or too few, and draws again.
pub fn forget_focus(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_temp::<bool>(Id::new(FOCUS)));
    ns_field::settle(ctx);
}

fn take_focus(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(Id::new(FOCUS)))
        .unwrap_or(false)
}

/// Draws the field into `free` (the header row's room left of the state) or, without enough
/// room, into `ui` itself. Returns the right edge it took in the row, if it drew there, and
/// whether `↓` or `Enter` moved from the field to the rows (only with [`FilterSpec::to_rows`]).
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    free: Option<Rect>,
    (id, text): (Id, &mut String),
    spec: &FilterSpec<'_>,
) -> (Option<f32>, bool) {
    ns_field::mark_filter_drawn(ui.ctx());
    if let Some(free) = free.filter(|r| r.width() >= MIN_ROOM) {
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(free)
                .layout(Layout::left_to_right(Align::Center)),
        );
        row.set_clip_rect(free);
        let width = free.width().clamp(ns_field::MIN_WIDTH, ns_field::MAX_WIDTH);
        let down = field(&mut row, theme, width, (id, text), spec);
        (Some(row.min_rect().right()), down)
    } else {
        let width = ui
            .available_width()
            .clamp(ns_field::MIN_WIDTH, ns_field::MAX_WIDTH);
        let down = field(ui, theme, width, (id, text), spec);
        ui.add_space(8.0);
        (None, down)
    }
}

/// The placeholder: the screen's own, or the Wave 14 wording.
fn hint<'a>(spec: &FilterSpec<'a>) -> &'a str {
    spec.hint.unwrap_or(if spec.by_namespace {
        "Filter by name or namespace"
    } else {
        "Filter by name"
    })
}

/// The one field: the namespace tokens, the text and the namespace list ([`ns_field`]).
fn field(
    ui: &mut Ui,
    theme: &Theme,
    width: f32,
    (id, text): (Id, &mut String),
    spec: &FilterSpec<'_>,
) -> bool {
    let info = ns_field::Info {
        noun: spec.noun,
        shown: spec.shown,
        total: spec.total,
        by_namespace: spec.by_namespace,
        hint: hint(spec),
        to_rows: spec.to_rows,
    };
    let look = ns_field::Look {
        palette: &theme.palette,
        radius: theme.radii.m,
        width,
        focus_text: take_focus(ui.ctx()),
        plain: ns_field::standalone_now(ui.ctx()),
    };
    ns_field::show(ui, &look, (id, text), Some(&info)).down
}
