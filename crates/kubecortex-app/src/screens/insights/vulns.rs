//! The Vulnerabilities screen (`SCREENS.vulns`, Wave 40). Per image of a running container: the
//! Critical and High counts of its Trivy Operator report, the workloads running it and the
//! report's age. An image with no report says so (never 0), a stale report says so, and a
//! cluster without the CRD says "Not installed" in one line. A click opens the image in the
//! side pane, which reads the full report and lists the Critical and High CVEs with the fixed
//! version.

use super::{Kept, cell, muted, widths};
use crate::screens::checks_ui::{LineTone, line};
use crate::screens::pill::{PillTone, pill};
use crate::screens::{Feeds, Request, Target, side_pane};
use crate::shell::{ContentCtx, NavItem, format_hms};
use crate::theme::{self, Palette};
use egui::{Button, CornerRadius, Frame, Margin, RichText, ScrollArea, Ui, WidgetInfo, WidgetType};
use kubecortex_api::{Ticket, TicketPoll};
use kubecortex_core::{
    ContextId, Freshness, QueryResult, ReportDetail, ReportKey, VulnFinding, VulnImageRow,
    VulnOverview, VulnRead, VulnSeverity, WorkloadName, sanitize_log_text, vuln_age_words,
};
use std::time::{Duration, SystemTime};

/// What the screen remembers between frames.
#[derive(Default, Clone)]
pub(crate) struct State {
    context: Option<ContextId>,
    list: Kept<VulnRead>,
    pane: side_pane::Pane<String>,
    detail: Option<Detail>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").finish_non_exhaustive()
    }
}

/// The full report read for the open image.
struct Detail {
    key: ReportKey,
    read: Option<QueryResult<ReportDetail>>,
    ticket: Option<Ticket<QueryResult<ReportDetail>>>,
}

impl Clone for Detail {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            read: self.read.clone(),
            ticket: None,
        }
    }
}

impl State {
    fn refresh(&mut self, ui: &Ui, api: &kubecortex_api::Api, context: &ContextId) {
        if self.context.as_ref() != Some(context) {
            *self = Self::default();
            self.context = Some(context.clone());
        }
        let busy = self.list.poll();
        if self.list.wants_read(ui) {
            self.list.ticket = Some(api.vulnerability_reads(context));
        }
        let mut detail_busy = false;
        if let Some(d) = &mut self.detail
            && let Some(ticket) = &mut d.ticket
        {
            match ticket.poll() {
                TicketPoll::Pending => detail_busy = true,
                TicketPoll::Ready(read) => {
                    d.read = Some(read);
                    d.ticket = None;
                }
                TicketPoll::Lost => d.ticket = None,
            }
        }
        if busy || detail_busy {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }

    /// Starts reading the full report of `key` unless it is the one already read.
    fn open_report(&mut self, api: &kubecortex_api::Api, context: &ContextId, key: &ReportKey) {
        if self.detail.as_ref().is_some_and(|d| &d.key == key) {
            return;
        }
        self.detail = Some(Detail {
            key: key.clone(),
            read: None,
            ticket: Some(api.vulnerability_report(context, key.clone())),
        });
    }
}

/// The list screen to open for a workload kind (an open string from the cluster).
fn screen_of(kind: &str) -> Option<NavItem> {
    match kind {
        "Deployment" => Some(NavItem::Deployments),
        "StatefulSet" => Some(NavItem::StatefulSets),
        "DaemonSet" => Some(NavItem::DaemonSets),
        "CronJob" => Some(NavItem::CronJobs),
        "Job" => Some(NavItem::Jobs),
        "Pod" => Some(NavItem::Pods),
        _ => None,
    }
}

fn count_pill(ui: &mut Ui, p: &Palette, n: u64, tone: PillTone) {
    if n == 0 {
        ui.label(RichText::new("0").color(p.ink_3));
    } else {
        pill(ui, p, tone, &n.to_string());
    }
}

fn runs_in(w: &[WorkloadName]) -> String {
    w.iter()
        .map(|w| format!("{} {} ({})", w.kind, w.name, w.namespace))
        .collect::<Vec<_>>()
        .join(", ")
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn row(ui: &mut Ui, p: &Palette, r: &VulnImageRow, (w, selected): (&[f32], bool)) -> bool {
    let fill = if selected {
        p.accent_soft
    } else {
        egui::Color32::TRANSPARENT
    };
    let mut clicked = false;
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let name = sanitize_log_text(r.short.clone());
                cell(ui, w.first().copied().unwrap_or(120.0), |ui| {
                    let b = ui.add(
                        Button::new(RichText::new(&name).monospace().size(12.5).color(p.ink))
                            .frame(false),
                    );
                    b.widget_info(|| {
                        WidgetInfo::labeled(WidgetType::Button, true, format!("Open {name}"))
                    });
                    clicked = b.clicked();
                });
                match &r.counts {
                    None => {
                        let span: f32 = w.iter().skip(1).take(2).sum::<f32>() + 8.0;
                        cell(ui, span, |ui| {
                            ui.horizontal(|ui| {
                                pill(ui, p, PillTone::Idle, "No report");
                                ui.label(RichText::new("not scanned yet").color(p.ink_3));
                            });
                        });
                    }
                    Some(c) => {
                        cell(ui, w.get(1).copied().unwrap_or(60.0), |ui| {
                            count_pill(ui, p, c.critical, PillTone::Bad);
                        });
                        cell(ui, w.get(2).copied().unwrap_or(60.0), |ui| {
                            count_pill(ui, p, c.high, PillTone::Warn);
                        });
                    }
                }
                if w.len() > 4 {
                    cell(ui, w.get(3).copied().unwrap_or(120.0), |ui| {
                        muted(ui, p, &sanitize_log_text(runs_in(&r.workloads)));
                    });
                }
                cell(ui, w.last().copied().unwrap_or(80.0), |ui| match r.age {
                    None => {
                        ui.label(RichText::new("none").color(p.ink_3));
                    }
                    Some(age) if r.stale => {
                        ui.horizontal(|ui| {
                            pill(ui, p, PillTone::Warn, "Stale");
                            ui.label(RichText::new(vuln_age_words(age)).color(p.ink_2));
                        });
                    }
                    Some(age) => {
                        ui.label(RichText::new(vuln_age_words(age)).color(p.ink_3));
                    }
                });
            });
        });
    clicked
}

