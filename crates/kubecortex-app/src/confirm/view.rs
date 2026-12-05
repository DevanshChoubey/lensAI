//! Drawing the confirmation dialog and the toast: layout and colours from `.dialog`, `.target`,
//! `.notice`, `.typename` and `.toast` in `design/mock/index.html`.

use super::fit::Fit;
use super::{ConfirmDialog, PlanView, Stage, kind_word, scale};
use crate::theme::{self, Palette, Theme, icons};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Area, Button, Color32, Context, CornerRadius, FontId, Frame, Grid, Id, Layout,
    Margin, Modal, Order, RichText, Sense, Stroke, TextEdit, Ui, vec2,
};
use kubecortex_core::{Action, ActionOutcome, ActionRisk, DryRun};

/// The dialog's width in points (`.dialog{width:540px}`).
pub(super) const WIDTH: f32 = 540.0;
/// Space kept either side on a narrow window (`max-width:calc(100vw - 32px)`).
const GUTTER: f32 = 32.0;
/// How far from the top the dialog sits (`padding-top:12vh`), as a fraction of the window.
const TOP_FRACTION: f32 = 0.12;

/// The tallest a notice grows before its lines scroll.
const NOTICE_MAX_HEIGHT: f32 = 220.0;

/// The height of one row of the target box: the line height of 13-point text.
const ROW_HEIGHT: f32 = 18.0;

/// A button pressed this frame. When several are, the later variant wins: Next over Confirm over
/// Cancel, so a Cancel from the backdrop never hides the press that came with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Press {
    Cancel,
    Confirm,
    Next,
}

/// What the user did this frame.
#[derive(Debug, Default)]
pub(super) struct Reaction {
    /// The strongest button pressed this frame (see [`Press`]).
    pub(super) pressed: Option<Press>,
    /// The danger button, or the replicas field, was given focus this frame.
    pub(super) focused: bool,
    /// Scale: the replicas field was edited.
    pub(super) edited: bool,
    /// An MCP proposal's Decline was pressed.
    pub(super) declined: bool,
}

impl Reaction {
    /// Records `press` unless a stronger one is already recorded.
    pub(super) fn press(&mut self, press: Press) {
        self.pressed = self.pressed.max(Some(press));
    }
}

/// How an icon, notice or button is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Bad,
    Warn,
    Info,
}

impl Tone {
    /// The tone the action's risk gives its icon and its button.
    pub(super) fn of(risk: ActionRisk) -> Self {
        match risk {
            ActionRisk::Destructive => Self::Bad,
            // The mock's write confirmations (`write:true`) get the info icon and the primary button.
            ActionRisk::Write | ActionRisk::Read => Self::Info,
        }
    }

    /// (ink, soft background).
    pub(super) fn colors(self, p: &Palette) -> (Color32, Color32) {
        match self {
            Self::Bad => (p.bad, p.bad_soft),
            Self::Warn => (p.warn, p.warn_soft),
            Self::Info => (p.info, p.info_soft),
        }
    }
}

/// The words around one stage: the header, and a banner that replaces the effect and the dry run
/// when there is nothing to confirm.
pub(super) struct Words {
    pub(super) title: String,
    pub(super) subtitle: String,
    pub(super) tone: Tone,
    pub(super) banner: Option<(Tone, Vec<String>)>,
}

/// How the action reads in the past tense, for "was not deleted".
fn past(action: Action) -> &'static str {
    match action {
        Action::DeletePod => "deleted",
        Action::ScaleDeployment { .. } => "scaled",
        Action::RestartDeployment => "restarted",
        Action::CordonNode => "cordoned",
        Action::UncordonNode => "uncordoned",
        Action::DrainNode => "drained",
    }
}

