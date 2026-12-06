//! Wave 30: the compact one-line issue (the mock's `w29il` lines, `gsel=...iss-...`): a small
//! icon and a short sentence, one line high. The server's own words (an HTTP body, an RBAC
//! message) are never in the line: a click shows them, in the side pane where the screen has
//! one, or under the line where it has none. Used for every read the Delivery screens could not
//! make (rule A1: said, never an empty list), in place of the multi-line notice box.

use crate::shell::ContentCtx;
use egui::{CornerRadius, Frame, Margin, RichText, Sense, Stroke, Ui};

/// A read that could not be made, as one line and its details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListIssue {
    /// The line: plain words, no server text (`Flux HelmReleases could not be read (refused)`).
    pub(super) short: String,
    /// What the server said, shown on a click; `None` when the line says it all.
    pub(super) detail: Option<String>,
}

impl ListIssue {
    /// A line that says it all.
    pub(super) fn plain(short: impl Into<String>) -> Self {
        Self {
            short: short.into(),
            detail: None,
        }
    }

    /// A line and the server's words behind it.
    pub(super) fn with(short: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            short: short.into(),
            detail: Some(detail.into()),
        }
    }
}

/// The side-pane key of the issue at `index` (never a row's key: rows are `Kind/ns/name`).
pub(super) fn key(index: usize) -> String {
    format!("issue:{index}")
}

/// The index of the issue a side-pane `key` names.
pub(super) fn index_of(key: &str) -> Option<usize> {
    key.strip_prefix("issue:")?.parse().ok()
}

/// One line; `open` draws it as selected. Returns whether it was clicked.
pub(super) fn line(ui: &mut Ui, ctx: &ContentCtx<'_>, issue: &ListIssue, open: bool) -> bool {
    let p = ctx.theme.palette;
    let stroke = if open { p.accent } else { p.line };
    let response = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(ctx.theme.radii.m))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(
                    RichText::new(egui_phosphor::regular::WARNING)
                        .size(14.0)
                        .color(p.warn),
                );
                ui.add(
                    egui::Label::new(RichText::new(&issue.short).size(13.0).color(p.ink_2))
                        .truncate(),
                );
                if issue.detail.is_some() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(egui_phosphor::regular::CARET_RIGHT).color(p.ink_3));
                    });
                }
            });
        })
        .response;
    ui.add_space(4.0);
    issue.detail.is_some() && response.interact(Sense::click()).clicked()
}

/// The lines over a list with a side pane: returns the index of the one clicked.
pub(super) fn lines(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    issues: &[ListIssue],
    open: Option<usize>,
) -> Option<usize> {
    let mut clicked = None;
    for (i, issue) in issues.iter().enumerate() {
        if line(ui, ctx, issue, open == Some(i)) && clicked.is_none() {
            clicked = Some(i);
        }
    }
    if !issues.is_empty() {
        ui.add_space(4.0);
    }
    clicked
}

/// The lines where there is no side pane: a click unfolds the server's words under the line.
pub(super) fn lines_inline(ui: &mut Ui, ctx: &ContentCtx<'_>, salt: &str, issues: &[ListIssue]) {
    let id = ui.id().with(("issue-open", salt));
    let open: Option<usize> = ui.data(|d| d.get_temp(id)).flatten();
    for (i, issue) in issues.iter().enumerate() {
        let is_open = open == Some(i);
        if line(ui, ctx, issue, is_open) {
            let next = if is_open { None } else { Some(i) };
            ui.data_mut(|d| d.insert_temp(id, next));
        }
        if is_open {
            details(ui, ctx, issue);
        }
    }
    if !issues.is_empty() {
        ui.add_space(4.0);
    }
}

/// The issue's pane: the line and the server's words.
pub(super) fn pane(ui: &mut Ui, ctx: &ContentCtx<'_>, issue: &ListIssue) {
    let theme = ctx.theme;
    super::common::section(ui, &theme, |ui| {
        ui.label(
            RichText::new(&issue.short)
                .font(crate::theme::semibold_font(15.0))
                .color(theme.palette.ink),
        );
        details(ui, ctx, issue);
    });
}

/// The server's words, as it sent them.
fn details(ui: &mut Ui, ctx: &ContentCtx<'_>, issue: &ListIssue) {
    if let Some(detail) = &issue.detail {
        ui.add(
            egui::Label::new(
                RichText::new(detail)
                    .monospace()
                    .size(12.0)
                    .color(ctx.theme.palette.ink_2),
            )
            .wrap(),
        );
        ui.add_space(6.0);
    }
}