fn header(ui: &mut Ui, p: &Palette, w: &[f32]) {
    let all = ["Image", "Critical", "High", "Runs in", "Report age"];
    let titles: Vec<&str> = if w.len() > 4 {
        all.to_vec()
    } else {
        vec![all[0], all[1], all[2], all[4]]
    };
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.spacing_mut().item_spacing.x = 8.0;
        for (title, width) in titles.iter().zip(w) {
            cell(ui, *width, |ui| {
                ui.label(RichText::new(*title).size(12.0).color(p.ink_3));
            });
        }
    });
}

fn list(ui: &mut Ui, p: &Palette, state: &mut State, overview: &VulnOverview, narrowed: bool) {
    let w = if narrowed {
        widths(ui.available_width(), &[0.46, 0.14, 0.14, 0.26])
    } else {
        widths(ui.available_width(), &[0.26, 0.09, 0.09, 0.40, 0.16])
    };
    header(ui, p, &w);
    ui.add_space(4.0);
    ScrollArea::vertical()
        .id_salt("vulns-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for r in &overview.rows {
                let selected = state.pane.key() == Some(&r.full);
                if row(ui, p, r, (&w, selected)) {
                    state.pane.select(r.full.clone());
                    side_pane::picked(ui.ctx());
                }
            }
            ui.add_space(6.0);
            muted(
                ui,
                p,
                "Only images of running containers are listed. Medium and low findings are \
                 counted in each report's pane, not listed.",
            );
        });
}

