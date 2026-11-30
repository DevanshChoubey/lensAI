//! Drawing the node-shell confirmation (`CONFIRMS.nodeshell` in `design/mock/index.html`): the
//! same frame as the other confirmations, destructive-styled, with the target node, the plan's
//! effect and dry run, and the node's name to type on a protected context. Every word about the
//! pod is the plan's (rule C5).

use super::fit::Fit;
use super::node_shell::{NodeShellDialog, Stage};
use super::view::{Press, Reaction, Tone, Words, header, notice, placement, target_grid};
use crate::theme::{self, Theme};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, FontId, Frame, Id, Layout, Margin,
    Modal, RichText, Stroke, TextEdit, Ui, vec2,
};

/// The button's own words (`CONFIRMS.nodeshell.verb`).
const VERB: &str = "Open node shell";

/// The words around one stage. Exhaustive over the stages (rule A3).
fn words(d: &NodeShellDialog) -> Words {
    let plain = |subtitle: &str| Words {
        title: format!("{VERB}?"),
        subtitle: subtitle.to_owned(),
        tone: Tone::Bad,
        banner: None,
    };
    let name = &d.target.name;
    match &d.stage {
        Stage::Preparing(_) => plain("Asking the server whether the pod would be allowed."),
        Stage::Ready(_) => plain("Check the target before you confirm."),
        Stage::Opening(_) => plain("Sent. Waiting for the pod to start."),
        Stage::Stopped(error) => Words {
            title: "No node shell was opened".to_owned(),
            subtitle: "Nothing was left on the cluster.".to_owned(),
            tone: Tone::Warn,
            banner: Some((
                Tone::Warn,
                vec![format!(
                    "A shell on {name} could not be opened: {}: {}",
                    error.kind, error.message
                )],
            )),
        },
        Stage::Unknown => Words {
            title: "No answer from the server".to_owned(),
            subtitle: "It is not known whether a pod was created.".to_owned(),
            tone: Tone::Warn,
            banner: Some((
                Tone::Warn,
                vec![format!(
                    "The request was sent, but its answer never came, so it is not known whether \
                     a debug pod was created on {name}. Terminals lists any that was left."
                )],
            )),
        },
    }
}

/// Draws the modal and says what the user did.
pub(super) fn draw(d: &mut NodeShellDialog, ctx: &Context, theme: &Theme) -> Reaction {
    let id = Id::new("node-shell-dialog");
    let p = theme.palette;
    let screen = ctx.content_rect();
    let (width, top) = placement(screen);
    let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, top));
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .shadow(theme.shadows.modal);
    let words = words(d);
    let response = Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(Color32::from_rgba_unmultiplied(10, 14, 18, 107))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let fit = Fit::begin(ui, id, screen.height(), top);
            header(ui, theme, &words);
            let mut reaction = fit.body(ui, |ui| body(ui, d, theme, &words));
            fit.footer(ui, |ui| footer(ui, d, theme, &mut reaction));
            reaction
        });
    let close = response.should_close();
    let mut reaction = response.inner;
    d.focused |= reaction.focused;
    if close {
        reaction.press(Press::Cancel);
    }
    reaction
}

/// The target, then the effect, dry run and typed name, or the banner.
fn body(ui: &mut Ui, d: &mut NodeShellDialog, theme: &Theme, words: &Words) -> Reaction {
    let mut reaction = Reaction::default();
    Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 0,
            bottom: 14,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
            let protected = d.facts.as_ref().is_some_and(|f| f.needs_typed_name);
            target_grid(ui, theme, &d.chip, &d.target, protected);
            if let Some((tone, lines)) = &words.banner {
                notice(ui, theme, *tone, lines);
                return;
            }
            let Some(facts) = d.facts.clone() else {
                ui.label(RichText::new("Reading the node…").color(theme.palette.ink_3));
                return;
            };
            ui.add(egui::Label::new(RichText::new(&facts.effect).color(theme.palette.ink)).wrap());
            let tone = if facts.refusal.is_some() {
                Tone::Bad
            } else {
                Tone::Info
            };
            let mut lines = facts.dry_run.clone();
            if let Some(reason) = &facts.refusal {
                lines.push(format!(
                    "Nothing can be opened: {reason}. The button is disabled."
                ));
            }
            notice(ui, theme, tone, &lines);
            if facts.needs_typed_name {
                typed_name(ui, d, theme, &mut reaction);
            }
            ui.label(
                RichText::new("Switching context or namespace cancels this confirmation.")
                    .size(12.0)
                    .color(theme.palette.ink_3),
            );
        });
    reaction
}

/// The label and field that ask for the node's name on a protected context.
fn typed_name(ui: &mut Ui, d: &mut NodeShellDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(RichText::new(format!("{} is protected. Type ", d.chip.name)).color(p.ink));
        ui.label(
            RichText::new(&d.target.name)
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
        ui.label(RichText::new(" to confirm.").color(p.ink));
    });
    let id = Id::new("node-shell-dialog-typed");
    let border = if ui.memory(|m| m.has_focus(id)) {
        p.accent
    } else {
        p.line_2
    };
    let field = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.add(
                TextEdit::singleline(&mut d.typed)
                    .id(id)
                    .font(FontId::monospace(12.0))
                    .frame(Frame::NONE)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    if !d.focused {
        field.request_focus();
        d.focused = true;
    }
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    if field.lost_focus() && enter && d.can_confirm() {
        reaction.press(Press::Confirm);
    }
}

/// Cancel (Esc) and the action's button.
fn footer(ui: &mut Ui, d: &NodeShellDialog, theme: &Theme, reaction: &mut Reaction) {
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
                go_button(ui, d, theme, reaction);
                cancel_button(ui, d, theme, reaction);
            });
        })
        .response
        .rect;
    ui.painter()
        .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
}

fn cancel_button(ui: &mut Ui, d: &NodeShellDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    let label = if matches!(d.stage, Stage::Stopped(_) | Stage::Unknown) {
        "Close"
    } else {
        "Cancel"
    };
    let mut job = LayoutJob::default();
    job.append(
        label,
        0.0,
        TextFormat::simple(FontId::proportional(13.0), p.ink),
    );
    job.append(
        " Esc",
        4.0,
        TextFormat::simple(FontId::proportional(11.0), p.ink_3),
    );
    let button = Button::new(job)
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height));
    if ui.add_enabled(!d.is_in_flight(), button).clicked() {
        reaction.press(Press::Cancel);
    }
}

/// `.btn.danger`: "Open node shell". Hidden once the dialog only reports a failure.
fn go_button(ui: &mut Ui, d: &NodeShellDialog, theme: &Theme, reaction: &mut Reaction) {
    if matches!(d.stage, Stage::Stopped(_) | Stage::Unknown) {
        return;
    }
    let p = theme.palette;
    let button = Button::new(RichText::new(VERB).color(p.on_bad))
        .fill(p.bad)
        .stroke(Stroke::new(1.0, p.bad))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height));
    let response = ui.add_enabled(d.can_confirm(), button);
    let typed = d.facts.as_ref().is_some_and(|f| f.needs_typed_name);
    if !typed && !d.focused && d.can_confirm() {
        response.request_focus();
        reaction.focused = true;
    }
    if response.clicked() {
        reaction.press(Press::Confirm);
    }
}
