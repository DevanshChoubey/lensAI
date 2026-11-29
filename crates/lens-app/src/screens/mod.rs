//! The list screens: Namespaces and Pods. Each draws the freshness line, a filter where the mock
//! has one, and then exactly one of: the table, or the state the result is in (forbidden,
//! partial, empty, connecting, unsupported, failed; see [`states`]). Rows come from `lens-api`
//! as given; the screens sort and filter them for display but never count, classify or compute
//! cluster state (rule C5).
//!
//! The header (title, scope chips) belongs to the app's content slot; the screens start at the
//! freshness line.

mod logs;
mod namespaces;
mod pill;
mod pod_detail;
mod pods;
mod states;
mod table;

pub use pill::{PillTone, namespace_label, namespace_tone, pod_tone};
pub use pod_detail::{DetailTab, DetailView, PodDetailEvent, PodDetailScreen};

use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{Frame, Label, Margin, Response, RichText, Sense, Stroke, TextEdit, Ui};
use lens_core::{NamespaceRow, NamespaceScope, PodRow, QueryResult};
use std::time::SystemTime;

/// What the list screens remember between frames: sort order, filter text and the selected row.
#[derive(Debug, Clone, Default)]
pub struct Screens {
    pods: pods::PodsState,
    namespaces: namespaces::NamespacesState,
}

impl Screens {
    /// Fresh state: default sorts, no filter, nothing selected.
    pub fn new() -> Self {
        Self::default()
    }

    /// The selected pod as (namespace, name), if one is selected.
    pub fn selected_pod(&self) -> Option<(&str, &str)> {
        self.pods
            .selected
            .as_ref()
            .map(|(ns, name)| (ns.as_str(), name.as_str()))
    }

    /// The pod the user asked to open (Enter, or a double-click on its row), once. The app opens
    /// its detail.
    pub fn take_open_request(&mut self) -> Option<(String, String)> {
        self.pods.open.take()
    }

    /// The selected namespace, if one is selected.
    pub fn selected_namespace(&self) -> Option<&str> {
        self.namespaces.selected.as_deref()
    }

    /// Forgets every selection: it named a row of a context that is no longer open.
    pub fn clear_selection(&mut self) {
        self.pods.selected = None;
        self.namespaces.selected = None;
    }

    /// After the scope changed: forgets a selected pod that the new scope does not list.
    pub fn scope_changed(&mut self, scope: &NamespaceScope) {
        if let NamespaceScope::One(namespace) = scope
            && self
                .pods
                .selected
                .as_ref()
                .is_some_and(|(ns, _)| ns != namespace)
        {
            self.pods.selected = None;
        }
    }

    /// Draws the Pods screen's body: freshness line, filter, then the table or the state.
    pub fn show_pods(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        result: Option<&QueryResult<Vec<PodRow>>>,
        connecting_since: Option<SystemTime>,
    ) {
        pods::show(ui, ctx, &mut self.pods, result, connecting_since);
    }

    /// Draws the Namespaces screen's body: freshness line, then the table or the state.
    pub fn show_namespaces(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ContentCtx<'_>,
        result: Option<&QueryResult<Vec<NamespaceRow>>>,
        connecting_since: Option<SystemTime>,
    ) {
        namespaces::show(ui, ctx, &mut self.namespaces, result, connecting_since);
    }
}

/// The open context's name, for the words of a state.
fn context_name<'a>(ctx: &'a ContentCtx<'_>) -> &'a str {
    ctx.context().map_or("this context", |c| c.name.as_str())
}

/// Where a list was asked for, in words: "this cluster" or the namespace.
fn scope_words(scope: &NamespaceScope) -> &str {
    match scope {
        NamespaceScope::All => "this cluster",
        NamespaceScope::One(name) => name,
    }
}

/// A plain table cell: one line, clipped at the cell edge.
fn text_cell(ui: &mut Ui, text: RichText) {
    text_cell_response(ui, text);
}

/// Like [`text_cell`], returning the label's response (for a tooltip).
fn text_cell_response(ui: &mut Ui, text: RichText) -> Response {
    ui.add(Label::new(text).selectable(false).truncate())
}

/// A link cell (`.cite` in the mock: the info colour, underlined on hover). True when clicked.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn link_cell(ui: &mut Ui, theme: &Theme, text: &str) -> bool {
    let response = ui.add(
        Label::new(RichText::new(text).color(theme.palette.info))
            .selectable(false)
            .truncate()
            .sense(Sense::click()),
    );
    if response.hovered() {
        ui.painter().hline(
            response.rect.x_range(),
            response.rect.bottom() - 1.0,
            Stroke::new(1.0, theme.palette.info),
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

/// The filter box (`.search`): a magnifier and a text field.
fn search_box(ui: &mut Ui, theme: &Theme, text: &mut String, hint: &str) {
    let p = &theme.palette;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(egui::CornerRadius::same(theme.radii.m))
        .inner_margin(Margin {
            left: 10,
            right: 6,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(theme::icons::MAGNIFYING_GLASS).color(p.ink_3));
                ui.add(
                    TextEdit::singleline(text)
                        .hint_text(hint)
                        .frame(egui::Frame::NONE)
                        .desired_width(230.0),
                );
            });
        });
}

#[cfg(test)]
mod tests;