fn words(d: &ConfirmDialog) -> Words {
    let kind = kind_word(d.target.kind);
    let verb = d.action.verb();
    let tone = if matches!(d.stage, Stage::Form) {
        Tone::Info
    } else {
        d.view
            .as_ref()
            .map_or_else(|| Tone::of(d.action.risk()), |v| Tone::of(v.risk))
    };
    let plain = |subtitle: &str| Words {
        title: format!("{verb} {kind}?"),
        subtitle: subtitle.to_owned(),
        tone,
        banner: None,
    };
    match &d.stage {
        Stage::Form => Words {
            title: verb.to_owned() + " " + &kind,
            subtitle: "Choose how many replicas it should have.".to_owned(),
            ..plain("")
        },
        Stage::Preparing(_) => plain("Reading the object and asking the server for a dry run."),
        Stage::Ready | Stage::Finished(_) => plain("Check the target before you confirm."),
        Stage::Confirming(_) => plain("Sent. Waiting for the server to answer."),
        Stage::Unavailable(reason) => Words {
            banner: Some((
                Tone::Bad,
                vec![
                    format!("This {kind} cannot be confirmed: {reason}"),
                    "Nothing was changed.".to_owned(),
                ],
            )),
            ..plain("This cannot be confirmed.")
        },
        Stage::ResultUnknown => Words {
            title: "No answer from the server".to_owned(),
            subtitle: "It is not known whether the change ran.".to_owned(),
            tone: Tone::Warn,
            banner: Some((
                Tone::Warn,
                vec![format!(
                    "The request was sent, but its answer never came, so it is not known \
                     whether the {kind} was {}. Look at the list before you try again.",
                    past(d.action)
                )],
            )),
        },
        Stage::Outcome(outcome) => outcome_words(d, outcome, &kind),
    }
}

/// The words for an action that ended without being accepted. A conflict says what happened and
/// that nothing was retried (rule A5).
fn outcome_words(d: &ConfirmDialog, outcome: &ActionOutcome, kind: &str) -> Words {
    let verb = d.action.verb();
    let name = &d.target.name;
    let (title, subtitle, tone, banner) = match outcome {
        ActionOutcome::Conflict {
            confirmed_version,
            message,
        } => (
            format!("The {kind} changed"),
            "Nothing was changed.".to_owned(),
            Tone::Warn,
            vec![
                format!(
                    "The {kind} {name} changed since you confirmed (you confirmed version \
                     {confirmed_version}), so it was not {}. Nothing was changed, and it was \
                     not retried.",
                    past(d.action)
                ),
                format!("Close this and start again to review the {kind} as it is now."),
                format!("Server: {message}"),
            ],
        ),
        ActionOutcome::Cancelled { reason } => (
            "Cancelled".to_owned(),
            "Nothing was changed.".to_owned(),
            Tone::Warn,
            vec![format!("The request was not sent: {reason}")],
        ),
        ActionOutcome::Failed(error) => (
            format!("{verb} failed"),
            "The server did not accept it.".to_owned(),
            Tone::Bad,
            vec![
                format!("{}: {}", error.kind, error.message),
                format!("Look at the list before you try again: the {kind} may be unchanged."),
            ],
        ),
        ActionOutcome::Partial { done, remaining } => (
            format!("{verb} partly done"),
            "Some of it ran and some of it did not.".to_owned(),
            Tone::Warn,
            std::iter::once(format!("Done: {done}"))
                .chain(remaining.iter().map(|r| format!("Not done: {r}")))
                .chain(std::iter::once(partial_state(d.action, kind)))
                .collect(),
        ),
        ActionOutcome::Done { summary } => (
            format!("{verb} accepted"),
            "The server accepted it.".to_owned(),
            Tone::Info,
            vec![summary.clone()],
        ),
    };
    Words {
        title,
        subtitle,
        tone,
        banner: Some((tone, banner)),
    }
}

/// What is true of the object after a partly done action, so the user is not left guessing. Only
/// a drain has a known in-between state (it cordons first and leaves the node cordoned, see
/// `docs/plans/wave-3.md`); for any other action the words say the state is not known.
fn partial_state(action: Action, kind: &str) -> String {
    match action {
        Action::DrainNode => {
            "The node stays cordoned: no new pods are scheduled on it. Pods listed \
             as not done are still running on it. Uncordon it when you want it to take pods again."
                .to_owned()
        }
        Action::DeletePod
        | Action::ScaleDeployment { .. }
        | Action::RestartDeployment
        | Action::CordonNode
        | Action::UncordonNode => format!(
            "The {kind} may be in between its old and new state. Look at the list before you try \
             again."
        ),
    }
}

/// The dialog's width and its distance from the top of a window of this size.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn placement(screen: egui::Rect) -> (f32, f32) {
    let width = WIDTH.min(screen.width() - GUTTER).max(0.0);
    (width, screen.height() * TOP_FRACTION)
}

