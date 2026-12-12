//! Drawing the operator dialog (`CONFIRMS.sync`, `reconcile`, `promote`, `pin`, `kedaPause`,
//! `protect` and `forceSync` in `design/mock/index.html`): the target, the engine's effect line
//! (with the controller note), the dry run, the `resourceVersion` the write is bound to, the
//! warnings, and the typed name on a protected context. A write gets the info icon and the
//! primary button; a destructive one the red ones (the plan's risk decides).

use super::fit::Fit;
use super::ops::{OpsDialog, Pin, PrDraftHook, Stage, Stopped};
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
pub(crate) const TYPED_ID: &str = "ops-dialog-typed";
/// The replicas field's id.
pub(crate) const PIN_ID: &str = "ops-dialog-pin";

/// The refusal's slot (rule A11). Called wherever the dialog shows a refusal, and draws nothing:
/// the refusal's own words say why. There is no pull-request panel (owner decision 2026-12-12);
/// production changes end prepared for Git, and the delivery tool applies them after a merge.
pub(crate) fn pr_draft_slot(_ui: &mut Ui, _theme: &Theme, _hook: &PrDraftHook<'_>) {}

fn tone(d: &OpsDialog) -> Tone {
    d.facts.as_ref().map_or(Tone::Info, |f| Tone::of(f.risk))
}

/// The dialog's title, subtitle and, where it stopped, the banner's lines.
pub(super) fn words(d: &OpsDialog) -> Words {
    let plain = |subtitle: &str| Words {
        title: match &d.title {
            Some(title) => title.clone(),
            None => format!("{}?", d.verb),
        },
        subtitle: subtitle.to_owned(),
        tone: tone(d),
        banner: None,
    };
    let stopped = |lines: Vec<String>| Words {
        banner: Some((Tone::Bad, lines)),
        ..plain("This was not done.")
    };
    if let Some(words) = d.title.as_ref().and_then(|_| op_stopped(d)) {
        return words;
    }
    match &d.stage {
        Stage::Pin { .. } => plain("Choose the number of replicas, then check the dry run."),
        Stage::Preparing(_) => plain("Reading the object and asking the server for a dry run."),
        Stage::Images(_) => Words {
            title: d.verb.clone(),
            ..plain("Type the new image, then check the dry run.")
        },
        Stage::Drafting(..) => plain("Looking up where this change would go."),
        Stage::Drafted(..) => Words {
            title: "Production changes go through a pull request".to_owned(),
            ..plain(&format!(
                "{} is protected. KubeCortex AI does not apply this change; it prepares it for Git.",
                d.chip.name
            ))
        },
        Stage::Ready => plain("Check the target before you confirm."),
        Stage::Confirming(_) => plain("Sent. Waiting for the answer."),
        Stage::Unavailable(lines) => {
            let mut lines = lines.clone();
            lead(&mut lines, "Cannot be confirmed");
            stopped(lines)
        }
        Stage::Stopped(Stopped::Refused(reason)) => stopped(vec![
            format!("Not confirmed: {reason}"),
            "Nothing was sent.".to_owned(),
        ]),
        Stage::Stopped(Stopped::Conflict(message)) => stopped(vec![
            format!("Not applied: the object changed since it was shown. {message}"),
            "Read it again with F5 and look before trying again.".to_owned(),
        ]),
        Stage::Stopped(Stopped::Partial(done, remaining)) => {
            let mut lines = vec![format!("Partly done: {done}")];
            lines.extend(remaining.iter().map(|r| format!("Not done: {r}")));
            stopped(lines)
        }
        Stage::Stopped(Stopped::Failed(failure)) => stopped(vec![format!(
            "Failed: {}",
            match failure {
                Failure::Conflict(m) | Failure::Refused(m) | Failure::Failed(m) => m.clone(),
                Failure::Lost => "the request stopped before it answered.".to_owned(),
            }
        )]),
        Stage::Unknown => stopped(vec![
            "No answer: the request stopped before it answered, so it is not known whether the \
             write went through."
                .to_owned(),
            "Read the object again with F5 before trying again.".to_owned(),
        ]),
    }
}

/// How a change to one object, a debug container or a copy stopped (Wave 24). `None` where the
/// words every operator dialog has will do.
fn op_stopped(d: &OpsDialog) -> Option<Words> {
    let Stage::Stopped(stopped) = &d.stage else {
        return None;
    };
    let nothing = match d.verb.as_str() {
        "Delete" => "Nothing was deleted",
        "Copy" => "Nothing was copied",
        _ => "Nothing was changed",
    };
    let words = |title: String, tone: Tone, lines: Vec<String>| {
        Some(Words {
            title,
            subtitle: String::new(),
            tone,
            banner: Some((tone, lines)),
        })
    };
    match stopped {
        Stopped::Conflict(message) => words(
            nothing.to_owned(),
            Tone::Bad,
            vec![
                message.clone(),
                "Look at it again, then start over if you still want to.".to_owned(),
            ],
        ),
        // The server took the delete; what is left is why the object is still there.
        Stopped::Partial(done, remaining) if d.verb == "Delete" => words(
            "Delete sent".to_owned(),
            Tone::Info,
            std::iter::once(done).chain(remaining).cloned().collect(),
        ),
        Stopped::Refused(reason) => words(nothing.to_owned(), Tone::Bad, vec![reason.clone()]),
        Stopped::Partial(..) | Stopped::Failed(_) => None,
    }
}

fn lead(lines: &mut [String], lead: &str) {
    if let Some(first) = lines.first_mut() {
        *first = format!("{lead}: {first}");
    }
}

/// Draws the modal and says what the user did.
pub(super) fn draw(d: &mut OpsDialog, ctx: &Context, theme: &Theme) -> Reaction {
    let id = Id::new("ops-dialog");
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

fn body(ui: &mut Ui, d: &mut OpsDialog, theme: &Theme, words: &Words) -> Reaction {
    let mut reaction = Reaction::default();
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
            let protected =
                d.title.is_none() && d.facts.as_ref().is_some_and(|f| f.needs_typed_name);
            let kind = d
                .facts
                .as_ref()
                .map_or(d.kind.as_str(), |f| f.kind.as_str());
            target_grid_of(
                ui,
                theme,
                &d.chip,
                &Target {
                    namespace: d.namespace.as_deref(),
                    kind,
                    name: &d.name,
                },
                protected,
            );
            if let Some((tone, lines)) = &words.banner {
                notice(ui, theme, *tone, lines);
                if let Some(hook) = d.pr_hook() {
                    pr_draft_slot(ui, theme, &hook);
                }
            } else if matches!(d.stage, Stage::Pin { .. }) {
                pin_field(ui, d, theme, &mut reaction);
            } else if super::ops_w40_view::stage_body(ui, d, theme, &mut reaction) {
                // The Set image form or a pull request draft (Wave 40).
            } else if let Some(facts) = d.facts.clone() {
                ui.label(RichText::new(&facts.effect).color(p.ink));
                let tone = if facts.dry_run.0 {
                    Tone::Info
                } else {
                    Tone::Bad
                };
                let mut lines = facts.dry_run.1.clone();
                // A copy changes no object the API could bind it to.
                if !facts.version.is_empty() {
                    lines.push(format!(
                        "Bound to resourceVersion {}: if the object changes first, nothing is \
                         applied.",
                        facts.version
                    ));
                }
                notice(ui, theme, tone, &lines);
                super::ops_w40_view::view_block(ui, theme, facts.view.as_ref());
                sync_options(ui, d, theme, &mut reaction);
                for line in &d.early {
                    notice(ui, theme, Tone::Warn, std::slice::from_ref(line));
                }
                for (title, more) in &facts.warnings {
                    let mut lines = vec![title.clone()];
                    lines.extend(more.iter().cloned());
                    notice(ui, theme, Tone::Warn, &lines);
                }
                if facts.needs_typed_name {
                    typed_name(ui, d, theme, &mut reaction);
                }
            } else {
                ui.label(RichText::new("Preparing...").color(p.ink_3));
            }
            if d.stage.cancellable() {
                ui.label(
                    RichText::new("Switching context or namespace cancels this confirmation.")
                        .size(12.0)
                        .color(p.ink_3),
                );
            }
        });
    reaction
}

