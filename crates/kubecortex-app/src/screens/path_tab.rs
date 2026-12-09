//! The Path tab of a Service or Ingress pane (Wave 38, `gpath`, `gpsrc`, `gprobe` in the mock): hop
//! by hop from the rule, address or route down to ready pods, the first broken hop named, and the
//! live checks that run only when a button is pressed. Everything drawn is in the
//! [`kubecortex_core::PathReport`] and [`kubecortex_core::LiveReport`] that `kubecortex-api` built
//! (rule C5). Opening the tab reads objects and sends nothing; a failed read is one compact line.

use crate::screens::pill::{PillTone, pill};
use crate::screens::settings::widgets;
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{RichText, Ui};
use kubecortex_api::{Api, LiveTarget, Ticket, TicketPoll};
use kubecortex_core::{
    HopState, LiveOutcome, LiveRefusal, LiveReport, LiveState, LiveVia, ObjectRef, PathHop,
    PathReport, PathVerdict, QueryResult, ResourceKind, sanitize_log_text,
};
use std::time::Duration;

enum Read {
    Pending(Ticket<QueryResult<PathReport>>),
    Done(Box<QueryResult<PathReport>>),
    Lost,
}

enum Live {
    Pending(LiveVia, Ticket<LiveReport>),
    Done(Box<LiveReport>),
    Lost(LiveVia),
}

/// The tab's state for the open object. A new object starts it again.
#[derive(Default)]
pub(crate) struct PathTab {
    target: Option<ObjectRef>,
    source: Option<String>,
    read: Option<Read>,
    live: Option<Live>,
}

impl std::fmt::Debug for PathTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PathTab")
            .field("target", &self.target)
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

/// A copy asks again: tickets are not shared.
impl Clone for PathTab {
    fn clone(&self) -> Self {
        Self::default()
    }
}

fn tone(state: HopState) -> PillTone {
    match state {
        HopState::Passes => PillTone::Ok,
        HopState::Degraded => PillTone::Warn,
        HopState::Broken => PillTone::Bad,
        HopState::NotChecked | HopState::Unknown => PillTone::Idle,
    }
}

fn live_tone(state: LiveState) -> PillTone {
    match state {
        LiveState::Passed => PillTone::Ok,
        LiveState::Failed => PillTone::Bad,
        LiveState::NotRun | LiveState::Unknown => PillTone::Idle,
    }
}

/// `text` as a sentence: one closing full stop.
fn sentence(text: &str) -> String {
    let t = sanitize_log_text(text.to_owned());
    if t.ends_with('.') { t } else { format!("{t}.") }
}

fn muted(ui: &mut Ui, theme: &Theme, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).color(theme.palette.ink_3));
}

impl PathTab {
    fn restart(&mut self, of: &ObjectRef) {
        *self = Self {
            target: Some(of.clone()),
            ..Self::default()
        };
    }

