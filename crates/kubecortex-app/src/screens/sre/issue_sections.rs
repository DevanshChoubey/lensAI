//! The issue's sections under the actions: Summary, Why it matters (with Triage now's run and its
//! compact line), Evidence (one row per finding, each reading and its freshness), What changed
//! before, and Explain more (kept answers, the running state with Stop, the question and Ask).
//! Every row and figure is the engine's; the Evidence heading counts the rows it draws.
//!
//! provenance: derived: `design/mock/index.html` `sreDetail` (`why`, `ev`, `chg`, `explain`) and
//! `sreEvFresh` (2026-12-09); `docs/plans/wave-34.md` item 4 (no prose summary, no invented why).

use super::issue::{IssueCx, Press};
use super::issue_words as words;
use super::{IssueExtra, JobLook, SreAction, draw};
use crate::theme::{self};
use egui::{RichText, Ui};
use kubecortex_api::SreRun;
use kubecortex_api::sre::triage::service::TriageStatus;
use kubecortex_core::sre::Issue;

/// Draws the sections and adds what was pressed to `pressed`.
pub(super) fn sections(
    ui: &mut Ui,
    cx: &IssueCx<'_>,
    issue: &Issue,
    extra: Option<&IssueExtra>,
    question: &mut String,
    pressed: &mut Vec<Press>,
) {
    heading(ui, cx, "Summary");
    text(ui, cx, &words::summary(issue, cx.now, cx.zone));
    why(ui, cx, issue, extra, pressed);
    evidence(ui, cx, issue);
    changes(ui, cx, issue, extra);
    explain(ui, cx, issue, extra, question, pressed);
    ui.add_space(12.0);
}

fn heading(ui: &mut Ui, cx: &IssueCx<'_>, title: &str) {
    ui.add_space(10.0);
    ui.label(
        RichText::new(title)
            .font(theme::semibold_font(13.0))
            .color(cx.theme.palette.ink),
    );
}

fn text(ui: &mut Ui, cx: &IssueCx<'_>, words: &str) {
    ui.add(egui::Label::new(RichText::new(words).color(cx.theme.palette.ink)).wrap());
}

/// The run on this issue, when the run going on is one, and of the kind asked for.
fn run_here<'e>(extra: Option<&'e IssueExtra>, issue: &Issue, ask: bool) -> Option<&'e JobLook> {
    extra
        .and_then(|e| e.job.as_ref())
        .filter(|j| j.issue == issue.id && j.question.is_some() == ask)
}

/// "Running Claude Code ... 6 s" and Stop.
fn running(ui: &mut Ui, cx: &IssueCx<'_>, job: &JobLook, what: &str, pressed: &mut Vec<Press>) {
    ui.horizontal_wrapped(|ui| {
        let name = job.command.as_deref().unwrap_or("the triage command");
        draw::muted(
            ui,
            cx.theme,
            &format!(
                "{}  Running {name} on {what}… {} s",
                egui_phosphor::regular::HOURGLASS,
                job.secs
            ),
        );
        if draw::button(ui, cx.theme, egui_phosphor::regular::STOP, "Stop") {
            pressed.push(Press::Act(SreAction::Stop(job.issue.clone())));
        }
    });
}

fn note(ui: &mut Ui, cx: &IssueCx<'_>, extra: Option<&IssueExtra>, ask: bool) {
    if let Some(n) = extra.and_then(|e| e.note.as_ref()).filter(|n| n.ask == ask) {
        ui.add(
            egui::Label::new(
                RichText::new(&n.text)
                    .size(12.0)
                    .color(cx.theme.palette.warn),
            )
            .wrap(),
        );
    }
}

fn why(
    ui: &mut Ui,
    cx: &IssueCx<'_>,
    issue: &Issue,
    extra: Option<&IssueExtra>,
    pressed: &mut Vec<Press>,
) {
    heading(ui, cx, &words::why_heading(issue));
    let lines = words::why_lines(issue, cx.triage, cx.zone);
    let verdict = issue.verdict().is_some();
    for (n, line) in lines.iter().enumerate() {
        if verdict && n == 0 {
            text(ui, cx, line);
        } else {
            draw::muted(ui, cx.theme, line);
        }
    }
    if !verdict && cx.triage.status == TriageStatus::NotSet {
        ui.add_space(4.0);
        if draw::button(
            ui,
            cx.theme,
            egui_phosphor::regular::GEAR_SIX,
            "Choose a command",
        ) {
            pressed.push(Press::Act(SreAction::OpenSettings));
        }
    }
    if let Some(job) = run_here(extra, issue, false) {
        running(ui, cx, job, "the masked brief", pressed);
    }
    note(ui, cx, extra, false);
}