pub(super) fn field(ui: &mut Ui, theme: &Theme, id: Id, text: &mut String) -> egui::Response {
    let p = theme.palette;
    let border = if ui.memory(|m| m.has_focus(id)) {
        p.accent
    } else {
        p.line_2
    };
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.add(
                TextEdit::singleline(text)
                    .id(id)
                    .font(FontId::monospace(12.0))
                    .frame(Frame::NONE)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner
}

fn pin_field(ui: &mut Ui, d: &mut OpsDialog, theme: &Theme, reaction: &mut Reaction) {
    let Stage::Pin { field: text, what } = &mut d.stage else {
        return;
    };
    let words = match what {
        Pin::Autoscaler { .. } => {
            "Pinning sets min and max to one number, so the autoscaler keeps the workload there."
                .to_owned()
        }
        Pin::StatefulSet { now: Some(1), .. } => "It asks for 1 replica now.".to_owned(),
        Pin::StatefulSet { now: Some(n), .. } => format!("It asks for {n} replicas now."),
        Pin::StatefulSet { now: None, .. } => {
            "How many it asks for now could not be read.".to_owned()
        }
    };
    ui.label(RichText::new(words).color(theme.palette.ink));
    ui.label(RichText::new("Replicas").color(theme.palette.ink_2));
    let response = field(ui, theme, Id::new(PIN_ID), text);
    if !d.focused {
        response.request_focus();
        d.focused = true;
    }
    if d.pin_number().is_none() {
        notice(ui, theme, Tone::Bad, &["Type a whole number.".to_owned()]);
    }
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    if response.lost_focus() && enter && d.pin_number().is_some() {
        reaction.press(Press::Next);
    }
}

fn typed_name(ui: &mut Ui, d: &mut OpsDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        // Nothing of Wave 24 gets this far on a protected context (rule A11); a namespace delete
        // asks for the name everywhere.
        let why = match d.title {
            Some(_) => "Type ".to_owned(),
            None => format!("{} is protected. Type ", d.chip.name),
        };
        ui.label(RichText::new(why).color(p.ink));
        ui.label(
            RichText::new(&d.name)
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
        ui.label(RichText::new(" to confirm.").color(p.ink));
    });
    let response = field(ui, theme, Id::new(TYPED_ID), &mut d.typed);
    if !d.focused {
        response.request_focus();
        d.focused = true;
    }
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    if response.lost_focus() && enter && d.can_confirm() {
        reaction.press(Press::Confirm);
    }
}