    fn poll(&mut self) {
        if let Some(Read::Pending(t)) = &mut self.read {
            match t.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(r) => self.read = Some(Read::Done(Box::new(r))),
                TicketPoll::Lost => self.read = Some(Read::Lost),
            }
        }
        if let Some(Live::Pending(via, t)) = &mut self.live {
            let via = *via;
            match t.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(r) => self.live = Some(Live::Done(Box::new(r))),
                TicketPoll::Lost => self.live = Some(Live::Lost(via)),
            }
        }
    }

    /// Draws the tab for `of`.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        (theme, zone): (&Theme, ClockZone),
        api: &Api,
        of: &ObjectRef,
    ) {
        if self.target.as_ref() != Some(of) {
            self.restart(of);
        }
        if self.read.is_none() {
            self.read = Some(Read::Pending(api.path(of, self.source.clone())));
        }
        self.poll();
        if matches!(self.read, Some(Read::Pending(_)))
            || matches!(self.live, Some(Live::Pending(..)))
        {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let mut reread = false;
        let mut picked: Option<String> = None;
        let mut call = None;
        match &self.read {
            Some(Read::Done(done)) => match &**done {
                QueryResult::Value(found) => {
                    let report = &found.value;
                    call = Some(report.call.clone());
                    picked = hops_section(ui, theme, zone, report, &mut reread);
                }
                QueryResult::Unsupported { reason } => {
                    muted(
                        ui,
                        theme,
                        format!("Path: {}", sanitize_log_text(reason.clone())),
                    );
                }
                QueryResult::Error(e) => {
                    muted(
                        ui,
                        theme,
                        format!(
                            "The path could not be read: {}",
                            sanitize_log_text(e.message.clone())
                        ),
                    );
                }
            },
            Some(Read::Lost) => muted(
                ui,
                theme,
                "The read of the path stopped before it answered.",
            ),
            Some(Read::Pending(_)) | None => {
                muted(ui, theme, "Reading the objects on this path\u{2026}");
            }
        }
        if let Some(call) = call {
            ui.add_space(12.0);
            if let Some((via, target)) = self.live_section(ui, (theme, zone), of, &call) {
                self.live = Some(Live::Pending(via, api.live_check(of, via, target)));
            }
        }
        if let Some(source) = picked {
            self.source = Some(source);
            self.read = None;
        } else if reread {
            self.read = None;
        }
    }

    fn live_section(
        &self,
        ui: &mut Ui,
        (theme, zone): (&Theme, ClockZone),
        of: &ObjectRef,
        call: &kubecortex_core::PathCall,
    ) -> Option<(LiveVia, LiveTarget)> {
        let p = theme.palette;
        let mut run = None;
        ui.label(
            RichText::new("Live checks")
                .font(theme::semibold_font(13.0))
                .color(p.ink_2),
        );
        let this_computer = match &call.host {
            Some(host) => format!(
                "From this computer: DNS, TCP, TLS and an HTTP GET to https://{host}/, over your own \
                 network. "
            ),
            None => String::new(),
        };
        let through = match &call.proxy {
            Some((service, _)) => format!(
                "Through the proxy: an HTTP GET to Service {service} with services/proxy, from inside \
                 the cluster. "
            ),
            None => String::new(),
        };
        muted(
            ui,
            theme,
            format!(
                "Nothing is sent until you press a button. {this_computer}{through}No pod is created."
            ),
        );
        ui.horizontal_wrapped(|ui| {
            if let Some(host) = &call.host
                && ui.button("Run from this computer").clicked()
            {
                run = Some((LiveVia::ThisComputer, LiveTarget::Host(host.clone())));
            }
            if let Some((service, port)) = &call.proxy
                && ui.button("Run through the API server proxy").clicked()
            {
                let svc = ObjectRef {
                    context: of.context.clone(),
                    namespace: of.namespace.clone(),
                    kind: ResourceKind::Service,
                    name: service.clone(),
                };
                run = Some((LiveVia::ApiProxy, LiveTarget::Service(svc, port.clone())));
            }
        });
        if call.host.is_none() && of.kind == ResourceKind::Ingress {
            muted(
                ui,
                theme,
                "This Ingress has no host, so there is nothing to call from this computer.",
            );
        }
        if call.proxy.is_none() {
            muted(
                ui,
                theme,
                "There is no Service with pods to call through the proxy.",
            );
        }
        match &self.live {
            None => muted(ui, theme, "Not run yet."),
            Some(Live::Pending(..)) => muted(ui, theme, "Running\u{2026}"),
            Some(Live::Lost(via)) => muted(
                ui,
                theme,
                match via {
                    LiveVia::ThisComputer => {
                        "The check from this computer stopped before it answered."
                    }
                    LiveVia::ApiProxy => "The check through the proxy stopped before it answered.",
                },
            ),
            Some(Live::Done(report)) => {
                live_result(ui, (theme, zone), report, of.namespace.as_deref());
            }
        }
        run
    }
}

