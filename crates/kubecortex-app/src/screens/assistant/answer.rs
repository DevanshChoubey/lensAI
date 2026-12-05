//! An answer: its byline, the stale banner, each block with its source chips, the cut-off notice
//! and "What I read" (the mock's `asstThread` states). Every freshness, count and banner is from
//! the `Answer` the engine returned (rules A2, C5); the panel sorts nothing and re-derives none.

use super::notice::{NoticeTone, notice};
use super::rich::{button, chip_of, left_rule, muted, paragraph, paragraph_led, who};
use super::words::{byline, is_secret_keys, read_row};
use super::{Ctx, PanelEvent};
use egui::{RichText, Ui};
use kubecortex_core::{Answer, AnswerBlock, SourceId};

/// Draws `answer` under the "Assistant" label.
pub(super) fn show(ui: &mut Ui, cx: &Ctx<'_>, answer: &Answer, events: &mut Vec<PanelEvent>) {
    who(ui, cx.theme, &byline(answer, cx.zone));
    ui.spacing_mut().item_spacing.y = 8.0;
    if let Some(since) = answer.stale_since() {
        let at = crate::shell::format_hms(since, cx.zone);
        notice(
            ui,
            cx.theme,
            NoticeTone::Warn,
            "Part of this answer is stale",
            &format!(
                "A watch behind a cited source dropped at {at}, so the figures from it are from \
                 then, not from now. Each source says how fresh it was."
            ),
            |ui| {
                if button(ui, "Read again").clicked() {
                    events.push(PanelEvent::Resend);
                }
            },
        );
    }
    for block in &answer.blocks {
        block_row(ui, cx, answer, block, events);
    }
    if answer.cut_off {
        notice(
            ui,
            cx.theme,
            NoticeTone::Warn,
            "Cut off",
            "The reply stopped at the model's output limit and may be incomplete. Nothing after \
             the cut is shown, and nothing was proposed.",
            |ui| {
                if button(ui, "Ask it to continue").clicked() {
                    events.push(PanelEvent::Send("Please continue.".to_owned()));
                }
            },
        );
    }
    if !answer.reads.is_empty() {
        reads(ui, cx, answer);
    }
    secret_line(ui, cx, answer, events);
}

fn block_row(
    ui: &mut Ui,
    cx: &Ctx<'_>,
    answer: &Answer,
    block: &AnswerBlock,
    events: &mut Vec<PanelEvent>,
) {
    let p = &cx.theme.palette;
    match block {
        AnswerBlock::Claim { text, sources } => {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                paragraph(ui, cx.theme, text, p.ink);
                chips(ui, cx, answer, sources, events);
            });
        }
        AnswerBlock::Unsourced { text } => {
            left_rule(ui, p.line_2, true, |ui| {
                ui.label(
                    RichText::new("No source")
                        .size(11.0)
                        .strong()
                        .color(p.ink_3),
                );
                paragraph(ui, cx.theme, text, p.ink_2);
            });
        }
        AnswerBlock::NotEstablished { text } => {
            left_rule(ui, p.line_2, false, |ui| {
                not_established(ui, cx, text);
            });
        }
    }
}

/// The engine keeps the model's own words, which usually start "Not established:" (its parser
/// finds the block by that head). Bold that head; with none, say it, so the block is never bare.
fn not_established(ui: &mut Ui, cx: &Ctx<'_>, text: &str) {
    const HEAD: &str = "not established";
    let p = &cx.theme.palette;
    let starts = text
        .get(..HEAD.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(HEAD));
    if !starts {
        paragraph_led(ui, cx.theme, "Not established:", text, p.ink_2);
        return;
    }
    let (head, rest) = text.split_at(HEAD.len());
    match rest.strip_prefix(':') {
        Some(rest) => paragraph_led(
            ui,
            cx.theme,
            &format!("{head}:"),
            rest.trim_start(),
            p.ink_2,
        ),
        None => paragraph_led(ui, cx.theme, head, rest.trim_start(), p.ink_2),
    }
}

/// The chips under a claim, one per source it names, with the read's own freshness.
fn chips(
    ui: &mut Ui,
    cx: &Ctx<'_>,
    answer: &Answer,
    ids: &[SourceId],
    events: &mut Vec<PanelEvent>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 4.0);
        for id in ids {
            if let Some(source) = answer.reads.iter().find(|s| s.id == *id)
                && chip_of(ui, cx.theme, source, cx.zone)
            {
                events.push(PanelEvent::OpenSource(source.kind, source.target.clone()));
            }
        }
    });
}

/// `<details>` "What I read (N)": every read of the turn, cited or not.
fn reads(ui: &mut Ui, cx: &Ctx<'_>, answer: &Answer) {
    let p = &cx.theme.palette;
    egui::CollapsingHeader::new(
        RichText::new(format!("What I read ({})", answer.reads.len()))
            .size(12.0)
            .color(p.ink_3),
    )
    .id_salt(("reads", answer.reads.first().map(|s| s.read_at)))
    .show(ui, |ui| {
        for source in &answer.reads {
            ui.label(
                RichText::new(format!("\u{2022} {}", read_row(source, cx.zone)))
                    .size(12.0)
                    .color(p.ink_2),
            );
        }
        muted(
            ui,
            cx.theme,
            "Not sent: Secret values, Helm values, terminal contents, other env values, \
             ConfigMap values.",
        );
    });
}

/// For an answer that read a Secret's key names: values were not sent, and the Secret opens.
fn secret_line(ui: &mut Ui, cx: &Ctx<'_>, answer: &Answer, events: &mut Vec<PanelEvent>) {
    let secrets: Vec<_> = answer
        .reads
        .iter()
        .filter(|s| is_secret_keys(s.kind))
        .collect();
    if secrets.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        for source in secrets {
            if button(ui, "Open the Secret").clicked() {
                events.push(PanelEvent::OpenSource(source.kind, source.target.clone()));
            }
        }
    });
    muted(
        ui,
        cx.theme,
        &format!(
            "{} Secret values were not sent for this answer.",
            egui_phosphor::regular::LOCK_SIMPLE
        ),
    );
}
