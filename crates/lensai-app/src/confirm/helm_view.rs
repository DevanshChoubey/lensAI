//! Drawing the Helm dialog (`CONFIRMS.rollback`, `uninstall` and `reveal-values` in
//! `design/mock/index.html`): the same frame as the other destructive dialogs (rule A4), the
//! target (kind `HelmRelease`), the engine's effect line, the dry-run or permission line, and the
//! typed release name on a protected context.

use super::fit::Fit;
use super::helm::{HelmDialog, Stage, Stopped};
use super::reveal::Failure;
use super::view::{
    Press, Reaction, Target, Tone, Words, header, notice, placement, target_grid_of,
};
use crate::theme::{self, Theme};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, FontId, Frame, Id, Layout, Margin,
    Modal, RichText, Stroke, TextEdit, Ui, vec2,
};

/// The typed-name field's id (tests find it by this).
pub(crate) const TYPED_ID: &str = "helm-dialog-typed";

/// The words around one stage. Exhaustive over the stages (rule A3).
fn words(d: &HelmDialog) -> Words {
    let verb = d.kind.verb();
    let plain = |subtitle: &str| Words {
        title: format!("{verb}?"),
        subtitle: subtitle.to_owned(),
        tone: Tone::Bad,
        banner: None,
    };
    let stopped = |lead: &str, lines: Vec<String>| Words {
        banner: Some((Tone::Bad, with_lead(lead, lines))),
        ..plain("This cannot be confirmed.")
    };
    match &d.stage {
        Stage::PreparingRun(_) => plain("Reading the release and asking Helm for a dry run."),
        Stage::PreparingValues(_) => plain("Reading the release and checking permission."),
        Stage::Ready => plain("Check the target before you confirm."),
        Stage::ConfirmingRun(..) | Stage::ConfirmingValues(_) => {
            plain("Sent. Waiting for the answer.")
        }
        Stage::Unavailable(failure) => stopped("Cannot be confirmed", failure_lines(failure)),
        Stage::Stopped(Stopped::Refused(reason)) => stopped(
            "Not confirmed",
            vec![reason.clone(), "Nothing ran.".to_owned()],
        ),
        Stage::Stopped(Stopped::Failed(failure)) => stopped("Not revealed", failure_lines(failure)),
        Stage::Unknown => stopped(
            "No answer",
            vec![
                "The request stopped before it answered, so it is not known whether Helm ran."
                    .to_owned(),
                "Read the release again with F5 before trying again.".to_owned(),
            ],
        ),
    }
}

fn with_lead(lead: &str, mut lines: Vec<String>) -> Vec<String> {
    if let Some(first) = lines.first_mut() {
        *first = format!("{lead}: {first}");
    }
    lines
}

fn failure_lines(failure: &Failure) -> Vec<String> {
    match failure {
        Failure::Conflict(message) | Failure::Refused(message) | Failure::Failed(message) => {
            vec![message.clone()]
        }
        Failure::Lost => vec!["the request stopped before it answered.".to_owned()],
    }
}

/// Draws the modal and says what the user did.
pub(super) fn draw(d: &mut HelmDialog, ctx: &Context, theme: &Theme) -> Reaction {
    let id = Id::new("helm-dialog");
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

fn body(ui: &mut Ui, d: &mut HelmDialog, theme: &Theme, words: &Words) -> Reaction {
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
            target_grid_of(
                ui,
                theme,
                &d.chip,
                &Target {
                    namespace: Some(&d.release.namespace),
                    kind: "HelmRelease",
                    name: &d.release.name,
                },
                protected,
            );
            if let Some((tone, lines)) = &words.banner {
                notice(ui, theme, *tone, lines);
            } else if let Some(facts) = d.facts.clone() {
                ui.label(RichText::new(&facts.effect).color(theme.palette.ink));
                let tone = if facts.refusal { Tone::Bad } else { Tone::Info };
                notice(ui, theme, tone, &facts.lines);
                super::origin::line(ui, theme, d.origin);
                if facts.needs_typed_name {
                    typed_name(ui, d, theme, &mut reaction);
                }
            } else {
                ui.label(RichText::new("Preparing...").color(theme.palette.ink_3));
            }
            if matches!(
                d.stage,
                Stage::Ready | Stage::PreparingRun(_) | Stage::PreparingValues(_)
            ) {
                ui.label(
                    RichText::new("Switching context or namespace cancels this confirmation.")
                        .size(12.0)
                        .color(theme.palette.ink_3),
                );
            }
        });
    reaction
}

/// The label and field that ask for the release's name on a protected context.
fn typed_name(ui: &mut Ui, d: &mut HelmDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(RichText::new(format!("{} is protected. Type ", d.chip.name)).color(p.ink));
        ui.label(
            RichText::new(&d.release.name)
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
        ui.label(RichText::new(" to confirm.").color(p.ink));
    });
    let id = Id::new(TYPED_ID);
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

fn is_report(d: &HelmDialog) -> bool {
    matches!(
        d.stage,
        Stage::Unavailable(_) | Stage::Stopped(_) | Stage::Unknown
    )
}

fn footer(ui: &mut Ui, d: &HelmDialog, theme: &Theme, reaction: &mut Reaction) {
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

fn cancel_button(ui: &mut Ui, d: &HelmDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    let label = if is_report(d) { "Close" } else { "Cancel" };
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

/// `.btn.danger.solid` with the verb. Hidden once the dialog only reports.
fn go_button(ui: &mut Ui, d: &HelmDialog, theme: &Theme, reaction: &mut Reaction) {
    if is_report(d) {
        return;
    }
    let p = theme.palette;
    let button = Button::new(RichText::new(d.kind.verb()).color(p.on_bad))
        .fill(p.bad)
        .stroke(Stroke::new(1.0, p.bad))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height));
    let response = ui.add_enabled(d.can_confirm(), button);
    let no_name = d.facts.as_ref().is_some_and(|f| !f.needs_typed_name);
    if no_name && !d.focused && d.can_confirm() {
        response.request_focus();
        reaction.focused = true;
    }
    if response.clicked() {
        reaction.press(Press::Confirm);
    }
}