/// The verdict, the hop list and the footer; returns a newly chosen source (`Some(None)` clears).
fn hops_section(
    ui: &mut Ui,
    theme: &Theme,
    zone: ClockZone,
    report: &PathReport,
    reread: &mut bool,
) -> Option<String> {
    let mut picked = None;
    if !report.sources.is_empty() {
        let labels: Vec<String> = report
            .sources
            .iter()
            .map(|s| sanitize_log_text(s.label.clone()))
            .collect();
        let chosen = report.source.as_ref().map(|c| &c.key);
        let items: Vec<widgets::Item<'_>> = report
            .sources
            .iter()
            .zip(&labels)
            .map(|(s, label)| widgets::Item {
                label,
                pressed: chosen == Some(&s.key),
                off: None,
            })
            .collect();
        if let Some(i) = widgets::seg_items(ui, theme, &items, None)
            && let Some(s) = report.sources.get(i)
            && chosen != Some(&s.key)
        {
            picked = Some(s.key.clone());
        }
        ui.add_space(8.0);
    }
    verdict_line(ui, theme, report);
    ui.add_space(6.0);
    let count = report.hops.len();
    for (i, hop) in report.hops.iter().enumerate() {
        hop_row(ui, theme, i, hop, i + 1 == count);
    }
    if !report.partial.is_empty() {
        muted(
            ui,
            theme,
            format!(
                "Partly read: {}",
                sanitize_log_text(report.partial.join("; "))
            ),
        );
    }
    ui.horizontal(|ui| {
        muted(
            ui,
            theme,
            format!(
                "Worked out from the objects, read at {}. No traffic was sent.",
                format_hms(report.read_at, zone)
            ),
        );
        if ui.link("Read again").clicked() {
            *reread = true;
        }
    });
    picked
}

fn verdict_line(ui: &mut Ui, theme: &Theme, report: &PathReport) {
    let p = theme.palette;
    let rest_of = |i: usize| {
        report
            .hops
            .get(i)
            .map_or_else(String::new, |h| format!(" {}", sentence(&h.text)))
    };
    let (ink, icon, lead, rest) = match report.verdict() {
        PathVerdict::BrokenAt(i) => {
            let title = report
                .hops
                .get(i)
                .map_or_else(String::new, |h| h.title.to_lowercase());
            (
                p.bad,
                egui_phosphor::regular::X_CIRCLE,
                format!("Broken at hop {}: {title}.", i + 1),
                rest_of(i),
            )
        }
        PathVerdict::UnknownAt(i) => (
            p.warn,
            egui_phosphor::regular::QUESTION,
            "Not known whether traffic gets through".to_owned(),
            format!(": hop {} could not be worked out.", i + 1),
        ),
        PathVerdict::DegradedAt(i) => (
            p.warn,
            egui_phosphor::regular::WARNING,
            format!("Reaches ready pods, degraded at hop {}.", i + 1),
            rest_of(i),
        ),
        PathVerdict::Reaches => (
            p.ok,
            egui_phosphor::regular::CHECK_CIRCLE,
            "Reaches ready pods.".to_owned(),
            " Every hop passes.".to_owned(),
        ),
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &lead,
        0.0,
        egui::TextFormat::simple(theme::semibold_font(13.0), p.ink),
    );
    job.append(
        &rest,
        0.0,
        egui::TextFormat::simple(egui::FontId::proportional(13.0), p.ink_2),
    );
    ui.horizontal_top(|ui| {
        ui.label(RichText::new(icon).size(16.0).color(ink));
        ui.add(egui::Label::new(job).wrap());
    });
}

/// The hop's number in a circle tinted by its state.
fn number_badge(ui: &mut Ui, theme: &Theme, number: usize, state: HopState) -> egui::Rect {
    let (ink, soft) = tone(state).colors(&theme.palette);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 11.0, soft);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        number.to_string(),
        theme::semibold_font(12.0),
        ink,
    );
    rect
}

/// The width of a hop's text in a row `avail` wide: room is left for the chip on the right.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn text_width(avail: f32) -> f32 {
    (avail - 150.0).max(120.0)
}

fn hop_row(ui: &mut Ui, theme: &Theme, index: usize, hop: &PathHop, last: bool) {
    let p = theme.palette;
    let mut badge = egui::Rect::NOTHING;
    let row = ui.horizontal_top(|ui| {
        badge = number_badge(ui, theme, index + 1, hop.state);
        ui.vertical(|ui| {
            ui.set_max_width(text_width(ui.available_width()));
            ui.label(
                RichText::new(sanitize_log_text(hop.title.clone()))
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            );
            let text = if hop.state == HopState::NotChecked && hop.text.is_empty() {
                "Not checked: an earlier hop is broken.".to_owned()
            } else {
                sentence(&hop.text)
            };
            ui.add(egui::Label::new(RichText::new(text).color(p.ink_2)).wrap());
            if let Some(note) = &hop.note
                && hop.state != HopState::NotChecked
            {
                ui.add(egui::Label::new(RichText::new(note).color(p.ink_3)).wrap());
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
            pill(ui, &p, tone(hop.state), hop.state.label());
        });
    });
    ui.add_space(8.0);
    if !last {
        connector(ui, theme, badge, row.response.rect);
    }
}

/// The thin line from one hop's number down to the next one's (the mock's `.ghop::after`).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn connector(ui: &Ui, theme: &Theme, badge: egui::Rect, row: egui::Rect) {
    let x = badge.center().x;
    let from = egui::pos2(x, badge.bottom() + 3.0);
    let to = egui::pos2(x, row.bottom() + 6.0);
    ui.painter()
        .line_segment([from, to], egui::Stroke::new(2.0, theme.palette.line));
}