fn summary_line(ui: &mut Ui, ctx: &ContentCtx<'_>, o: &VulnOverview, read_at: Option<SystemTime>) {
    let when = read_at.map_or(String::new(), |at| {
        format!(" at {}", format_hms(at, ctx.view.zone))
    });
    let scanner = o.scanner.as_deref().map_or(String::new(), |s| {
        format!(" (scanner {})", sanitize_log_text(s.to_owned()))
    });
    line(
        ui,
        &ctx.theme,
        LineTone::Info,
        egui_phosphor::regular::INFO,
        &format!(
            "Read from Trivy Operator VulnerabilityReports{when}{scanner}: {} images in running \
             containers, {} Critical and {} High in {} reports.",
            o.rows.len(),
            o.critical,
            o.high,
            o.with_report
        ),
    );
    if o.stale > 0 {
        ui.add_space(4.0);
        line(
            ui,
            &ctx.theme,
            LineTone::Warn,
            egui_phosphor::regular::CLOCK_COUNTER_CLOCKWISE,
            &format!(
                "{} of {} reports are older than 24 h, the operator's re-scan interval. Trivy \
                 Operator may be stopped; what was found or fixed since is not shown.",
                o.stale, o.with_report
            ),
        );
    }
    if o.no_report > 0 {
        ui.add_space(4.0);
        let one = o.no_report == 1;
        let sentence = format!(
            "{} of {} images {} no report. That is not zero vulnerabilities: nothing has been \
             scanned for {}.",
            o.no_report,
            o.rows.len(),
            if one { "has" } else { "have" },
            if one { "it" } else { "them" }
        );
        line(
            ui,
            &ctx.theme,
            LineTone::Warn,
            egui_phosphor::regular::QUESTION,
            &sentence,
        );
    }
    if !o.unreadable.is_empty() {
        ui.add_space(4.0);
        line(
            ui,
            &ctx.theme,
            LineTone::Warn,
            egui_phosphor::regular::WARNING,
            &format!(
                "{} reports could not be read and are not counted: {}.",
                o.unreadable.len(),
                sanitize_log_text(o.unreadable.join("; "))
            ),
        );
    }
}

fn pane_head(ui: &mut Ui, p: &Palette, r: &VulnImageRow) {
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(
            RichText::new(sanitize_log_text(r.short.clone()))
                .font(theme::semibold_font(16.0))
                .color(p.ink),
        );
        match &r.counts {
            None => {
                pill(ui, p, PillTone::Idle, "No report");
            }
            Some(c) => {
                if c.critical > 0 {
                    pill(ui, p, PillTone::Bad, &format!("{} Critical", c.critical));
                }
                if c.high > 0 {
                    pill(ui, p, PillTone::Warn, &format!("{} High", c.high));
                }
                if c.critical == 0 && c.high == 0 {
                    pill(ui, p, PillTone::Ok, "No Critical or High");
                }
                if r.stale {
                    pill(ui, p, PillTone::Warn, "Stale");
                }
            }
        }
    });
    ui.add_space(2.0);
    ui.label(
        RichText::new(sanitize_log_text(r.full.clone()))
            .monospace()
            .size(11.5)
            .color(p.ink_3),
    );
}

fn runs_section(
    ui: &mut Ui,
    p: &Palette,
    context: &ContextId,
    r: &VulnImageRow,
    out: &mut Vec<Request>,
) {
    ui.add_space(10.0);
    ui.label(
        RichText::new("Runs in")
            .font(theme::semibold_font(13.0))
            .color(p.ink_2),
    );
    for w in &r.workloads {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} in {}", w.kind, w.namespace)).color(p.ink_3));
            let name = sanitize_log_text(w.name.clone());
            match screen_of(&w.kind) {
                Some(item) => {
                    let b = ui.add(Button::new(RichText::new(&name).color(p.accent)).frame(false));
                    b.widget_info(|| {
                        WidgetInfo::labeled(WidgetType::Button, true, format!("Open {name}"))
                    });
                    if b.clicked() {
                        out.push(Request::Open(Target::Screen(item)));
                    }
                }
                None => {
                    ui.label(RichText::new(&name).color(p.ink));
                }
            }
        });
    }
    let _ = context;
}

fn facts(ui: &mut Ui, p: &Palette, r: &VulnImageRow, scanned_ns: &str) {
    let Some(c) = &r.counts else { return };
    ui.add_space(10.0);
    let when = r.age.map_or("at an unknown time".to_owned(), |a| {
        if r.stale {
            format!(
                "{} ago, older than the 24 h re-scan interval",
                vuln_age_words(a)
            )
        } else {
            format!("{} ago", vuln_age_words(a))
        }
    });
    egui::Grid::new("vuln-facts")
        .num_columns(2)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            for (k, v) in [
                (
                    "Report",
                    format!("VulnerabilityReport in {scanned_ns}, scanned {when}"),
                ),
                (
                    "Scanner",
                    r.scanner.clone().unwrap_or_else(|| "not stated".to_owned()),
                ),
                ("Not listed", format!("{} Medium, {} Low", c.medium, c.low)),
            ] {
                ui.label(RichText::new(k).color(p.ink_3));
                ui.add(egui::Label::new(RichText::new(sanitize_log_text(v)).color(p.ink)).wrap());
                ui.end_row();
            }
        });
    if r.stale {
        ui.add_space(6.0);
        muted(
            ui,
            p,
            "This report is stale. A CVE published or fixed since it was scanned is not in it.",
        );
    }
}

