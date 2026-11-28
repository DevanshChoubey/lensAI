//! The list screens: Namespaces and Pods. Each draws the freshness line, a filter where the mock
//! has one, and then exactly one of: the table, or the state the result is in (forbidden,
//! partial, empty, connecting, unsupported, failed; see [`states`]). Rows come from `lens-api`
//! as given; the screens sort and filter them for display but never count, classify or compute
//! cluster state (rule C5).
//!
//! The header (title, scope chips) belongs to the app's content slot; the screens start at the
//! freshness line.

mod namespaces;
mod pill;
mod pods;
mod states;
mod table;

pub use pill::{PillTone, namespace_label, namespace_tone, pod_tone};

use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{Frame, Label, Margin, RichText, Stroke, TextEdit, Ui};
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
        ctx: &ContentCtx<'_>,
        result: Option<&QueryResult<Vec<PodRow>>>,
        connecting_since: Option<SystemTime>,
    ) {
        pods::show(ui, ctx, &mut self.pods, result, connecting_since);
    }

    /// Draws the Namespaces screen's body: freshness line, then the table or the state.
    pub fn show_namespaces(
        &mut self,
        ui: &mut Ui,
        ctx: &ContentCtx<'_>,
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
    ui.add(Label::new(text).selectable(false).truncate());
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