/// Draws the modal and says what the user did.
pub(super) fn draw(d: &mut ConfirmDialog, ctx: &Context, theme: &Theme) -> Reaction {
    let id = Id::new("confirm-dialog");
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
        // `.scrim{background:rgba(10,14,18,.42)}`: 0.42 of 255 is 107.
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

/// `.dialog-h`: the round icon, the title and the line under it.
pub(super) fn header(ui: &mut Ui, theme: &Theme, words: &Words) {
    let p = theme.palette;
    let (ink, soft) = words.tone.colors(&p);
    Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 18,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 18.0, soft);
                let icon = match words.tone {
                    Tone::Bad | Tone::Warn => icons::WARNING,
                    Tone::Info => egui_phosphor::regular::INFO,
                };
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    icon,
                    FontId::proportional(18.0),
                    ink,
                );
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(&words.title)
                            .font(theme::semibold_font(16.0))
                            .color(p.ink),
                    );
                    ui.label(RichText::new(&words.subtitle).size(12.0).color(p.ink_3));
                });
            });
        });
}

/// `.dialog-b`: the target, then the effect, dry run and typed name, or the banner.
fn body(ui: &mut Ui, d: &mut ConfirmDialog, theme: &Theme, words: &Words) -> Reaction {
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
            super::mcp::origin_box(ui, d, theme);
            let protected = d.view.as_ref().is_some_and(|v| v.needs_typed_name);
            target_grid(ui, theme, &d.chip, &d.target, protected);
            let before_plan = matches!(
                d.stage,
                Stage::Form | Stage::Preparing(_) | Stage::Ready | Stage::Unavailable(_)
            );
            if d.scale.is_some() && before_plan {
                scale::field(ui, d, theme, &mut reaction);
            }
            if matches!(d.stage, Stage::Form) {
                // Nothing to show under the field until Next.
            } else if let Some((tone, lines)) = &words.banner {
                notice(ui, theme, *tone, lines);
            } else if let Some(view) = d.view.clone() {
                ready_body(ui, d, theme, &view, &mut reaction);
            } else {
                ui.label(RichText::new("Preparing...").color(theme.palette.ink_3));
            }
            // It only makes sense before the user confirms: once an outcome is shown there is
            // nothing left to cancel.
            if !matches!(d.stage, Stage::Outcome(_) | Stage::ResultUnknown) {
                ui.label(
                    RichText::new("Switching context or namespace cancels this confirmation.")
                        .size(12.0)
                        .color(theme.palette.ink_3),
                );
            }
        });
    reaction
}

/// The effect, the dry-run result and, on a protected context, the typed-name field.
fn ready_body(
    ui: &mut Ui,
    d: &mut ConfirmDialog,
    theme: &Theme,
    view: &PlanView,
    reaction: &mut Reaction,
) {
    let p = theme.palette;
    ui.label(RichText::new(&view.effect).color(p.ink));
    match (&view.refusal, &view.dry_run) {
        (Some(refusal), _) => notice(
            ui,
            theme,
            Tone::Bad,
            &[
                refusal.clone(),
                "Nothing was changed, and the button is disabled.".to_owned(),
            ],
        ),
        (None, DryRun::Accepted { summary }) => {
            notice(
                ui,
                theme,
                Tone::Info,
                &["Dry run: allowed.".to_owned(), summary.clone()],
            );
        }
        (None, DryRun::NotOffered { reason }) => notice(
            ui,
            theme,
            Tone::Warn,
            &[format!("No dry run for this action: {reason}")],
        ),
        (None, DryRun::Rejected(error)) => {
            // `refusal` is always set for a rejected dry run; kept so no variant is skipped.
            notice(ui, theme, Tone::Bad, std::slice::from_ref(&error.message));
        }
    }
    super::origin::line(ui, theme, d.origin);
    if view.needs_typed_name {
        typed_name(ui, d, theme, reaction);
    }
}

/// `.target`: a labelled box naming context, namespace, kind and name.
pub(super) fn target_grid(
    ui: &mut Ui,
    theme: &Theme,
    chip: &super::ContextChip,
    target: &kubecortex_core::ObjectRef,
    protected: bool,
) {
    target_grid_of(
        ui,
        theme,
        chip,
        &Target {
            namespace: target.namespace.as_deref(),
            kind: target.kind.as_str(),
            name: &target.name,
        },
        protected,
    );
}