fn findings(ui: &mut Ui, p: &Palette, detail: Option<&Detail>) {
    ui.add_space(10.0);
    let Some(d) = detail else { return };
    let title = |n: Option<usize>| match n {
        Some(n) if n > 0 => format!("Critical and High ({n})"),
        _ => "Critical and High".to_owned(),
    };
    match &d.read {
        None => {
            heading(ui, p, &title(None));
            ui.label(RichText::new("Reading the report\u{2026}").color(p.ink_3));
        }
        Some(QueryResult::Value(s)) => {
            let list = &s.value.findings;
            heading(ui, p, &title(Some(list.len())));
            if list.is_empty() {
                muted(
                    ui,
                    p,
                    "The report lists no Critical or High finding for this image.",
                );
                return;
            }
            findings_grid(ui, p, list);
        }
        Some(QueryResult::Unsupported { reason }) => {
            heading(ui, p, &title(None));
            muted(
                ui,
                p,
                &format!(
                    "The report is not available: {}.",
                    sanitize_log_text(reason.clone())
                ),
            );
        }
        Some(QueryResult::Error(e)) => {
            heading(ui, p, &title(None));
            muted(
                ui,
                p,
                &format!(
                    "The report could not be read: {}.",
                    sanitize_log_text(e.message.clone())
                ),
            );
        }
    }
}

/// The findings table: CVE, severity, package, installed and fixed versions.
fn findings_grid(ui: &mut Ui, p: &Palette, list: &[VulnFinding]) {
    // A pill in a grid cell is cut to the column's minimum width; Severity needs "Critical".
    egui::Grid::new("vuln-findings")
        .num_columns(5)
        .min_col_width(84.0)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            for h in ["CVE", "Severity", "Package", "Installed", "Fixed in"] {
                ui.label(RichText::new(h).size(12.0).color(p.ink_3));
            }
            ui.end_row();
            for f in list {
                ui.label(
                    RichText::new(sanitize_log_text(f.id.clone()))
                        .monospace()
                        .color(p.ink),
                );
                match f.severity {
                    VulnSeverity::Critical => pill(ui, p, PillTone::Bad, "Critical"),
                    VulnSeverity::High => pill(ui, p, PillTone::Warn, "High"),
                    VulnSeverity::Medium | VulnSeverity::Low | VulnSeverity::Unknown => {
                        pill(ui, p, PillTone::Idle, "Other")
                    }
                };
                ui.label(
                    RichText::new(sanitize_log_text(f.package.clone()))
                        .monospace()
                        .color(p.ink_2),
                );
                ui.label(
                    RichText::new(sanitize_log_text(f.installed.clone()))
                        .monospace()
                        .color(p.ink_2),
                );
                match &f.fixed {
                    Some(v) => ui.label(
                        RichText::new(sanitize_log_text(v.clone()))
                            .monospace()
                            .color(p.ink_2),
                    ),
                    None => ui.label(RichText::new("No fix available").color(p.ink_3)),
                };
                ui.end_row();
            }
        });
}

fn heading(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::semibold_font(13.0))
            .color(p.ink_2),
    );
}

fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &State,
    r: &VulnImageRow,
    out: &mut Vec<Request>,
) {
    let p = ctx.theme.palette;
    let Some(context) = ctx.view.current else {
        return;
    };
    ScrollArea::vertical()
        .id_salt("vulns-pane")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(16, 0))
                .show(ui, |ui| {
            ui.add_space(4.0);
            pane_head(ui, &p, r);
            match &r.report {
                None => {
                    ui.add_space(10.0);
                    line(
                        ui,
                        &ctx.theme,
                        LineTone::Info,
                        egui_phosphor::regular::QUESTION,
                        "Trivy Operator has no VulnerabilityReport for this image. It has not \
                         scanned it, or its namespace is outside the operator's target \
                         namespaces. The counts are unknown, not zero.",
                    );
                }
                Some(key) => facts(ui, &p, r, &key.namespace),
            }
            runs_section(ui, &p, context, r, out);
            if r.report.is_some() {
                findings(ui, &p, state.detail.as_ref());
            }
                });
        });
}