fn evidence(ui: &mut Ui, cx: &IssueCx<'_>, issue: &Issue) {
    heading(ui, cx, &format!("Evidence ({})", issue.findings.len()));
    let p = &cx.theme.palette;
    let paused = matches!(cx.run, SreRun::Paused { .. });
    for finding in &issue.findings {
        egui::Frame::new()
            .stroke(egui::Stroke::new(1.0, p.line))
            .corner_radius(egui::CornerRadius::same(cx.theme.radii.m))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(words::finding_title(finding)).color(p.ink));
                    let (tone, fresh) = words::freshness(finding, paused, cx.zone);
                    draw::Chip::of_tone(p, tone).show(ui, &fresh);
                });
                if !finding.readings.is_empty() {
                    let readings: Vec<String> = finding
                        .readings
                        .iter()
                        .map(|r| words::reading_text(r, cx.zone))
                        .collect();
                    draw::muted(ui, cx.theme, &readings.join(" · "));
                }
            });
    }
}

fn changes(ui: &mut Ui, cx: &IssueCx<'_>, issue: &Issue, extra: Option<&IssueExtra>) {
    heading(ui, cx, "What changed before");
    let lookback = extra.and_then(|e| e.lookback.as_deref());
    let changes = words::changes(issue, lookback, cx.zone);
    let p = &cx.theme.palette;
    for (at, what, revision) in &changes.rows {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(at).monospace().size(12.0).color(p.ink_3));
            ui.label(RichText::new(what).strong().color(p.ink));
            if let Some(revision) = revision {
                ui.label(RichText::new(revision).color(p.ink_2));
            }
        });
    }
    if changes.rows.is_empty() {
        text(ui, cx, &changes.sentence);
    } else {
        draw::muted(ui, cx.theme, &changes.sentence);
    }
    draw::muted(ui, cx.theme, words::NO_VALUES);
}

fn explain(
    ui: &mut Ui,
    cx: &IssueCx<'_>,
    issue: &Issue,
    extra: Option<&IssueExtra>,
    question: &mut String,
    pressed: &mut Vec<Press>,
) {
    heading(ui, cx, "Explain more");
    let p = &cx.theme.palette;
    for answer in &issue.explain {
        ui.label(RichText::new(&answer.question).strong().color(p.ink));
        egui::Frame::new()
            .fill(p.sheet_2)
            .corner_radius(egui::CornerRadius::same(cx.theme.radii.m))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                text(ui, cx, &answer.text);
            });
        draw::muted(
            ui,
            cx.theme,
            &words::answer_label(&answer.by, answer.at, cx.zone),
        );
    }
    if let Some(job) = run_here(extra, issue, true) {
        if let Some(q) = &job.question {
            ui.label(RichText::new(q).strong().color(p.ink));
        }
        running(ui, cx, job, "the brief and your question", pressed);
        note(ui, cx, extra, true);
        return;
    }
    note(ui, cx, extra, true);
    if extra.and_then(|e| e.job.as_ref()).is_some() {
        // One run at a time (the engine's gate): never offer to ask while another runs.
        draw::muted(
            ui,
            cx.theme,
            "A triage command is running; Ask is offered again when it ends.",
        );
        return;
    }
    let name = cx.triage.command.as_deref();
    let hint = format!(
        "Ask {} about this issue",
        name.unwrap_or("the triage command")
    );
    ui.add(
        egui::TextEdit::multiline(question)
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .hint_text(hint),
    );
    ui.horizontal_wrapped(|ui| {
        if draw::button(ui, cx.theme, egui_phosphor::regular::CHAT_TEXT, "Ask") {
            pressed.push(Press::Act(SreAction::Ask(
                issue.id.clone(),
                std::mem::take(question),
            )));
        }
        draw::muted(ui, cx.theme, &words::ask_hint(name));
    });
}
