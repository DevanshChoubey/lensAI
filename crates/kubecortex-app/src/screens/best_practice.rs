//! The Best practice screen (`SCREENS.checks` in `design/mock/index.html`, Wave 39, feature 9):
//! ten checks over the pod templates of `Deployments`, `StatefulSets` and `DaemonSets`. Read only; a
//! skip is kept in the app's settings (`[check_skips]`), never written to the cluster. Every
//! count is a number of rows in [`kubecortex_core::CheckReport`], the same report the workload
//! panes take their section from.

use super::Feeds;
use super::checks_ui::{LineTone, line, note, panel};
use super::pill::PillTone;
use crate::shell::ContentCtx;
use crate::theme;
use egui::{Button, RichText, ScrollArea, Ui, WidgetInfo, WidgetType};
use kubecortex_api::{Ticket, TicketPoll};
use kubecortex_core::{
    CheckInputs, CheckReport, CheckSkips, CheckStatus, ContextId, QueryResult, ReadScope,
    WorkloadId, sanitize_log_text,
};
use std::fmt::Write as _;
use std::time::{Duration, SystemTime};

const READ_AGAIN: Duration = Duration::from_secs(60);

/// What the screen remembers between frames.
#[derive(Default)]
pub(crate) struct State {
    context: Option<ContextId>,
    read: Option<QueryResult<CheckInputs>>,
    ticket: Option<Ticket<QueryResult<CheckInputs>>>,
    asked: Option<SystemTime>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").finish_non_exhaustive()
    }
}

impl State {
    /// Starts the read when there is none or it is old, and takes an answer that arrived.
    fn refresh(&mut self, api: &kubecortex_api::Api, context: &ContextId, now: SystemTime) {
        if self.context.as_ref() != Some(context) {
            *self = Self::default();
            self.context = Some(context.clone());
        }
        if let Some(ticket) = &mut self.ticket {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(read) => {
                    self.read = Some(read);
                    self.ticket = None;
                }
                TicketPoll::Lost => self.ticket = None,
            }
        }
        let stale = self
            .asked
            .is_none_or(|at| now.duration_since(at).is_ok_and(|age| age >= READ_AGAIN));
        if self.ticket.is_none() && stale {
            self.ticket = Some(api.best_practice_reads(context, &ReadScope::All));
            self.asked = Some(now);
        }
    }
}

type Shared = std::sync::Arc<std::sync::Mutex<State>>;

/// A workload pane's Best practice section: the rows the screen counts, for one workload. One
/// read is shared by every pane (and kept while a pane is open).
pub(crate) fn section(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    api: &kubecortex_api::Api,
    of: &WorkloadId,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let Some(context) = ctx.view.current.cloned() else {
        return;
    };
    let shared: Shared = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Shared>(egui::Id::new("best-practice-pane"))
            .clone()
    });
    let mut state = shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.refresh(api, &context, ctx.view.now);
    if state.ticket.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    ui.label(
        RichText::new("Best practice")
            .font(theme::semibold_font(13.0))
            .color(p.ink),
    );
    ui.add_space(4.0);
    let inputs = match &state.read {
        None => {
            ui.label(RichText::new("Reading the checks\u{2026}").color(p.ink_3));
            return;
        }
        Some(QueryResult::Value(s)) => &s.value,
        Some(QueryResult::Unsupported { reason }) => {
            ui.label(
                RichText::new(format!(
                    "Not checked: {}.",
                    sanitize_log_text(reason.clone())
                ))
                .color(p.ink_3),
            );
            return;
        }
        Some(QueryResult::Error(e)) => {
            ui.label(
                RichText::new(format!(
                    "Not checked: {}.",
                    sanitize_log_text(e.to_string())
                ))
                .color(p.ink_3),
            );
            return;
        }
    };
    let skips = skips_of(api, &context.to_string());
    let report = api.best_practice(inputs, &skips);
    let mine = report.for_workload(of);
    for (check, detail) in &mine.failing {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "{}: {}",
                    check.title(),
                    sanitize_log_text(detail.clone())
                ))
                .color(p.bad),
            )
            .wrap(),
        );
    }
    for (check, why) in &mine.unsupported {
        ui.label(
            RichText::new(format!(
                "{}: not checked ({})",
                check.title(),
                sanitize_log_text(why.clone())
            ))
            .color(p.ink_3),
        );
    }
    let mut tail = format!("{} pass", mine.passing);
    if !mine.skipped.is_empty() {
        let _written = write!(tail, ", {} skipped by you", mine.skipped.len());
    }
    ui.label(RichText::new(tail).color(p.ink_3));
}

/// A copy keeps what was read and drops the request in flight.
impl Clone for State {
    fn clone(&self) -> Self {
        Self {
            context: self.context.clone(),
            read: self.read.clone(),
            ticket: None,
            asked: None,
        }
    }
}

/// The skips kept for `context`.
pub(crate) fn skips_of(api: &kubecortex_api::Api, context: &str) -> CheckSkips {
    let settings = api.settings_store().settings();
    CheckSkips::from_keys(
        settings
            .check_skips
            .get(context)
            .map_or(&[][..], Vec::as_slice),
    )
}

/// Keeps `skips` for `context`. A settings file that cannot be written only means the skip is
/// not kept, and the screen reads the file again next frame, so it shows what is kept.
fn keep(api: &kubecortex_api::Api, context: &str, skips: &CheckSkips) {
    let keys = skips.to_keys();
    drop(api.settings_store().update(|s| {
        if keys.is_empty() {
            s.check_skips.remove(context);
        } else {
            s.check_skips.insert(context.to_owned(), keys);
        }
    }));
}