/// A target named by plain words, for things that are not a `ResourceKind` (a Helm release).
pub(super) struct Target<'a> {
    pub(super) namespace: Option<&'a str>,
    pub(super) kind: &'a str,
    pub(super) name: &'a str,
}

/// `.target` for any [`Target`].
pub(super) fn target_grid_of(
    ui: &mut Ui,
    theme: &Theme,
    chip: &super::ContextChip,
    target: &Target<'_>,
    protected: bool,
) {
    let p = theme.palette;
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Rows are as tall as their text (`.target` rows), not a 28-point control.
            ui.spacing_mut().interact_size.y = 0.0;
            Grid::new("confirm-target")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    let label = |ui: &mut Ui, text: &str| {
                        ui.set_min_width(96.0);
                        ui.set_min_height(ROW_HEIGHT);
                        ui.label(RichText::new(text).color(p.ink_3));
                    };
                    label(ui, "Context");
                    let row = vec2(ui.available_width(), ROW_HEIGHT);
                    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter().rect_filled(rect, 2.0, chip.color);
                        ui.label(RichText::new(&chip.name).color(p.ink));
                        if protected {
                            badge(ui, theme, "protected");
                        }
                    });
                    ui.end_row();
                    label(ui, "Namespace");
                    let namespace = target.namespace.unwrap_or("(cluster-scoped)");
                    ui.label(RichText::new(namespace).color(p.ink));
                    ui.end_row();
                    label(ui, "Kind");
                    ui.label(RichText::new(target.kind).color(p.ink));
                    ui.end_row();
                    label(ui, "Name");
                    ui.add(egui::Label::new(RichText::new(target.name).color(p.ink)).wrap());
                    ui.end_row();
                });
        });
}

/// `.badge.acc`: the soft accent chip that says "protected".
pub(super) fn badge(ui: &mut Ui, theme: &Theme, text: &str) {
    let p = theme.palette;
    Frame::new()
        .fill(p.accent_soft)
        .corner_radius(CornerRadius::same(u8::MAX))
        .inner_margin(Margin::symmetric(7, 0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(p.accent));
        });
}

/// `.notice`: a soft box with an icon, for the dry-run result and for outcomes.
pub(super) fn notice(ui: &mut Ui, theme: &Theme, tone: Tone, lines: &[String]) {
    let p = theme.palette;
    let (ink, soft) = tone.colors(&p);
    let icon = match tone {
        Tone::Bad | Tone::Warn => icons::WARNING,
        Tone::Info => egui_phosphor::regular::INFO,
    };
    Frame::new()
        .fill(soft)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(RichText::new(icon).size(18.0).color(ink));
                // A long list (a drain with many pods left) scrolls, so Close stays on screen.
                // The row is left to right; the lines stack top down in what is left of it.
                let column = egui::Rect::from_min_size(
                    ui.cursor().min,
                    vec2(ui.available_width(), NOTICE_MAX_HEIGHT),
                );
                let builder = egui::UiBuilder::new()
                    .max_rect(column)
                    .layout(Layout::top_down(Align::Min));
                ui.scope_builder(builder, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(NOTICE_MAX_HEIGHT)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            for line in lines {
                                ui.add(egui::Label::new(RichText::new(line).color(p.ink)).wrap());
                            }
                        });
                });
            });
        });
}

/// The label and field that ask for the object's name on a protected context.
fn typed_name(ui: &mut Ui, d: &mut ConfirmDialog, theme: &Theme, reaction: &mut Reaction) {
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
    let id = Id::new("confirm-dialog-typed");
    // `.typename`: a bordered field; the border turns to the accent while it has focus.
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

/// `.dialog-f`: Cancel (Esc) and the action's own button.
fn footer(ui: &mut Ui, d: &ConfirmDialog, theme: &Theme, reaction: &mut Reaction) {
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
                super::mcp::decline_button(ui, d, theme, reaction);
                cancel_button(ui, d, theme, reaction);
            });
        })
        .response
        .rect;
    // `.dialog-f{border-top:1px solid var(--line)}`.
    ui.painter()
        .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
}

