//! The forwards table (`SCREENS.forwards` in `design/mock/index.html`): target, namespace, local
//! address, remote port, state, how long it has been open and the row's buttons. Words, tones and
//! addresses are the engine's (rule C5); the screen lays them out and reports clicks.

use super::words::{self, NO_URL};
use crate::screens::pill::{PillTone, pill};
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::ContentCtx;
use crate::theme::Theme;
use egui::{Button, CornerRadius, Response, RichText, Stroke, Ui, WidgetInfo, WidgetType, vec2};
use lensai_core::{ForwardId, ForwardSummary};

const TARGET: usize = 0;
const NAMESPACE: usize = 1;
const CONTEXT: usize = 2;
const LOCAL: usize = 3;
const REMOTE: usize = 4;
const STATE: usize = 5;
const OPEN_FOR: usize = 6;
const ACTIONS: usize = 7;

const fn column(title: &'static str, width: Option<f32>, right: bool, optional: bool) -> Column {
    Column {
        title,
        width,
        min_width: 150.0,
        right,
        enabled: true,
        optional,
    }
}

/// The mock's columns with Context after Namespace (the list is across clusters, so a namespace
/// alone does not say where a forward goes). Context goes first when the window is narrow, then
/// Namespace.
const COLUMNS: [Column; 8] = [
    column("Target", None, false, false),
    column("Namespace", Some(100.0), false, true),
    column("Context", Some(100.0), false, true),
    column("Local address", Some(135.0), false, false),
    column("Remote port", Some(90.0), true, false),
    column("State", Some(215.0), false, false),
    column("Open for", Some(64.0), false, false),
    column("", Some(200.0), true, false),
];

/// What the user did in the table this frame.
#[derive(Debug, Default)]
pub(super) struct Picked {
    /// Stop this forward.
    pub(super) stop: Option<ForwardId>,
    /// Remove this ended forward from the list.
    pub(super) forget: Option<ForwardId>,
    /// Copy this forward's URL.
    pub(super) copy: Option<ForwardId>,
    /// Open this forward's URL in the browser.
    pub(super) open: Option<ForwardId>,
}

/// Draws the table over `forwards`; returns what was clicked. `copied` is the forward whose URL
/// was just copied: its button says so.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    forwards: &[ForwardSummary],
    copied: Option<ForwardId>,
) -> Picked {
    let spec = TableSpec {
        id: "forwards-table",
        columns: &COLUMNS,
        // Rows stay in the order the forwards were started: no column sorts.
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: forwards.len(),
    };
    let mut picked = Picked::default();
    table::show(ui, &ctx.theme, &spec, &|_| false, &mut |ui, row, col| {
        if let Some(forward) = forwards.get(row) {
            cell(ui, ctx, forward, col, copied, &mut picked);
        }
    });
    picked
}

fn cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    forward: &ForwardSummary,
    col: usize,
    copied: Option<ForwardId>,
    picked: &mut Picked,
) {
    let p = ctx.theme.palette;
    match col {
        TARGET => text_cell(ui, RichText::new(forward.target_label()).color(p.ink)),
        CONTEXT => text_cell(
            ui,
            RichText::new(context_name(ctx, forward.context().0.as_str())).color(p.ink_3),
        ),
        NAMESPACE => text_cell(
            ui,
            RichText::new(words::namespace_text(forward)).color(p.ink_2),
        ),
        LOCAL => {
            let live = forward.local().is_some();
            let color = if live { p.ink } else { p.ink_3 };
            let text = RichText::new(words::local_text(forward))
                .font(egui::FontId::monospace(12.0))
                .color(color);
            text_cell(ui, text);
        }
        REMOTE => text_cell(
            ui,
            RichText::new(forward.remote_port.to_string()).color(p.ink_2),
        ),
        STATE => state_cell(ui, ctx, forward),
        OPEN_FOR => text_cell(
            ui,
            RichText::new(words::open_for(forward, ctx.view.now)).color(p.ink_3),
        ),
        ACTIONS => actions_cell(ui, &ctx.theme, forward, copied, picked),
        _ => {}
    }
}

/// The state pill in the engine's words and tone, and for a failure its message after it.
fn state_cell(ui: &mut Ui, ctx: &ContentCtx<'_>, forward: &ForwardSummary) {
    let p = ctx.theme.palette;
    let state = &forward.state;
    let response = pill(ui, &p, PillTone::of(state.tone()), &state.label());
    if let Some(message) = words::failure(state) {
        response.on_hover_text(&message);
        text_cell_response(ui, RichText::new(&message).size(12.0).color(p.ink_3))
            .on_hover_text(message);
    }
}

/// Open, Copy URL and Stop (or Remove once it is over). Open and Copy URL are off, with the
/// reason on hover, while the forward listens on nothing.
fn actions_cell(
    ui: &mut Ui,
    theme: &Theme,
    forward: &ForwardSummary,
    copied: Option<ForwardId>,
    picked: &mut Picked,
) {
    let name = forward.target_label();
    ui.spacing_mut().item_spacing.x = 6.0;
    // The cell runs right to left: the last button drawn is the leftmost.
    if words::ended(&forward.state) {
        if button(ui, theme, "Remove", &name, true).clicked() {
            picked.forget = Some(forward.id);
        }
    } else if button(ui, theme, "Stop", &name, true).clicked() {
        picked.stop = Some(forward.id);
    }
    let has_url = forward.url().is_some();
    let label = if copied == Some(forward.id) {
        "Copied"
    } else {
        "Copy URL"
    };
    let copy = button(ui, theme, label, &name, has_url);
    if copy.clicked() {
        picked.copy = Some(forward.id);
    }
    let open = button(ui, theme, "Open", &name, has_url);
    if open.clicked() {
        picked.open = Some(forward.id);
    }
    if !has_url {
        copy.on_disabled_hover_text(NO_URL);
        open.on_disabled_hover_text(NO_URL);
    }
}

/// `.btn`: a bordered button named "<label> <target>" for assistive technology and tests.
fn button(ui: &mut Ui, theme: &Theme, label: &str, target: &str, enabled: bool) -> Response {
    let p = theme.palette;
    let ink = if enabled { p.ink } else { p.ink_3 };
    let response = ui.add_enabled(
        enabled,
        Button::new(RichText::new(label).color(ink))
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.line_2))
            .corner_radius(CornerRadius::same(theme.radii.m))
            .min_size(vec2(0.0, 26.0)),
    );
    let name = format!("{label} {target}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &name));
    response
}

/// The name of the context a forward belongs to, as the rail lists it, else its id.
fn context_name<'a>(ctx: &'a ContentCtx<'_>, id: &'a str) -> &'a str {
    ctx.view
        .contexts
        .iter()
        .find(|view| view.id.0 == id)
        .map_or(id, |view| view.name.as_str())
}
