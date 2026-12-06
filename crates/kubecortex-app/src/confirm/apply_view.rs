//! Drawing the apply confirmation (`CONFIRMS.apply` in `design/mock/index.html`): the same frame
//! as the confirmation dialog, with the target, the effect line the plan carries, the dry-run
//! notice and the typed name on a protected context. Every word about the object is the plan's
//! (rule C5).

use super::apply::{ApplyDialog, Stage, Stopped};
use super::fit::Fit;
use super::view::{Press, Reaction, Tone, Words, header, notice, placement, target_grid};
use crate::theme::{self, Theme};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, FontId, Frame, Id, Layout, Margin,
    Modal, RichText, Stroke, TextEdit, Ui, vec2,
};
use kubecortex_core::ActionRisk;

/// The button's own words (`CONFIRMS.apply.verb`).
const VERB: &str = "Apply changes";

/// The tone the plan's risk gives the icon and the button (an apply is a write, so info, as the
/// other write confirmations; only a destructive plan is red).
fn tone_of(risk: ActionRisk) -> Tone {
    match risk {
        ActionRisk::Destructive => Tone::Bad,
        ActionRisk::Write | ActionRisk::Read => Tone::Info,
    }
}

/// The words around one stage: the header and a banner that replaces the effect when there is
/// nothing to confirm. Exhaustive over the stages (rule A3).
fn words(d: &ApplyDialog) -> Words {
    let tone = tone_of(d.facts.risk);
    let plain = |subtitle: &str| Words {
        title: format!("{VERB}?"),
        subtitle: subtitle.to_owned(),
        tone,
        banner: None,
    };
    let name = &d.target.name;
    match &d.stage {
        Stage::Ready => plain("Check the target before you confirm."),
        Stage::Confirming(_) => plain("Sent. Waiting for the server to answer."),
        Stage::Stopped(Stopped::Cancelled(reason)) => Words {
            title: "Not applied".to_owned(),
            subtitle: "Nothing was changed.".to_owned(),
            tone: Tone::Warn,
            banner: Some((
                Tone::Warn,
                vec![
                    format!("{name} was not replaced: {reason}"),
                    "Close this, then run the dry run again to review the text.".to_owned(),
                ],
            )),
        },
        Stage::Stopped(Stopped::Failed(error)) => Words {
            title: "The apply failed".to_owned(),
            subtitle: "The server did not report the object as replaced.".to_owned(),
            tone: Tone::Bad,
            banner: Some((
                Tone::Bad,
                vec![
                    format!(
                        "{name} could not be replaced: {}: {}",
                        error.kind, error.message
                    ),
                    "Read the object again before you try again.".to_owned(),
                ],
            )),
        },
        Stage::Unknown => Words {
            title: "No answer from the server".to_owned(),
            subtitle: "It is not known whether the object was replaced.".to_owned(),
            tone: Tone::Warn,
            banner: Some((
                Tone::Warn,
                vec![format!(
                    "The request was sent, but its answer never came, so it is not known whether \
                     {name} was replaced. Read the object again before you try again."
                )],
            )),
        },
    }
}

/// Draws the modal and says what the user did.
pub(super) fn draw(d: &mut ApplyDialog, ctx: &Context, theme: &Theme) -> Reaction {
    let id = Id::new("apply-dialog");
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
fn body(ui: &mut Ui, d: &mut ApplyDialog, theme: &Theme, words: &Words) -> Reaction {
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
            target_grid(ui, theme, &d.chip, &d.target, d.facts.needs_typed_name);
            if let Some((tone, lines)) = &words.banner {
                notice(ui, theme, *tone, lines);
                return;
            }
            ui.add(
                egui::Label::new(RichText::new(&d.facts.effect).color(theme.palette.ink)).wrap(),
            );
            let tone = match d.facts.refusal {
                Some(_) => Tone::Bad,
                None => Tone::Info,
            };
            let mut lines = d.facts.dry_run.clone();
            if let Some(reason) = &d.facts.refusal {
                lines.push(format!(
                    "Nothing can be applied: {reason}. The button is disabled."
                ));
            }
            notice(ui, theme, tone, &lines);
            if d.facts.needs_typed_name {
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

/// The label and field that ask for the object's name on a protected context.
fn typed_name(ui: &mut Ui, d: &mut ApplyDialog, theme: &Theme, reaction: &mut Reaction) {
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
    let id = Id::new("apply-dialog-typed");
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
fn footer(ui: &mut Ui, d: &ApplyDialog, theme: &Theme, reaction: &mut Reaction) {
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

fn cancel_button(ui: &mut Ui, d: &ApplyDialog, theme: &Theme, reaction: &mut Reaction) {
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

/// `.btn.primary`: "Apply changes" (red only for a destructive plan). Hidden once the dialog
/// only reports how the apply ended.
fn go_button(ui: &mut Ui, d: &ApplyDialog, theme: &Theme, reaction: &mut Reaction) {
    if matches!(d.stage, Stage::Stopped(_) | Stage::Unknown) {
        return;
    }
    let p = theme.palette;
    let (fill, ink) = match tone_of(d.facts.risk) {
        Tone::Bad => (p.bad, p.on_bad),
        Tone::Warn => (p.warn, p.on_bad),
        Tone::Info => (p.accent, p.accent_ink),
    };
    let button = Button::new(RichText::new(VERB).color(ink))
        .fill(fill)
        .stroke(Stroke::new(1.0, fill))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height));
    let response = ui.add_enabled(d.can_confirm(), button);
    if !d.facts.needs_typed_name && !d.focused && d.can_confirm() {
        response.request_focus();
        reaction.focused = true;
    }
    if response.clicked() {
        reaction.press(Press::Confirm);
    }
}
