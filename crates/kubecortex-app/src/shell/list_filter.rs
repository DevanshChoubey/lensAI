//! The list filter (Wave 14, the mock's `lfField`): one field per list screen, in the top bar.
//! `/` puts the cursor in it; Esc clears it, and a second Esc leaves it, so a third reaches the
//! list (the side pane). While it has text it is tinted and shows "N of M" and a clear button.
//!
//! The text is the shell's, kept per context and screen ([`super::Shell`]), so a filter typed on
//! one tab never shows on another or after a context switch. Matching is the screen's; this only
//! draws (rule C5: the counts are the rows the screen holds).
//!
//! Since Wave 20 the field is also the namespace control: it draws the namespace tokens, and the
//! namespace list under it, with [`ns_field`] (shared with the shell, for a screen with no list
//! filter).

use super::scope::ns_field;
use crate::theme::Theme;
use egui::{Id, Rect, Ui};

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

/// Where a `/` press waits for the field.
const FOCUS: &str = "list-filter-focus";
/// The pass a list filter was last drawn in.
const DRAWN: &str = "list-filter-drawn";

/// Asks the list filter drawn this frame for the keyboard (the `/` key).
pub fn request_focus(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new(FOCUS), true));
}

/// Drops a `/` press no field took (a screen without one), so it does not focus a later one. The
/// shell calls it once a frame, after the screen is drawn.
pub(super) fn forget_focus(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_temp::<bool>(Id::new(FOCUS)));
}

/// Whether a list filter was drawn this pass.
pub(super) fn drawn_now(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(Id::new(DRAWN)))
        .is_some_and(|pass| pass == ctx.cumulative_pass_nr())
}

pub(super) fn take_focus(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(Id::new(FOCUS)))
        .unwrap_or(false)
}

/// Draws the field at the right end of `free` (the top bar's room left of the freshness pill) or,
/// without a bar, at the top of the list. Returns the left edge of what it drew in the bar, and
/// whether `↓` or `Enter` moved from the field to the rows (only with [`FilterSpec::to_rows`]).
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    free: Option<Rect>,
    (id, text): (Id, &mut String),
    spec: &FilterSpec<'_>,
) -> (Option<f32>, bool) {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| d.insert_temp(Id::new(DRAWN), pass));
    let info = ns_field::Info {
        noun: spec.noun,
        shown: spec.shown,
        total: spec.total,
        by_namespace: spec.by_namespace,
        hint: hint(spec),
        to_rows: spec.to_rows,
    };
    let in_bar = free.is_some();
    let free = free.unwrap_or_else(|| {
        let size = egui::vec2(ui.available_width(), super::bar::CONTROL);
        ui.allocate_exact_size(size, egui::Sense::hover()).0
    });
    let out = ns_field::show(ui, theme, free, (id, text), Some(&info));
    (in_bar.then_some(out.left), out.down)
}

/// The placeholder: the screen's own, or the Wave 14 wording.
fn hint<'a>(spec: &FilterSpec<'a>) -> &'a str {
    spec.hint.unwrap_or(if spec.by_namespace {
        "Filter by name or namespace"
    } else {
        "Filter by name"
    })
}
