//! Drawing the bulk sync confirmation (`delivConfirm("argo-sync-bulk")` in
//! `design/mock/index.html`): the target (the context, the shared namespace, "N applications"),
//! the mock's effect line, the dry run of each application with the `resourceVersion` it is
//! bound to, each application's warnings, and, once confirmed, how each one ended.

use super::fit::Fit;
use super::ops::Stage;
use super::ops_bulk::{BulkDialog, Entry};
use super::ops_view::{cancel_button, words};
use super::view::{
    Press, Reaction, Target, Tone, Words, header, notice, placement, target_grid_of,
};
use crate::theme::Theme;
use egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, Frame, Id, Layout, Margin, Modal,
    RichText, Stroke, Ui, vec2,
};

fn subtitle(d: &BulkDialog) -> &'static str {
    if d.is_report() {
        "Not every application was synced."
    } else if d.confirmed {
        "Sent. Waiting for the answers."
    } else if d.is_preparing() {
        "Reading each application and asking the server for a dry run."
    } else {
        "Check the applications before you confirm."
    }
}

/// `namespace/name`, as each line names its application.
fn who(e: &Entry) -> String {
    format!(
        "{}/{}",
        e.dialog.namespace.as_deref().unwrap_or(""),
        e.dialog.name
    )
}

/// Draws the modal and says what the user did.
pub(super) fn draw(d: &mut BulkDialog, ctx: &Context, theme: &Theme) -> Reaction {
    let id = Id::new("ops-bulk-dialog");
    let p = theme.palette;
    let screen = ctx.content_rect();
    let (width, top) = placement(screen);
    let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, top));
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .shadow(theme.shadows.modal);
    let said = Words {
        title: format!("{}?", d.verb()),
        subtitle: subtitle(d).to_owned(),
        tone: Tone::Info,
        banner: None,
    };
    let response = Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(Color32::from_rgba_unmultiplied(10, 14, 18, 107))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let fit = Fit::begin(ui, id, screen.height(), top);
            header(ui, theme, &said);
            fit.body(ui, |ui| body(ui, d, theme));
            let mut reaction = Reaction::default();
            fit.footer(ui, |ui| footer(ui, d, theme, &mut reaction));
            reaction
        });
    let close = response.should_close();
    let mut reaction = response.inner;
    if close {
        reaction.press(Press::Cancel);
    }
    reaction
}

fn body(ui: &mut Ui, d: &BulkDialog, theme: &Theme) {
    let p = theme.palette;
    Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 0,
            bottom: 14,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
            let name = format!("{} applications", d.entries.len());
            target_grid_of(
                ui,
                theme,
                &d.chip,
                &Target {
                    namespace: Some(d.namespace()),
                    kind: "Application",
                    name: &name,
                },
                d.protected(),
            );
            if d.is_report() {
                outcomes(ui, d, theme);
                return;
            }
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "Asks Argo CD to sync {} applications, each to the Git revision it \
                         shows. Each is a separate request: one refusal does not stop the others.",
                        d.entries.len()
                    ))
                    .color(p.ink),
                )
                .wrap(),
            );
            dry_runs(ui, d, theme);
            for e in &d.entries {
                let Some(facts) = &e.dialog.facts else {
                    continue;
                };
                for (title, more) in &facts.warnings {
                    let mut lines = vec![format!("{}: {title}", who(e))];
                    lines.extend(more.iter().cloned());
                    notice(ui, theme, Tone::Warn, &lines);
                }
                if facts.needs_typed_name {
                    notice(
                        ui,
                        theme,
                        Tone::Warn,
                        &[format!(
                            "{} needs its name typed on this protected context: sync it on its \
                             own.",
                            who(e)
                        )],
                    );
                }
            }
            if !d.confirmed {
                ui.label(
                    RichText::new("Switching context or namespace cancels this confirmation.")
                        .size(12.0)
                        .color(p.ink_3),
                );
            }
        });
}

/// The dry runs: how many the server accepted, then each application's own line.
fn dry_runs(ui: &mut Ui, d: &BulkDialog, theme: &Theme) {
    if d.is_preparing() {
        ui.label(RichText::new("Preparing...").color(theme.palette.ink_3));
        return;
    }
    let n = d.entries.len();
    let accepted = d.accepted();
    let mut lines = vec![format!("Server dry run: accepted for {accepted} of {n}.")];
    for e in &d.entries {
        let line = match (&e.dialog.stage, &e.dialog.facts) {
            (Stage::Unavailable(reasons), _) => {
                format!("{}: cannot be confirmed: {}", who(e), reasons.join(" "))
            }
            (_, Some(facts)) => format!(
                "{}: {} Bound to resourceVersion {}.",
                who(e),
                facts.dry_run.1.join(" "),
                facts.version
            ),
            (_, None) => format!("{}: no dry run yet.", who(e)),
        };
        lines.push(line);
    }
    let tone = if accepted == n {
        Tone::Info
    } else {
        lines.push(
            "Nothing was sent, and the button stays off until every dry run passes.".to_owned(),
        );
        Tone::Bad
    };
    notice(ui, theme, tone, &lines);
}

/// After Confirm: how each application's sync ended.
fn outcomes(ui: &mut Ui, d: &BulkDialog, theme: &Theme) {
    let lines: Vec<String> = d
        .entries
        .iter()
        .map(|e| {
            if let Some(summary) = &e.done {
                return format!("{}: sync requested. {summary}", who(e));
            }
            let banner = words(&e.dialog).banner.map_or_else(Vec::new, |(_, l)| l);
            format!("{}: {}", who(e), banner.join(" "))
        })
        .collect();
    notice(ui, theme, Tone::Bad, &lines);
}

fn footer(ui: &mut Ui, d: &BulkDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    let radius = theme.radii.xl;
    let rect = Frame::new()
        .fill(p.sheet_2)
        .corner_radius(CornerRadius {
            nw: 0,
            ne: 0,
            sw: radius,
            se: radius,
        })
        .inner_margin(Margin::symmetric(20, 12))
        .show(ui, |ui| {
            let size = vec2(ui.available_width(), theme.spacing.control_height);
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if !d.is_report() {
                    let button = Button::new(RichText::new(d.verb()).color(p.accent_ink))
                        .fill(p.accent)
                        .stroke(Stroke::new(1.0, p.accent))
                        .corner_radius(CornerRadius::same(theme.radii.m))
                        .min_size(vec2(0.0, theme.spacing.control_height));
                    if ui.add_enabled(d.can_confirm(), button).clicked() {
                        reaction.press(Press::Confirm);
                    }
                }
                cancel_button(ui, theme, (d.is_report(), d.is_in_flight()), reaction);
            });
        })
        .response
        .rect;
    ui.painter()
        .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
}
