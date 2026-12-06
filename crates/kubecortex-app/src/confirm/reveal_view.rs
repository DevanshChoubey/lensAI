//! Drawing the reveal dialog (`CONFIRMS.reveal` in `design/mock/index.html`): the same frame as
//! the confirmation dialog, with the destructive style (rule A4), the target, the one key, the
//! permission-check line the plan carries, and the typed name on a protected context.

use super::fit::Fit;
use super::reveal::{Failure, RevealDialog, Stage};
use super::view::{Press, Reaction, Tone, Words, header, notice, placement, target_grid};
use crate::theme::{self, Theme};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, FontId, Frame, Id, Layout, Margin,
    Modal, RichText, Stroke, TextEdit, Ui, vec2,
};
use kubecortex_api::REVEAL_LIFETIME;

/// The button's own words (`CONFIRMS.reveal.verb`).
const VERB: &str = "Reveal secret value";

/// The words around one stage: the header and a banner that replaces the effect when there is
/// nothing to confirm. Exhaustive over the stages and the failures (rule A3).
fn words(d: &RevealDialog) -> Words {
    let name = &d.target.name;
    let version = d.facts.as_ref().map_or("", |f| f.resource_version.as_str());
    let plain = |subtitle: &str| Words {
        title: format!("{VERB}?"),
        subtitle: subtitle.to_owned(),
        tone: Tone::Bad,
        banner: None,
    };
    match &d.stage {
        Stage::Preparing(_) => plain("Reading the secret's metadata and checking permission."),
        Stage::Ready => plain("Check the target before you confirm."),
        Stage::Confirming(_) => plain("Sent. Waiting for the server to answer."),
        Stage::Unavailable(failure) => Words {
            banner: Some((
                Tone::Bad,
                failure_lines(failure, name, version, "This secret cannot be revealed"),
            )),
            ..plain("This cannot be confirmed.")
        },
        Stage::Failed(Failure::Conflict(message)) => Words {
            title: "The secret changed".to_owned(),
            subtitle: "Nothing was revealed.".to_owned(),
            tone: Tone::Warn,
            banner: Some((Tone::Warn, conflict_lines(name, version, message))),
        },
        Stage::Failed(failure) => Words {
            title: "The value was not revealed".to_owned(),
            subtitle: "No value was shown.".to_owned(),
            tone: Tone::Bad,
            banner: Some((
                Tone::Bad,
                failure_lines(failure, name, version, "Could not reveal the value"),
            )),
        },
    }
}

fn conflict_lines(name: &str, version: &str, message: &str) -> Vec<String> {
    vec![
        format!(
            "The secret {name} changed since you confirmed (you confirmed version {version}), \
             so nothing was revealed. It was not retried."
        ),
        "Close this and start again to review the secret as it is now.".to_owned(),
        format!("Server: {message}"),
    ]
}

fn failure_lines(failure: &Failure, name: &str, version: &str, lead: &str) -> Vec<String> {
    match failure {
        Failure::Conflict(message) => conflict_lines(name, version, message),
        Failure::Refused(message) => vec![
            format!("{lead}: refused before anything was read. {message}"),
            "No value was shown.".to_owned(),
        ],
        Failure::Failed(text) => vec![format!("{lead}: {text}"), "No value was shown.".to_owned()],
        Failure::Lost => vec![
            format!("{lead}: the request stopped before it answered, so nothing was read."),
            "No value was shown.".to_owned(),
        ],
    }
}

/// Draws the modal and says what the user did.
pub(super) fn draw(d: &mut RevealDialog, ctx: &Context, theme: &Theme) -> Reaction {
    let id = Id::new("reveal-dialog");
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

/// The target, then the effect, permission line and typed name, or the banner.
fn body(ui: &mut Ui, d: &mut RevealDialog, theme: &Theme, words: &Words) -> Reaction {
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
            } else if d.facts.is_some() {
                ready_body(ui, d, theme, &mut reaction);
            } else {
                ui.label(RichText::new("Preparing...").color(theme.palette.ink_3));
            }
            if !matches!(d.stage, Stage::Failed(_)) {
                ui.label(
                    RichText::new("Switching context or namespace cancels this confirmation.")
                        .size(12.0)
                        .color(theme.palette.ink_3),
                );
            }
        });
    reaction
}

/// `Key <name>. The value of one key is shown ...`, the permission line, the typed name.
fn ready_body(ui: &mut Ui, d: &mut RevealDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(RichText::new("Key ").color(p.ink));
        ui.label(
            RichText::new(&d.key)
                .font(FontId::monospace(13.0))
                .color(p.ink),
        );
        ui.label(
            RichText::new(format!(
                ". The value of one key is shown on screen for {} seconds, then hidden again. \
                 It is not logged or sent to the assistant.",
                REVEAL_LIFETIME.as_secs()
            ))
            .color(p.ink),
        );
    });
    let Some(facts) = d.facts.clone() else {
        return;
    };
    if facts.allowed {
        notice(ui, theme, Tone::Info, &[facts.permission_line]);
    } else {
        notice(
            ui,
            theme,
            Tone::Bad,
            &[
                facts.permission_line,
                "Nothing was read, and the button is disabled.".to_owned(),
            ],
        );
    }
    if facts.needs_typed_name {
        typed_name(ui, d, theme, reaction);
    }
}

/// The label and field that ask for the secret's name on a protected context.
fn typed_name(ui: &mut Ui, d: &mut RevealDialog, theme: &Theme, reaction: &mut Reaction) {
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
    let id = Id::new("reveal-dialog-typed");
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

/// Cancel (Esc) and the destructive button.
fn footer(ui: &mut Ui, d: &RevealDialog, theme: &Theme, reaction: &mut Reaction) {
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

fn cancel_button(ui: &mut Ui, d: &RevealDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    let label = if matches!(d.stage, Stage::Failed(_) | Stage::Unavailable(_)) {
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

/// `.btn.danger.solid`: "Reveal secret value". Hidden once the dialog only reports a failure.
fn go_button(ui: &mut Ui, d: &RevealDialog, theme: &Theme, reaction: &mut Reaction) {
    if matches!(d.stage, Stage::Failed(_) | Stage::Unavailable(_)) {
        return;
    }
    let p = theme.palette;
    let button = Button::new(RichText::new(VERB).color(p.on_bad))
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