/// The not-installed card: one compact line and a Check again button.
fn not_installed(ui: &mut Ui, ctx: &ContentCtx<'_>, crd: &str, recheck: &mut bool) {
    let p = ctx.theme.palette;
    let context = ctx.view.current.map_or(String::new(), ToString::to_string);
    line(
        ui,
        &ctx.theme,
        LineTone::Info,
        egui_phosphor::regular::MINUS_CIRCLE,
        &format!(
            "Not installed: {crd} is not served in {context}, so there are no scan reports to show."
        ),
    );
    ui.add_space(4.0);
    muted(
        ui,
        &p,
        "KubeCortex AI does not scan images. It reads the reports that Trivy Operator writes, \
         and shows this page only when the operator's CRDs are served.",
    );
    ui.add_space(4.0);
    if ui.add(Button::new("Check again")).clicked() {
        *recheck = true;
    }
}

/// The overview when the reports were read, with when; otherwise draws why not and is `None`.
/// `recheck` is set when the not-installed line's Check again was pressed.
fn overview(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &State,
    feeds: &Feeds<'_>,
    recheck: &mut bool,
) -> Option<(VulnOverview, Option<SystemTime>)> {
    let p = ctx.theme.palette;
    match &state.list.read {
        None => {
            ui.label(RichText::new("Reading the reports\u{2026}").color(p.ink_2));
            None
        }
        Some(QueryResult::Value(s)) => match &s.value {
            VulnRead::NotInstalled { crd } => {
                not_installed(ui, ctx, crd, recheck);
                None
            }
            VulnRead::NotReadable { reason } => {
                line(
                    ui,
                    &ctx.theme,
                    LineTone::Warn,
                    egui_phosphor::regular::LOCK_SIMPLE,
                    &format!(
                        "Scan reports cannot be read: {}.",
                        sanitize_log_text(reason.clone())
                    ),
                );
                None
            }
            read @ VulnRead::Reports { .. } => {
                let at = match s.freshness {
                    Freshness::Snapshot { at } => Some(at),
                    Freshness::Live | Freshness::Stale { .. } => None,
                };
                feeds
                    .api
                    .vulnerability_overview(read, ctx.view.now)
                    .map(|o| (o, at))
            }
        },
        Some(QueryResult::Unsupported { reason }) => {
            line(
                ui,
                &ctx.theme,
                LineTone::Warn,
                egui_phosphor::regular::WARNING,
                &format!(
                    "Vulnerabilities are not available here: {}.",
                    sanitize_log_text(reason.clone())
                ),
            );
            None
        }
        Some(QueryResult::Error(e)) => {
            line(
                ui,
                &ctx.theme,
                LineTone::Warn,
                egui_phosphor::regular::WARNING,
                &format!(
                    "The reports could not be read: {}.",
                    sanitize_log_text(e.to_string())
                ),
            );
            None
        }
    }
}

/// Draws the Vulnerabilities body.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    let Some(context) = ctx.view.current.cloned() else {
        return;
    };
    state.refresh(ui, feeds.api, &context);
    let p = ctx.theme.palette;
    let mut recheck = false;
    let Some(overview) = overview(ui, ctx, state, feeds, &mut recheck) else {
        if recheck {
            state.list.read = None;
        }
        return;
    };
    let (overview, at) = overview;
    muted(
        ui,
        &p,
        "Scan reports are read once, not watched; F5 reads them again.",
    );
    ui.add_space(4.0);
    summary_line(ui, ctx, &overview, at);
    ui.add_space(8.0);
    if let Some(key) = state.pane.key().cloned()
        && !overview.rows.iter().any(|r| r.full == key)
    {
        state.pane.close();
    }
    let open = state
        .pane
        .key()
        .and_then(|k| overview.rows.iter().find(|r| &r.full == k));
    let Some(open) = open.cloned() else {
        state.detail = None;
        list(ui, &p, state, &overview, false);
        return;
    };
    if let Some(key) = &open.report {
        state.open_report(feeds.api, &context, key);
    } else {
        state.detail = None;
    }
    let theme = ctx.theme;
    let split = side_pane::begin(ui, state.pane.mode());
    split.list_ui(ui, |ui| list(ui, &p, state, &overview, true));
    let event = split.pane_ui(ui, &theme, ("Image", "Close details"), |ui| {
        pane(ui, ctx, state, &open, out);
    });
    if let Some(event) = event {
        state.pane.apply(event);
    }
}
