//! One issue in the right pane or as the whole page (Wave 34): its head (title, context and
//! namespace, severity, verdict, "new", the outbox chip, first seen, the findings and what groups
//! them), then the actions block and the sections, in the mock's order ([`issue_body`]).
//!
//! provenance: derived: `design/mock/index.html` `sreDetail` and `design/mock/NOTES.md` "SRE
//! agent (2026-12-09)", Issue row of the nav table.

use super::draw::{Chip, severity_chip, verdict_chip};
use super::model::{Group, not_triaged_reason};
use super::{IssueExtra, SreAction, issue_actions, issue_sections, issue_words};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{Color32, RichText, Ui, Vec2};
use kubecortex_api::SreRun;
use kubecortex_api::sre::triage::service::StatusReport;
use kubecortex_core::sre::Issue;
use std::time::SystemTime;

/// How the issue's context is shown: its name, colour and whether it is protected.
#[derive(Debug, Clone)]
pub(crate) struct ContextLook {
    /// The name to show.
    pub(crate) name: String,
    /// Its swatch colour.
    pub(crate) color: Color32,
    /// A protected context ("(protected)" after the name).
    pub(crate) protected: bool,
}

impl ContextLook {
    /// "staging-eu", or "prod-payments (protected)".
    pub(crate) fn words(&self) -> String {
        if self.protected {
            format!("{} (protected)", self.name)
        } else {
            self.name.clone()
        }
    }
}

/// What the issue body draws with.
pub(crate) struct IssueCx<'a> {
    /// Colours and fonts.
    pub(crate) theme: &'a Theme,
    /// The injected clock's time (rule C6).
    pub(crate) now: SystemTime,
    /// The zone times are shown in.
    pub(crate) zone: ClockZone,
    /// What the agent is doing ("new" is shown while it is not off).
    pub(crate) run: SreRun,
    /// The issue's context.
    pub(crate) context: ContextLook,
    /// Drawn as the whole page rather than beside the list.
    pub(crate) expanded: bool,
    /// Whether triage can run, and the chosen command's name.
    pub(crate) triage: &'a StatusReport,
}

/// What the user pressed in the issue body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Press {
    /// Something for the app to carry out.
    Act(SreAction),
    /// Dismiss: open its dialog.
    Dismiss,
    /// Mute this kind here: open its dialog.
    Mute,
}

/// "cluster-scoped" or the namespace, as the rows say it.
pub(crate) fn namespace_words(issue: &Issue) -> &str {
    issue.namespace.as_deref().unwrap_or("cluster-scoped")
}

/// "1 finding", "3 findings".
pub(crate) fn findings_words(n: usize) -> String {
    if n == 1 {
        "1 finding".to_owned()
    } else {
        format!("{n} findings")
    }
}

/// The age of the issue: since it was first seen, by the injected clock.
pub(crate) fn age_words(issue: &Issue, now: SystemTime) -> String {
    kubecortex_core::age_since(issue.first_seen, now)
}

/// Draws one issue for the pane or the page: the head, the actions block, then Summary, Why it
/// matters, Evidence, What changed before and Explain more. `extra` is what the app read for
/// this issue (`None` on the frame it opened, before the app saw it). Returns what was pressed.
pub(crate) fn issue_body(
    ui: &mut Ui,
    cx: &IssueCx<'_>,
    issue: &Issue,
    extra: Option<&IssueExtra>,
    question: &mut String,
) -> Vec<Press> {
    let mut pressed = Vec::new();
    head(ui, cx, issue);
    let extra = extra.filter(|e| e.id == issue.id);
    if extra.is_none() {
        // The app reads this issue's extras next frame: ask for it, so they appear unprompted.
        ui.ctx().request_repaint();
    }
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(20, 4))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            issue_actions::block(ui, cx, issue, extra, &mut pressed);
            issue_sections::sections(ui, cx, issue, extra, question, &mut pressed);
        });
    pressed
}

/// The head as the mock's `sreDetail` draws it: "Issue in <namespace> on <context>", the title,
/// then the chips with the first seen time and the findings on the same line.
fn head(ui: &mut Ui, cx: &IssueCx<'_>, issue: &Issue) {
    let p = &cx.theme.palette;
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(20, 14))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            crumbs(ui, cx, issue);
            let size = if cx.expanded { 17.0 } else { 15.0 };
            ui.add(
                egui::Label::new(
                    RichText::new(&issue.title)
                        .font(theme::semibold_font(size))
                        .color(p.ink),
                )
                .wrap(),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                severity_chip(p, issue.severity)
                    .show(ui, &format!("{} severity", issue.severity.label()));
                let group = Group::of(issue);
                let chip = verdict_chip(p, group).show(ui, group.label());
                if let Some(reason) = not_triaged_reason(issue)
                    && group == Group::NotTriaged
                {
                    chip.on_hover_text(reason);
                }
                if issue.is_new() && cx.run != SreRun::Off {
                    Chip::new_mark(ui, p);
                }
                if let Some(sent) = &issue.sent {
                    let (tone, words) = issue_words::sent_chip(sent);
                    Chip::of_tone(p, tone).show(ui, words);
                }
                ui.label(RichText::new(facts(cx, issue)).size(12.0).color(p.ink_3));
            });
        });
}

/// "Issue in payments on ■ staging-eu", or "Issue, cluster-scoped, on ■ staging-eu".
fn crumbs(ui: &mut Ui, cx: &IssueCx<'_>, issue: &Issue) {
    let p = &cx.theme.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let small = |t: &str| RichText::new(t).size(12.0).color(p.ink_3);
        let bold = |t: &str| {
            RichText::new(t)
                .font(theme::medium_font(12.0))
                .color(p.ink_2)
        };
        match issue.namespace.as_deref() {
            Some(ns) => {
                ui.label(small("Issue in"));
                ui.label(bold(ns));
            }
            None => {
                ui.label(small("Issue, cluster-scoped,"));
            }
        }
        ui.label(small("on"));
        let (swatch, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
        ui.painter().rect_filled(swatch, 3, cx.context.color);
        ui.label(bold(&cx.context.words()));
    });
}

/// "First seen 13:14:08, 52m ago · 3 findings from the same owner: Deployment payments-gateway".
fn facts(cx: &IssueCx<'_>, issue: &Issue) -> String {
    let grouped = if issue.findings.len() > 1 {
        format!(" {}: {}", issue.kind.why(), issue.subject)
    } else {
        String::new()
    };
    format!(
        "First seen {}, {} ago \u{b7} {}{grouped}",
        format_hms(issue.first_seen, cx.zone),
        age_words(issue, cx.now),
        findings_words(issue.findings.len())
    )
}
