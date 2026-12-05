//! The Terminals screen (`SCREENS.terminals` in `design/mock/index.html`): every terminal session
//! across contexts, a Close button per row, and the notice about a node-shell pod an earlier
//! session left on a cluster.
//!
//! - Rows and words are the dock's, which are the engine's (rule C5): the title and description
//!   come from `TerminalKind`, the state from `TermState`.
//! - Closing a node shell deletes its privileged pod, so that row's button says so; the answer
//!   (deleted, or why not) is shown under the heading after the tab closes.
//! - A leftover pod is offered for deletion, never deleted silently: "Delete pod" asks for the
//!   normal gated confirmation (rule A4). The list comes from `Api::leftover_node_shells`; an
//!   error or an unsupported answer is shown as such, never as "no leftovers" (rule A1).

mod notice;

use super::Feeds;
use super::pill::{PillTone, pill};
use super::table::{self, Column, Sort, TableSpec};
use super::{Request, text_cell};
use crate::dock::{SessionRow, TabId};
use crate::shell::{ContentCtx, format_hms};
use crate::theme::Theme;
use egui::{Button, CornerRadius, RichText, Stroke, Ui, WidgetInfo, WidgetType, vec2};
use kubecortex_core::ObjectRef;

/// What a click on this screen asks the app for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TerminalRequest {
    /// Close this dock tab (a node shell's pod is then deleted).
    Close(TabId),
    /// Delete a leftover node-shell pod, after the normal confirmation.
    DeleteLeftover(ObjectRef),
    /// Open a node shell on this node, after the confirmation.
    NodeShell(ObjectRef),
}

const SESSION: usize = 0;
const KIND: usize = 1;
const CONTEXT: usize = 2;
const STARTED: usize = 3;
const ACTIONS: usize = 4;

const fn column(title: &'static str, width: Option<f32>, right: bool) -> Column {
    Column {
        title,
        width,
        min_width: 180.0,
        right,
        enabled: true,
        optional: false,
    }
}

/// The mock's columns: Session, Kind, Context, Started and the Close button.
const COLUMNS: [Column; 5] = [
    column("Session", Some(260.0), false),
    column("Kind", None, false),
    column("Context", Some(130.0), false),
    column("Started", Some(80.0), false),
    column("", Some(190.0), true),
];

/// Draws the Terminals body.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feeds: &Feeds<'_>,
    requests: &mut Vec<Request>,
) {
    let p = ctx.theme.palette;
    notice::leftover(ui, ctx, feeds, requests);
    notice::closed_shells(ui, ctx, feeds);
    ui.label(
        RichText::new(
            "Terminals live in the dock at the bottom of the window, so they stay open while you \
             move between screens. Each one is bound to the context it was opened in, and its tab \
             carries that context's colour.",
        )
        .color(p.ink_3),
    );
    ui.add_space(12.0);
    if feeds.terminals.is_empty() {
        ui.label(RichText::new("No terminals are open.").color(p.ink_2));
        return;
    }
    let spec = TableSpec {
        id: "terminals-table",
        columns: &COLUMNS,
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: feeds.terminals.len(),
    };
    table::show(ui, &ctx.theme, &spec, &|_| false, &mut |ui, row, col| {
        if let Some(session) = feeds.terminals.get(row) {
            cell(ui, ctx, session, col, requests);
        }
    });
}

fn cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    session: &SessionRow,
    col: usize,
    requests: &mut Vec<Request>,
) {
    let p = ctx.theme.palette;
    match col {
        SESSION => text_cell(ui, RichText::new(&session.title).color(p.ink)),
        KIND => kind_cell(ui, ctx, session),
        CONTEXT => {
            let name = ctx
                .view
                .contexts
                .iter()
                .find(|c| c.id == session.context)
                .map_or(session.context.0.as_str(), |c| c.name.as_str());
            text_cell(ui, RichText::new(name).color(p.ink_2));
        }
        STARTED => {
            let at = format_hms(session.opened, ctx.view.zone);
            let hm: String = at.chars().take(5).collect();
            text_cell(ui, RichText::new(hm).color(p.ink_3));
        }
        ACTIONS => {
            let label = if session.node_shell {
                "Close and delete pod"
            } else {
                "Close"
            };
            if button(ui, &ctx.theme, label, &session.title, session.node_shell).clicked() {
                requests.push(Request::Terminal(TerminalRequest::Close(session.id)));
            }
        }
        _ => {}
    }
}

/// The kind in the engine's words, with the state's pill after it.
fn kind_cell(ui: &mut Ui, ctx: &ContentCtx<'_>, session: &SessionRow) {
    let p = ctx.theme.palette;
    text_cell(ui, RichText::new(&session.description).color(p.ink_2));
    pill(ui, &p, PillTone::of(session.tone), session.state);
}

/// `.btn` / `.btn.danger`: a bordered button named "<label> <session>" for assistive technology.
pub(super) fn button(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    target: &str,
    danger: bool,
) -> egui::Response {
    let p = theme.palette;
    let ink = if danger { p.bad } else { p.ink };
    let response = ui.add(
        Button::new(RichText::new(label).color(ink))
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.line_2))
            .corner_radius(CornerRadius::same(theme.radii.m))
            .min_size(vec2(0.0, 26.0)),
    );
    let name = format!("{label} {target}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
    response
}
