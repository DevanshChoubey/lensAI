//! The Hooks tab of the release panel (`ghook` in `design/mock/index.html`, Wave 39, feature 10):
//! each hook of the revision with the events it runs on, its weight and delete policy, and how
//! its last run ended, as Helm recorded them in the release document. Read only. The failing hook
//! is named in the line above the table; a read that did not answer is one compact line.

use crate::screens::checks_ui::{LineTone, line, note};
use crate::screens::pill::{PillTone, pill};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{Grid, RichText, ScrollArea, Ui};
use kubecortex_api::{Api, Ticket, TicketPoll};
use kubecortex_core::{HookPhase, QueryResult, ReleaseHooks, ReleaseRef, sanitize_log_text};
use std::time::Duration;

/// What the tab holds for the open release revision. A new release or revision starts it again.
#[derive(Default)]
pub(super) struct HooksTab {
    of: Option<(ReleaseRef, i64)>,
    ticket: Option<Ticket<QueryResult<ReleaseHooks>>>,
    read: Option<Result<QueryResult<ReleaseHooks>, ()>>,
}

impl std::fmt::Debug for HooksTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HooksTab")
            .field("of", &self.of)
            .finish_non_exhaustive()
    }
}

/// A copy asks again: tickets are not shared.
impl Clone for HooksTab {
    fn clone(&self) -> Self {
        Self::default()
    }
}

fn tone(phase: &HookPhase) -> PillTone {
    match phase {
        HookPhase::Succeeded => PillTone::Ok,
        HookPhase::Running => PillTone::Warn,
        HookPhase::Failed => PillTone::Bad,
        HookPhase::NotRun | HookPhase::Unknown | HookPhase::Unrecognized(_) => PillTone::Idle,
    }
}

impl HooksTab {
    /// Starts and polls the read for this release revision. Called every frame the panel shows,
    /// so the tab's badge is known before the tab is opened.
    pub(super) fn poll(
        &mut self,
        api: &Api,
        release: &ReleaseRef,
        revision: i64,
        ctx: &egui::Context,
    ) {
        let key = (release.clone(), revision);
        if self.of.as_ref() != Some(&key) {
            *self = Self::default();
            self.of = Some(key);
            self.ticket = Some(api.release_hooks(release, revision));
        }
        if let Some(t) = &mut self.ticket {
            match t.poll() {
                TicketPoll::Pending => ctx.request_repaint_after(Duration::from_millis(100)),
                TicketPoll::Ready(r) => {
                    self.read = Some(Ok(r));
                    self.ticket = None;
                }
                TicketPoll::Lost => {
                    self.read = Some(Err(()));
                    self.ticket = None;
                }
            }
        }
    }