fn cancel_button(ui: &mut Ui, d: &ConfirmDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    let label = if matches!(d.stage, Stage::Outcome(_) | Stage::ResultUnknown) {
        "Close"
    } else if d.is_mcp() {
        // An MCP proposal stays waiting: "Later" keeps it (the mock's footer).
        "Later"
    } else {
        "Cancel"
    };
    let mut job = LayoutJob::default();
    let font = FontId::proportional(13.0);
    job.append(label, 0.0, TextFormat::simple(font.clone(), p.ink));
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
    if ui.add_enabled(d.can_dismiss(), button).clicked() {
        reaction.press(Press::Cancel);
    }
}

/// The action's own button (`.btn.danger.solid`): "Delete pod". Hidden once the dialog only
/// reports an outcome.
fn go_button(ui: &mut Ui, d: &ConfirmDialog, theme: &Theme, reaction: &mut Reaction) {
    if matches!(d.stage, Stage::Outcome(_) | Stage::ResultUnknown) {
        return;
    }
    let p = theme.palette;
    let tone = if matches!(d.stage, Stage::Form) {
        Tone::Info
    } else {
        d.view
            .as_ref()
            .map_or_else(|| Tone::of(d.action.risk()), |v| Tone::of(v.risk))
    };
    let (fill, ink) = match tone {
        Tone::Bad => (p.bad, p.on_bad),
        Tone::Warn => (p.warn, p.on_bad),
        Tone::Info => (p.accent, p.accent_ink),
    };
    let in_form = matches!(d.stage, Stage::Form);
    let text = if in_form {
        "Next".to_owned()
    } else {
        format!("{} {}", d.action.verb(), kind_word(d.target.kind))
    };
    let enabled = if in_form {
        d.scale
            .as_ref()
            .is_some_and(scale::ScaleField::next_enabled)
    } else {
        d.can_confirm()
    };
    let button = Button::new(RichText::new(text).color(ink))
        .fill(fill)
        .stroke(Stroke::new(1.0, fill))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height));
    let response = ui.add_enabled(enabled, button);
    // The mock focuses the danger button when there is no name to type.
    let no_name = d.view.as_ref().is_some_and(|v| !v.needs_typed_name);
    if no_name && !d.focused && d.can_confirm() {
        response.request_focus();
        reaction.focused = true;
    }
    if response.clicked() {
        if in_form {
            reaction.press(Press::Next);
        } else {
            reaction.press(Press::Confirm);
        }
    }
}

/// How far the toast sits above the window's bottom edge (`.toast` in the mock).
const TOAST_UP: f32 = 44.0;
/// The gap between the toast and an open dialog it moves clear of.
const TOAST_GAP: f32 = 12.0;

/// `.toast`: a dark pill at the bottom centre, 44 points up. It is drawn above everything, so it
/// moves clear of an open dialog: below it when there is room, otherwise above it.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn toast(ctx: &Context, theme: &Theme, text: &str) {
    let p = theme.palette;
    let id = Id::new("confirm-toast");
    let up = toast_up(ctx, id);
    Area::new(id)
        .order(Order::Tooltip)
        .interactable(false)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -up))
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.ink)
                .corner_radius(CornerRadius::same(theme.radii.l))
                .shadow(theme.shadows.sh_2)
                .inner_margin(Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).color(p.sheet));
                });
        });
}

/// How far above the window's bottom edge the toast's bottom goes: 44 points, or clear of the
/// open dialog (sizes from the last frame, as egui keeps them).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn toast_up(ctx: &Context, id: Id) -> f32 {
    let screen = ctx.content_rect();
    let (last, dialog) = ctx.memory(|m| {
        let dialog = m.top_modal_layer().and_then(|layer| m.area_rect(layer.id));
        (m.area_rect(id), dialog)
    });
    let (Some(last), Some(dialog)) = (last, dialog) else {
        return TOAST_UP;
    };
    let size = last.size();
    let at = |up: f32| {
        egui::Rect::from_min_size(
            egui::pos2(screen.center().x - size.x / 2.0, screen.max.y - up - size.y),
            size,
        )
    };
    if !at(TOAST_UP).intersects(dialog) {
        return TOAST_UP;
    }
    let below = screen.max.y - (dialog.max.y + TOAST_GAP + size.y);
    if below >= TOAST_GAP {
        return below;
    }
    let above = screen.max.y - (dialog.min.y - TOAST_GAP);
    if dialog.min.y - TOAST_GAP - size.y >= screen.min.y {
        return above;
    }
    TOAST_UP
}
