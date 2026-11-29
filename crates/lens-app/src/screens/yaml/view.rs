//! Drawing the Edit YAML screen (`SCREENS.yaml` in `design/mock/index.html`): the header with the
//! Edit and Diff views and the Dry run and Apply buttons, the left pane (text or diff) and the
//! right pane. The screen derives nothing about the object (rule C5): what each button may do is
//! read off the [`Editor`], which gets it from the plan.

use super::code::{diff_pane, edit_pane};
use super::panel::{self, PanelAction};
use super::state::{Editor, Load, View};
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Button, CornerRadius, FontId, Frame, Key, Layout, Margin, Modifiers, Rect, RichText,
    Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use lens_api::Api;
use lens_core::ApplyCheck;
use std::time::Duration;

/// The side margin of the content slot the panes reach past.
const EDGE: f32 = 24.0;
/// The right pane's width (`.split.yaml` in the mock).
const PANE: f32 = 340.0;

/// Ctrl+Enter and Ctrl+Shift+Enter: Dry run and Apply. Taken before the text field sees them, so
/// they never insert a newline.
fn take_keys(ui: &Ui, editor: &mut Editor, api: &Api) {
    let (apply, dry) = ui.input_mut(|i| {
        let apply = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter);
        let dry = i.consume_key(Modifiers::COMMAND, Key::Enter);
        (apply, dry)
    });
    if dry {
        editor.dry_run(api);
    }
    if apply {
        editor.request_apply();
    }
}

/// Draws the Edit YAML body.
pub(crate) fn show(ui: &mut Ui, ctx: &mut ContentCtx<'_>, editor: &mut Editor, api: &Api) {
    editor.poll(api);
    if matches!(editor.load, Load::Loading(_)) || editor.is_waiting() {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    take_keys(ui, editor, api);
    let theme = ctx.theme;
    ui.add_space(18.0);
    crumb(ui, ctx, editor);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Edit YAML")
                .font(theme::semibold_font(20.0))
                .color(theme.palette.ink),
        );
        ctx.scope_chips(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            actions(ui, &theme, editor, api);
        });
    });
    ui.add_space(14.0);
    panes(ui, &theme, editor, api);
}

/// `Deployments / payments / payments-gateway` above the title.
fn crumb(ui: &mut Ui, ctx: &ContentCtx<'_>, editor: &Editor) {
    let target = editor.target();
    let mut parts = vec![ctx.nav.title().to_owned()];
    if let Some(namespace) = &target.namespace {
        parts.push(namespace.clone());
    }
    parts.push(target.name.clone());
    ui.label(
        RichText::new(parts.join(" / "))
            .size(12.0)
            .color(ctx.theme.palette.ink_3),
    );
}

/// The Edit and Diff buttons, Dry run and Apply, right to left.
fn actions(ui: &mut Ui, theme: &Theme, editor: &mut Editor, api: &Api) {
    let invalid = editor.plan().is_some_and(|plan| {
        plan.checks()
            .iter()
            .any(|c| matches!(c, ApplyCheck::Invalid { .. }))
    });
    if key_button(
        ui,
        theme,
        "Apply",
        "Ctrl+Shift+Enter",
        true,
        editor.can_apply(),
    ) {
        editor.request_apply();
    }
    if key_button(
        ui,
        theme,
        "Dry run",
        "Ctrl+Enter",
        false,
        editor.can_dry_run() && !invalid,
    ) {
        editor.dry_run(api);
    }
    let has_diff = editor.plan().is_some();
    let mut view = editor.view;
    seg(ui, theme, &mut view, has_diff);
    editor.view = view;
}