fn footer(ui: &mut Ui, d: &OpsDialog, theme: &Theme, reaction: &mut Reaction) {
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
                cancel_button(ui, theme, (d.is_report(), d.is_in_flight()), reaction);
            });
        })
        .response
        .rect;
    ui.painter()
        .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
}

/// Cancel, or Close once the dialog only reports; off while a write is on its way.
pub(super) fn cancel_button(
    ui: &mut Ui,
    theme: &Theme,
    (report, in_flight): (bool, bool),
    reaction: &mut Reaction,
) {
    let p = theme.palette;
    let label = if report { "Close" } else { "Cancel" };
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
    if ui.add_enabled(!in_flight, button).clicked() {
        reaction.press(Press::Cancel);
    }
}

/// The verb's button: primary for a write, red for a destructive one, Next on the Pin stage.
fn go_button(ui: &mut Ui, d: &OpsDialog, theme: &Theme, reaction: &mut Reaction) {
    if d.is_report() {
        return;
    }
    let p = theme.palette;
    let images = matches!(d.stage, Stage::Images(_));
    let pin = matches!(d.stage, Stage::Pin { .. }) || images;
    if matches!(d.stage, Stage::Drafting(..)) {
        return;
    }
    let (fill, ink) = match tone(d) {
        Tone::Bad => (p.bad, p.on_bad),
        Tone::Warn | Tone::Info => (p.accent, p.accent_ink),
    };
    let label = if pin { "Next" } else { d.verb.as_str() };
    let button = Button::new(RichText::new(label).color(ink))
        .fill(fill)
        .stroke(Stroke::new(1.0, fill))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height));
    let enabled = if images {
        super::ops_w40_view::form_ready(d)
    } else if pin {
        d.pin_number().is_some()
    } else {
        d.can_confirm()
    };
    let response = ui.add_enabled(enabled, button);
    let no_name = d.facts.as_ref().is_some_and(|f| !f.needs_typed_name);
    if !pin && no_name && !d.focused && d.can_confirm() {
        response.request_focus();
        reaction.focused = true;
    }
    if response.clicked() {
        reaction.press(if pin { Press::Next } else { Press::Confirm });
    }
}

/// Wave 29: the sync options and what each asks of Argo CD (the mock's `CONFIRMS["argo-sync"]`).
/// A change prepares the sync again, so the dry run and warnings above match what is ticked.
const SYNC_OPTIONS: [(&str, &str); 6] = [
    (
        "Prune",
        "Delete live objects that are no longer in Git. Off: they stay and show as needing prune.",
    ),
    (
        "Dry run",
        "Argo CD works out the sync and reports it, and applies nothing.",
    ),
    (
        "Apply only",
        "Apply each object and skip the PreSync, Sync and PostSync hooks.",
    ),
    (
        "Force",
        "Delete and recreate objects that cannot be patched. Pods restart; this can cause downtime.",
    ),
    (
        "Replace",
        "Replace each object instead of applying it: live fields that are not in Git are dropped.",
    ),
    (
        "Server-side apply",
        "Apply on the API server with field ownership; fields another manager owns are left alone.",
    ),
];

fn sync_options(ui: &mut Ui, d: &mut OpsDialog, theme: &Theme, reaction: &mut Reaction) {
    let ready = matches!(d.stage, Stage::Ready);
    let Some(choice) = &mut d.sync else {
        return;
    };
    let p = theme.palette;
    let o = &mut choice.options;
    let flags: [&mut bool; 6] = [
        &mut o.prune,
        &mut o.dry_run,
        &mut o.apply_only,
        &mut o.force,
        &mut o.replace,
        &mut o.server_side_apply,
    ];
    Frame::new()
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            ui.label(RichText::new("Sync options").strong().color(p.ink));
            for (flag, (name, what)) in flags.into_iter().zip(SYNC_OPTIONS) {
                ui.horizontal(|ui| {
                    let clicked = ui
                        .add_enabled_ui(ready, |ui| crate::tick::tick_bare(ui, &p, *flag, name))
                        .inner;
                    if clicked {
                        *flag = !*flag;
                        reaction.resync = true;
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(name).color(p.ink));
                        ui.label(RichText::new(what).size(12.0).color(p.ink_3));
                    });
                });
            }
        });
}
