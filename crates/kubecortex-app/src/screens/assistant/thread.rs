//! The conversation: what the user sent, what the assistant answered, what it is reading now and
//! what went wrong. Rows are laid out only when they are in view (rule D10): the height of a row
//! drawn once is kept, and a row far outside the viewport becomes empty space of that height.

use super::notice::{NoticeTone, notice};
use super::rich::{button, muted, paragraph, who};
use super::state::{Conversation, Entry, Heights};
use super::words::{self, Remedy, Tone, step_words};
use super::{Ctx, PanelEvent, answer, proposal};
use egui::{CornerRadius, Frame, Margin, RichText, ScrollArea, Ui};
use egui_phosphor::regular::{CHECK_CIRCLE, CIRCLE_NOTCH, STOP, WARNING};
use kubecortex_core::{ReadState, ReadStep};

/// Rows this far (points) outside the viewport are not laid out.
const OVERSCAN: f32 = 400.0;

/// Draws the contract and the thread of `conversation` (or `empty` when there is none) in a scroll
/// area that follows its end.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show(
    ui: &mut Ui,
    cx: &Ctx<'_>,
    conversation: Option<&mut Conversation>,
    empty: &str,
    full_contract: bool,
    events: &mut Vec<PanelEvent>,
) {
    ScrollArea::vertical()
        .id_salt("assistant-conversation")
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            ui.set_width(ui.available_width());
            let content_top = ui.cursor().min.y;
            super::frame::contract(ui, cx.theme, cx.host, full_contract);
            let Some(conversation) = conversation else {
                ui.vertical_centered(|ui| {
                    ui.add_space(26.0);
                    ui.label(
                        RichText::new(crate::theme::icons::SPARKLE)
                            .size(14.0)
                            .color(cx.theme.palette.ink_3),
                    );
                    ui.label(RichText::new(empty).color(cx.theme.palette.ink_2));
                });
                return;
            };
            let width = ui.available_width();
            if (conversation.heights.width - width).abs() > 0.5 {
                conversation.heights = Heights {
                    width,
                    rows: Vec::new(),
                };
            }
            let count = conversation.entries.len();
            conversation.heights.rows.resize(count, None);
            for index in 0..count {
                let top = ui.cursor().min.y - content_top;
                let known = conversation.heights.rows.get(index).copied().flatten();
                if let Some(h) = known
                    && (top + h < viewport.min.y - OVERSCAN || top > viewport.max.y + OVERSCAN)
                {
                    ui.add_space(h);
                    continue;
                }
                let before = ui.cursor().min.y;
                if let Some(entry) = conversation.entries.get(index) {
                    row(ui, cx, conversation, entry, events);
                }
                ui.add_space(14.0);
                let h = ui.cursor().min.y - before;
                if let Some(slot) = conversation.heights.rows.get_mut(index) {
                    *slot = Some(h);
                }
            }
            live(ui, cx, conversation, events);
        });
}

fn row(
    ui: &mut Ui,
    cx: &Ctx<'_>,
    conversation: &Conversation,
    entry: &Entry,
    events: &mut Vec<PanelEvent>,
) {
    match entry {
        Entry::Me(text) => me(ui, cx, text),
        Entry::Answer(answered, proposals) => {
            answer::show(ui, cx, answered, events);
            for proposed in proposals {
                proposal::show(
                    ui,
                    cx,
                    &proposal::Card {
                        proposal: proposed,
                        review: conversation.reviews.get(&proposed.id),
                        dismissed: conversation.dismissed.contains(&proposed.id),
                        here: cx.current == Some(&proposed.context),
                    },
                    events,
                );
            }
        }
        Entry::Failed(error) => failed(ui, cx, error, events),
        Entry::Stopped(steps) => {
            who(ui, cx.theme, "Assistant");
            notice(
                ui,
                cx.theme,
                NoticeTone::Info,
                "Stopped",
                "Nothing was answered. Ask again to start over.",
                |ui| {
                    if button(ui, "Ask again").clicked() {
                        events.push(PanelEvent::Resend);
                    }
                },
            );
            for step in steps {
                step_row(ui, cx, step);
            }
        }
    }
}

/// `.msg.me`: the user's words in a rounded box set in from the left.
fn me(ui: &mut Ui, cx: &Ctx<'_>, text: &str) {
    let p = &cx.theme.palette;
    who(ui, cx.theme, "You");
    ui.horizontal(|ui| {
        ui.add_space(32.0);
        Frame::new()
            .fill(p.sheet_2)
            .stroke(egui::Stroke::new(1.0, p.line))
            .corner_radius(CornerRadius {
                nw: 12,
                ne: 12,
                sw: 12,
                se: 4,
            })
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                paragraph(ui, cx.theme, text, p.ink);
            });
    });
}

fn failed(
    ui: &mut Ui,
    cx: &Ctx<'_>,
    error: &kubecortex_core::AssistantError,
    events: &mut Vec<PanelEvent>,
) {
    let f = words::failure(error, cx.host);
    who(ui, cx.theme, "Assistant");
    let tone = match f.tone {
        Tone::Bad => NoticeTone::Bad,
        Tone::Warn => NoticeTone::Warn,
    };
    notice(ui, cx.theme, tone, &f.title, &f.body, |ui| {
        if let Some(quote) = &f.quote {
            ui.add_space(4.0);
            ui.label(
                RichText::new(quote)
                    .monospace()
                    .size(12.0)
                    .color(cx.theme.palette.ink)
                    .background_color(cx.theme.palette.sheet_3),
            );
            ui.add_space(2.0);
        }
        if f.remedies.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for remedy in f.remedies {
                match remedy {
                    Remedy::Settings => {
                        if button(ui, "Open assistant settings").clicked() {
                            events.push(PanelEvent::OpenSettings);
                        }
                    }
                    Remedy::Again => {
                        if button(ui, "Send again").clicked() {
                            events.push(PanelEvent::Resend);
                        }
                    }
                }
            }
        });
    });
}

/// The running turn: "Assistant, reading", one row per read, and Stop.
fn live(ui: &mut Ui, cx: &Ctx<'_>, conversation: &Conversation, events: &mut Vec<PanelEvent>) {
    if !conversation.running() {
        return;
    }
    who(ui, cx.theme, "Assistant, reading");
    for step in &conversation.steps {
        step_row(ui, cx, step);
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if super::rich::icon_button(ui, STOP, "Stop").clicked() {
            events.push(PanelEvent::Stop);
        }
        muted(
            ui,
            cx.theme,
            &format!("Stops the reads and the request to {}.", cx.host),
        );
    });
}

/// `.reading`: an icon for where the read stands, its verb and the engine's words for it.
fn step_row(ui: &mut Ui, cx: &Ctx<'_>, step: &ReadStep) {
    let p = &cx.theme.palette;
    let (verb, what) = step_words(step);
    let (icon, tint) = match &step.state {
        ReadState::Running => (CIRCLE_NOTCH, p.ink_3),
        ReadState::Done(_) => (CHECK_CIRCLE, p.ink_3),
        ReadState::Failed { .. } => (WARNING, p.bad),
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new(icon).color(tint));
        ui.label(RichText::new(format!("{verb} {what}")).color(p.ink_2));
        if let ReadState::Done(source) = &step.state {
            ui.label(
                RichText::new(words::fresh(source.freshness, cx.zone))
                    .size(13.0)
                    .color(p.ink_3),
            );
        }
    });
}