/// `.seg`: two buttons in a tray, the pressed one raised.
fn seg(ui: &mut Ui, theme: &Theme, view: &mut View, has_diff: bool) {
    let p = theme.palette;
    Frame::new()
        .fill(p.sheet_3)
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // Right to left: Diff is added first so Edit lands on its left.
            let shown = if has_diff { *view } else { View::Edit };
            for (label, which, enabled) in
                [("Diff", View::Diff, has_diff), ("Edit", View::Edit, true)]
            {
                let on = shown == which;
                let button = Button::new(
                    RichText::new(label)
                        .font(theme::semibold_font(13.0))
                        .color(if on { p.ink } else { p.ink_2 }),
                )
                .fill(if on {
                    p.sheet
                } else {
                    egui::Color32::TRANSPARENT
                })
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(5))
                .selected(on);
                if ui.add_enabled(enabled, button).clicked() {
                    *view = which;
                }
            }
        });
}

/// `.btn` with a `<kbd>` hint; `primary` is the accent button.
fn key_button(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    hint: &str,
    primary: bool,
    enabled: bool,
) -> bool {
    let p = theme.palette;
    let (fill, ink, hint_ink, edge) = if primary {
        (p.accent, p.accent_ink, p.accent_ink, p.accent)
    } else {
        (p.sheet, p.ink, p.ink_3, p.line_2)
    };
    let mut job = LayoutJob::default();
    job.append(
        label,
        0.0,
        TextFormat::simple(FontId::proportional(13.0), ink),
    );
    job.append(
        hint,
        6.0,
        TextFormat::simple(FontId::proportional(11.0), hint_ink),
    );
    let button = Button::new(job)
        .fill(fill)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height));
    ui.add_enabled(enabled, button).clicked()
}

/// The two panes, side by side, in one rounded frame.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn panes(ui: &mut Ui, theme: &Theme, editor: &mut Editor, api: &Api) {
    let p = theme.palette;
    // The panes run to the edges of the content slot (`.vb` has no side padding in the mock).
    let slot = ui.available_rect_before_wrap();
    let whole = Rect::from_min_max(
        pos2(slot.left() - EDGE, slot.top()),
        pos2(slot.right() + EDGE, slot.bottom()),
    );
    let left = Rect::from_min_max(whole.min, pos2(whole.right() - PANE, whole.bottom()));
    let right = Rect::from_min_max(pos2(whole.right() - PANE, whole.top()), whole.max);
    ui.painter().rect_filled(whole, 0.0, p.sheet);
    ui.painter()
        .vline(right.left(), right.y_range(), Stroke::new(1.0, p.line));
    ui.allocate_rect(slot, Sense::hover());
    let mut inner = ui.new_child(UiBuilder::new().max_rect(left));
    left_pane(&mut inner, theme, editor);
    let mut side = ui.new_child(UiBuilder::new().max_rect(right));
    if let Some(action) = panel::show(&mut side, theme, editor) {
        match action {
            PanelAction::Reload => editor.reload_keeping_edits(api),
            PanelAction::Discard => editor.discard_edits(),
        }
    }
}

fn left_pane(ui: &mut Ui, theme: &Theme, editor: &mut Editor) {
    match &editor.load {
        Load::Loading(_) => {
            ui.add_space(12.0);
            ui.label(RichText::new("  Reading the object...").color(theme.palette.ink_3));
        }
        Load::Failed(_) | Load::Unsupported(_) => {
            ui.add_space(12.0);
            ui.label(RichText::new("  Nothing to edit.").color(theme.palette.ink_3));
        }
        Load::Ready => {
            let marked = editor.plan().and_then(|plan| {
                plan.checks().iter().find_map(|check| match check {
                    ApplyCheck::Invalid { line, .. } => *line,
                    ApplyCheck::Refused { .. }
                    | ApplyCheck::SchemaValid
                    | ApplyCheck::UpToDate { .. }
                    | ApplyCheck::OutOfDate { .. }
                    | ApplyCheck::OwnedBy { .. } => None,
                })
            });
            let locked = editor.is_confirming();
            let diff = (editor.view == View::Diff).then(|| editor.plan()).flatten();
            if let Some(plan) = diff {
                let lines = plan.diff();
                let widest = lines.iter().map(|l| l.text.len()).max().unwrap_or(0);
                diff_pane(ui, theme, lines, widest);
            } else if edit_pane(ui, theme, editor, marked, locked).changed {
                editor.edited();
            }
        }
    }
}