const CHECK_W: f32 = 70.0;
const RESULT_W: f32 = 110.0;
const TOOK_W: f32 = 80.0;

/// The width of the Detail column in a table `avail` wide.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn detail_width(avail: f32) -> f32 {
    (avail - CHECK_W - RESULT_W - TOOK_W - 40.0).max(160.0)
}

/// A cell of fixed width, so the columns line up.
fn cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            add(ui);
        },
    );
}

fn live_result(
    ui: &mut Ui,
    (theme, zone): (&Theme, ClockZone),
    report: &LiveReport,
    ns: Option<&str>,
) {
    match &report.outcome {
        LiveOutcome::Refused(why) => refusal(ui, theme, why, ns.unwrap_or("this namespace")),
        LiveOutcome::Ran { rows } => {
            let (from, scope) = match report.via {
                LiveVia::ThisComputer => (
                    "from this computer",
                    "The answer is what your network sees, not what pods inside the cluster see.",
                ),
                LiveVia::ApiProxy => (
                    "through the API server proxy",
                    "The answer is what the API server sees from inside the cluster.",
                ),
            };
            muted(
                ui,
                theme,
                format!("Ran {from} at {}. {scope}", format_hms(report.at, zone)),
            );
            rows_table(ui, theme, rows);
        }
    }
}

/// One compact line for a check that could not run, and the reason under it.
fn refusal(ui: &mut Ui, theme: &Theme, why: &LiveRefusal, ns: &str) {
    let (line, detail) = match why {
        LiveRefusal::Offline => (
            "Offline is on: nothing is sent from this computer.".to_owned(),
            None,
        ),
        LiveRefusal::ProxyForbidden { detail } => (
            "Can't run through the proxy: no permission.".to_owned(),
            Some(format!(
                "Your account may not use services/proxy in {ns} (the API server answered 403): {detail}"
            )),
        ),
        LiveRefusal::ProxyUnavailable { detail } => (
            "Can't run through the proxy.".to_owned(),
            Some(detail.clone()),
        ),
        LiveRefusal::NothingToCall { reason } => (reason.clone(), None),
    };
    ui.label(
        RichText::new(sanitize_log_text(line))
            .font(theme::semibold_font(13.0))
            .color(theme.palette.warn),
    );
    if let Some(d) = detail {
        muted(ui, theme, sanitize_log_text(d));
    }
}

/// The result table: Check, Result, Detail, Took.
fn rows_table(ui: &mut Ui, theme: &Theme, rows: &[kubecortex_core::LiveRow]) {
    let p = theme.palette;
    let detail_w = detail_width(ui.available_width());
    let head = |ui: &mut Ui, w: f32, text: &str| {
        cell(ui, w, |ui| {
            ui.label(
                RichText::new(text)
                    .font(theme::semibold_font(12.0))
                    .color(p.ink_3),
            );
        });
    };
    ui.horizontal(|ui| {
        head(ui, CHECK_W, "Check");
        head(ui, RESULT_W, "Result");
        head(ui, detail_w, "Detail");
        head(ui, TOOK_W, "Took");
    });
    ui.separator();
    for r in rows {
        ui.horizontal_top(|ui| {
            cell(ui, CHECK_W, |ui| {
                ui.label(r.check.label());
            });
            cell(ui, RESULT_W, |ui| {
                pill(ui, &p, live_tone(r.state), r.state.label());
            });
            cell(ui, detail_w, |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(sanitize_log_text(r.detail.clone())).color(p.ink_2),
                    )
                    .wrap(),
                );
            });
            cell(ui, TOOK_W, |ui| {
                ui.label(
                    r.took_millis
                        .map_or_else(|| "\u{2014}".to_owned(), |m| format!("{m} ms")),
                );
            });
        });
    }
}