    /// How many hooks failed, once the hooks were read.
    pub(super) fn failed(&self) -> Option<usize> {
        match &self.read {
            Some(Ok(QueryResult::Value(s))) => Some(s.value.failed().len()),
            Some(Ok(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | Err(())) | None => {
                None
            }
        }
    }

    /// Draws the tab body.
    #[expect(clippy::too_many_lines, reason = "one table and its lines")]
    pub(super) fn show(&self, ui: &mut Ui, theme: &Theme, zone: ClockZone) {
        let p = theme.palette;
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                let hooks = match &self.read {
                    None => {
                        ui.label(RichText::new("Reading the hooks from Helm storage\u{2026}").color(p.ink_3));
                        return;
                    }
                    Some(Err(())) => {
                        line(ui, theme, LineTone::Warn, egui_phosphor::regular::WARNING, "The hooks read stopped before it answered. Open the tab again to ask again.");
                        return;
                    }
                    Some(Ok(QueryResult::Unsupported { reason })) => {
                        line(ui, theme, LineTone::Warn, egui_phosphor::regular::WARNING, &format!("Hooks are not available: {}.", sanitize_log_text(reason.clone())));
                        return;
                    }
                    Some(Ok(QueryResult::Error(e))) => {
                        line(ui, theme, LineTone::Warn, egui_phosphor::regular::WARNING, &format!("The hooks could not be read: {}. Nothing is shown from before.", sanitize_log_text(e.message.clone())));
                        return;
                    }
                    Some(Ok(QueryResult::Value(s))) => &s.value,
                };
                if hooks.hooks.is_empty() {
                    ui.label(RichText::new(format!("Revision {} has no hooks.", hooks.revision)).color(p.ink_2));
                    return;
                }
                let failed = hooks.failed();
                let running: Vec<_> = hooks.hooks.iter().filter(|h| h.phase == HookPhase::Running).collect();
                if let Some(first) = failed.first() {
                    let more = if failed.len() > 1 {
                        format!(" and {} more", failed.len() - 1)
                    } else {
                        String::new()
                    };
                    line(ui, theme, LineTone::Bad, egui_phosphor::regular::X_CIRCLE, &format!("Hook {} ({}) failed{more}. Helm stops the release at a failed hook.", sanitize_log_text(first.name.clone()), first.kind));
                } else if let Some(first) = running.first() {
                    line(ui, theme, LineTone::Warn, egui_phosphor::regular::CIRCLE_NOTCH, &format!("Hook {} ({}) is running.", sanitize_log_text(first.name.clone()), first.kind));
                } else {
                    line(ui, theme, LineTone::Info, egui_phosphor::regular::INFO, &format!("{} {} for revision {}.", hooks.hooks.len(), if hooks.hooks.len() == 1 { "hook" } else { "hooks" }, hooks.revision));
                }
                ScrollArea::horizontal().show(ui, |ui| {
                    Grid::new("helm-hooks").num_columns(6).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
                        for h in ["Hook", "Runs", "Weight", "Delete policy", "Last run", "Result"] {
                            ui.label(RichText::new(h).font(theme::semibold_font(12.0)).color(p.ink_3));
                        }
                        ui.end_row();
                        let mut first_failed: Option<String> = None;
                        for h in &hooks.hooks {
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(RichText::new(sanitize_log_text(h.name.clone())).font(theme::semibold_font(13.0)).color(p.ink)).extend());
                                ui.label(RichText::new(&h.kind).size(11.0).color(p.ink_3));
                            });
                            ui.label(RichText::new(h.events.join(", ")).color(p.ink_2));
                            ui.label(RichText::new(h.weight.to_string()).color(p.ink_2));
                            let policy = if h.delete_policies.is_empty() {
                                "Helm default".to_owned()
                            } else {
                                h.delete_policies.join(", ")
                            };
                            ui.label(RichText::new(policy).color(p.ink_2));
                            // A hook with no recorded run has no start time to show.
                            let last = match (h.started_at, h.completed_at) {
                                _ if h.phase == HookPhase::NotRun => "never".to_owned(),
                                (_, Some(done)) => format!("finished {}", format_hms(done, zone)),
                                (Some(start), None) => format!("started {}", format_hms(start, zone)),
                                (None, None) => "no run recorded".to_owned(),
                            };
                            ui.label(RichText::new(last).color(p.ink_2));
                            ui.horizontal(|ui| {
                                pill(ui, &p, tone(&h.phase), h.phase.label());
                                if h.phase == HookPhase::NotRun
                                    && let Some(first) = &first_failed
                                {
                                    ui.label(
                                        RichText::new(format!("{first} failed first"))
                                            .color(p.ink_3),
                                    );
                                }
                            });
                            if h.phase == HookPhase::Failed && first_failed.is_none() {
                                first_failed = Some(sanitize_log_text(h.name.clone()));
                            }
                            ui.end_row();
                        }
                    });
                });
                note(ui, theme, "As Helm recorded them in the release document. The hook objects themselves and their logs are not read here. A hook with no delete policy uses Helm's default.");
            });
    }
}
