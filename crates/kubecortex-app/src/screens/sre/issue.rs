//! One issue in the right pane or as the whole page (Wave 34): in slice A its head only (title,
//! context and namespace, severity, verdict, "new", first seen, the findings and what groups
//! them). The Summary, Why it matters, Evidence and the actions follow in [`issue_body`] (slice B).
//!
//! provenance: derived: `design/mock/index.html` `sreDetail` head and `design/mock/NOTES.md` "SRE
//! agent (2026-12-09)", Issue row of the nav table.

use super::draw::{Chip, severity_chip, verdict_chip};
use super::model::{Group, not_triaged_reason};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{Color32, RichText, Ui, Vec2};
use kubecortex_api::SreRun;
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

/// Draws one issue for the pane or the page: its head (slice A). The sections and actions under
/// it come with slice B.
pub(crate) fn issue_body(ui: &mut Ui, cx: &IssueCx<'_>, issue: &Issue) {
    head(ui, cx, issue);
}

fn head(ui: &mut Ui, cx: &IssueCx<'_>, issue: &Issue) {
    let p = &cx.theme.palette;
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(20, 14))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (swatch, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                ui.painter().rect_filled(swatch, 3, cx.context.color);
                let size = if cx.expanded { 17.0 } else { 15.0 };
                ui.add(
                    egui::Label::new(
                        RichText::new(&issue.title)
                            .font(theme::semibold_font(size))
                            .color(p.ink),
                    )
                    .wrap(),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                severity_chip(p, issue.severity).show(ui, issue.severity.label());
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
            });
            facts(ui, cx, issue);
        });
}

fn facts(ui: &mut Ui, cx: &IssueCx<'_>, issue: &Issue) {
    let p = &cx.theme.palette;
    let mut rows = vec![
        ("Context", cx.context.words()),
        ("Namespace", namespace_words(issue).to_owned()),
        (
            "First seen",
            format!(
                "{} ({} ago)",
                format_hms(issue.first_seen, cx.zone),
                age_words(issue, cx.now)
            ),
        ),
        ("Findings", findings_words(issue.findings.len())),
    ];
    if issue.findings.len() > 1 {
        rows.push((
            "Grouped",
            format!("{}: {}", issue.kind.why(), issue.subject),
        ));
    }
    egui::Grid::new(("sre-issue-facts", issue.id.as_str()))
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for (key, value) in rows {
                ui.label(RichText::new(key).size(12.0).color(p.ink_3));
                ui.label(RichText::new(value).color(p.ink));
                ui.end_row();
            }
        });
}