/// Draws the Best practice body.
#[expect(
    clippy::too_many_lines,
    reason = "one screen: the read, the summary and a panel per check"
)]
pub(crate) fn show(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut State, feeds: &Feeds<'_>) {
    let theme = ctx.theme;
    let p = theme.palette;
    let now = ctx.view.now;
    let Some(context) = ctx.view.current.cloned() else {
        return;
    };
    state.refresh(feeds.api, &context, now);
    if state.ticket.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    ui.label(
        RichText::new(
            "Ten checks over the pod templates of Deployments, StatefulSets and DaemonSets. Read \
             only: a skip is kept in KubeCortex AI's settings and nothing is written to the cluster.",
        )
        .color(p.ink_3),
    );
    ui.add_space(8.0);
    let inputs = match &state.read {
        None => {
            ui.label(RichText::new("Reading the workloads\u{2026}").color(p.ink_2));
            return;
        }
        Some(QueryResult::Value(s)) => &s.value,
        Some(QueryResult::Unsupported { reason }) => {
            line(
                ui,
                &theme,
                LineTone::Warn,
                egui_phosphor::regular::WARNING,
                &format!(
                    "Best practice is not available here: {}.",
                    sanitize_log_text(reason.clone())
                ),
            );
            return;
        }
        Some(QueryResult::Error(e)) => {
            line(
                ui,
                &theme,
                LineTone::Warn,
                egui_phosphor::regular::WARNING,
                &format!(
                    "The workloads could not be read: {}.",
                    sanitize_log_text(e.to_string())
                ),
            );
            return;
        }
    };
    let name = context.to_string();
    let skips = skips_of(feeds.api, &name);
    let report = feeds.api.best_practice(inputs, &skips);
    let mut change: Option<CheckSkips> = None;
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            summary(ui, &theme, &report);
            for row in &report.rows {
                let chip = match &row.status {
                    CheckStatus::Unsupported(_) => (PillTone::Warn, "Unsupported".to_owned()),
                    CheckStatus::Ran if row.failing.is_empty() => {
                        (PillTone::Ok, "All pass".to_owned())
                    }
                    CheckStatus::Ran => (PillTone::Bad, format!("{} to look at", row.failing.len())),
                };
                let title = format!("{}: {}", row.check.group().label(), row.check.title());
                panel(
                    ui,
                    &theme,
                    (egui_phosphor::regular::LIST_CHECKS, &title),
                    Some((chip.0, &chip.1)),
                    |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(row.check.why()).color(p.ink_3)).wrap(),
                        );
                        if let CheckStatus::Unsupported(why) = &row.status {
                            ui.label(
                                RichText::new(format!("Not checked: {}.", sanitize_log_text(why.clone())))
                                    .color(p.ink_2),
                            );
                            return;
                        }
                        for f in &row.failing {
                            if let Some(next) = workload_line(ui, &theme, (row.check, &f.workload), &f.detail, false, &skips) {
                                change = Some(next);
                            }
                        }
                        for f in &row.skipped {
                            if let Some(next) = workload_line(ui, &theme, (row.check, &f.workload), &f.detail, true, &skips) {
                                change = Some(next);
                            }
                        }
                        if row.failing.is_empty() && row.skipped.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "{} of {} workloads pass; {} not applicable.",
                                    row.passing.len(),
                                    report.workloads,
                                    row.not_applicable.len()
                                ))
                                .color(p.ink_2),
                            );
                        }
                    },
                );
            }
            note(
                ui,
                &theme,
                "Checks follow the Kubernetes documentation (probes, resources, Pod Security Standards). They look at what the spec says, not at what runs.",
            );
        });
    if let Some(next) = change {
        keep(feeds.api, &name, &next);
    }
}

fn summary(ui: &mut Ui, theme: &theme::Theme, report: &CheckReport) {
    let look = report.checks_to_look_at();
    let skipped = report.applied_skips().len();
    let mut text = format!(
        "{} {} checked. {look} of {} checks have something to look at.",
        report.workloads,
        if report.workloads == 1 {
            "workload"
        } else {
            "workloads"
        },
        report.rows.len(),
    );
    if skipped > 0 {
        let _written = write!(text, " {skipped} skipped by you.");
    }
    let (tone, icon) = if look == 0 {
        (LineTone::Ok, egui_phosphor::regular::CHECK_CIRCLE)
    } else {
        (LineTone::Warn, egui_phosphor::regular::LIST_CHECKS)
    };
    line(ui, theme, tone, icon, &text);
}

/// One workload under a check, with Skip here or Undo skip. Returns the skips as they would be
/// after a click.
fn workload_line(
    ui: &mut Ui,
    theme: &theme::Theme,
    (check, w): (kubecortex_core::CheckId, &WorkloadId),
    detail: &str,
    skipped: bool,
    skips: &CheckSkips,
) -> Option<CheckSkips> {
    let p = theme.palette;
    let mut out = None;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} {}/{}", w.kind.name(), w.namespace, w.name))
                .font(theme::semibold_font(13.0))
                .color(if skipped { p.ink_3 } else { p.ink }),
        );
        if !detail.is_empty() {
            ui.label(RichText::new(sanitize_log_text(detail.to_owned())).color(p.ink_3));
        }
        let (label, hint) = if skipped {
            ("Undo skip", "Counts this workload for this check again")
        } else {
            ("Skip here", "Stop counting this workload for this check. Kept in KubeCortex AI's settings, nothing is written to the cluster")
        };
        let name = format!("{label} {} {}", check.title(), w.name);
        let response = ui.add(Button::new(label)).on_hover_text(hint);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name.clone()));
        if response.clicked() {
            let mut next = skips.clone();
            if skipped {
                next.0.remove(&(check, w.clone()));
            } else {
                next.0.insert((check, w.clone()));
            }
            out = Some(next);
        }
    });
    out
}
