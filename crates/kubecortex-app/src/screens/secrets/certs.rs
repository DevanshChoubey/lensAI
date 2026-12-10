//! The Certificates view of the Secrets screen and the Certificate section of a TLS Secret's
//! pane (`SCREENS.secrets` with `gsec = certs`, `gCertList` and `gCertSec` in
//! `design/mock/index.html`, Wave 39b, feature 8). Both draw the one
//! [`kubecortex_core::CertificateReport`] the engine builds from a single read, so a count in
//! the list and the pane's section cannot differ. The screen works nothing out (rule C5): it
//! asks for the read, and draws expiry words, tones, names and dates the report holds.
//!
//! Only `tls.crt` is read; `tls.key` is dropped unparsed in the backend and never reaches this
//! screen (rule D7). A bundle that cannot be read is an Unsupported row naming the Secret and
//! why, never a date. The list is not virtualised: a cluster has few TLS Secrets.

use super::{Key, Request, State, detail};
use crate::screens::checks_ui::{LineTone, line, note};
use crate::screens::pill::{PillTone, pill};
use crate::screens::states::{self, Body};
use crate::screens::{Feeds, side_pane};
use crate::shell::ContentCtx;
use crate::theme::{self, Palette};
use egui::{Button, CornerRadius, Frame, Margin, RichText, ScrollArea, Ui, WidgetInfo, WidgetType};
use kubecortex_api::{CertificateReads, Ticket, TicketPoll};
use kubecortex_core::{
    CertRow, CertStatus, CertificateReport, ContextId, Expiry, NamespaceScope, QueryResult,
    ReadScope, SecretRow, Tone, UsedBy, sanitize_log_text,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// How long a read is trusted before the next one starts.
const READ_AGAIN: Duration = Duration::from_secs(60);

/// The sentence under the list and in a pane: what is read and what is not (rule D7).
const KEY_NOTE: &str = "The certificate check reads tls.crt only. It drops tls.key unparsed and \
                        never shows, logs or keeps it.";

/// What the list and the panes share: one read and the report over it.
#[derive(Default)]
pub(super) struct Read {
    context: Option<ContextId>,
    scope: Option<ReadScope>,
    reads: Option<CertificateReads>,
    ticket: Option<Ticket<CertificateReads>>,
    asked: Option<SystemTime>,
    /// When the report was worked out, and it (`None`: the Secrets could not be read).
    report: Option<(SystemTime, Option<CertificateReport>)>,
}

type Shared = Arc<Mutex<Read>>;

fn read_scope(scope: &NamespaceScope) -> ReadScope {
    match scope {
        NamespaceScope::One(ns) => ReadScope::One(ns.clone()),
        NamespaceScope::All | NamespaceScope::Several(_) => ReadScope::All,
    }
}

impl Read {
    /// Starts the read when there is none or it is old, takes an answer that arrived, and keeps
    /// the report current against the clock.
    fn refresh(&mut self, api: &kubecortex_api::Api, ctx: &ContentCtx<'_>) {
        let Some(context) = ctx.view.current else {
            return;
        };
        let scope = read_scope(ctx.view.scope);
        let now = ctx.view.now;
        if self.context.as_ref() != Some(context) || self.scope.as_ref() != Some(&scope) {
            *self = Self::default();
            self.context = Some(context.clone());
            self.scope = Some(scope.clone());
        }
        if let Some(ticket) = &mut self.ticket {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(reads) => {
                    self.reads = Some(reads);
                    self.ticket = None;
                    self.report = None;
                }
                TicketPoll::Lost => self.ticket = None,
            }
        }
        let stale = self
            .asked
            .is_none_or(|at| now.duration_since(at).is_ok_and(|age| age >= READ_AGAIN));
        if self.ticket.is_none() && stale {
            self.ticket = Some(api.certificate_reads(context, &scope));
            self.asked = Some(now);
        }
        let current = self
            .report
            .as_ref()
            .is_some_and(|(at, _)| now.duration_since(*at).is_ok_and(|age| age < READ_AGAIN));
        if let (false, Some(reads)) = (current, &self.reads) {
            self.report = Some((now, api.certificate_report(reads, now)));
        }
    }

    fn report(&self) -> Option<&CertificateReport> {
        self.report.as_ref().and_then(|(_, r)| r.as_ref())
    }
}

fn shared(ui: &Ui) -> Shared {
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Shared>(egui::Id::new("certificates-read"))
            .clone()
    })
}

fn locked(shared: &Shared) -> std::sync::MutexGuard<'_, Read> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn pill_tone(tone: Tone) -> PillTone {
    PillTone::of(tone)
}

fn tint(p: &Palette, tone: Tone) -> Option<egui::Color32> {
    match tone {
        Tone::Bad => Some(p.bad_soft),
        Tone::Warn => Some(p.warn_soft),
        Tone::Ok | Tone::Idle => None,
    }
}

/// Why the Secrets could not be read, as one compact line (never a banner, rule F7).
fn unreadable_line(ui: &mut Ui, ctx: &ContentCtx<'_>, reads: &CertificateReads) {
    let text = match &reads.secrets {
        QueryResult::Error(e) if e.kind == kubecortex_core::QueryErrorKind::Forbidden => format!(
            "Certificates: no access, so their expiry is unknown. The API server refused to list \
             Secrets ({}).",
            sanitize_log_text(e.message.clone())
        ),
        QueryResult::Error(e) => format!(
            "Certificates could not be read: {}.",
            sanitize_log_text(e.to_string())
        ),
        QueryResult::Unsupported { reason } => format!(
            "Certificates are not available here: {}.",
            sanitize_log_text(reason.clone())
        ),
        QueryResult::Value(_) => return,
    };
    line(
        ui,
        &ctx.theme,
        LineTone::Warn,
        egui_phosphor::regular::LOCK_SIMPLE,
        &text,
    );
}

/// The Ingresses of a row, in words.
fn used_by_text(used: &UsedBy) -> String {
    match used {
        UsedBy::Unknown(_) => "Unknown".to_owned(),
        UsedBy::Ingresses(list) if list.is_empty() => "No Ingress".to_owned(),
        UsedBy::Ingresses(list) => list
            .iter()
            .map(|i| format!("Ingress {}", i.name))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

fn used_by_hover(used: &UsedBy, namespace: &str) -> String {
    match used {
        UsedBy::Unknown(why) => sanitize_log_text(why.clone()),
        UsedBy::Ingresses(list) if list.is_empty() => {
            "No Ingress read names this Secret in spec.tls".to_owned()
        }
        UsedBy::Ingresses(list) => list
            .iter()
            .map(|i| format!("Ingress {}/{} (secret in {namespace})", i.namespace, i.name))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn names_of(cert: &kubecortex_core::Certificate) -> String {
    let names: Vec<String> = cert.sans.iter().map(kubecortex_core::San::text).collect();
    sanitize_log_text(names.join(", "))
}

fn subject_of(cert: &kubecortex_core::Certificate) -> String {
    sanitize_log_text(match (&cert.subject_cn, cert.subject.is_empty()) {
        (Some(cn), _) => cn.clone(),
        (None, true) => "no subject (names are in the SANs)".to_owned(),
        (None, false) => cert.subject.clone(),
    })
}

fn issuer_of(cert: &kubecortex_core::Certificate) -> String {
    sanitize_log_text(
        cert.issuer_cn
            .clone()
            .unwrap_or_else(|| cert.issuer.clone()),
    )
}

/// One cell of a list row: a block of `width` points.
fn cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            add(ui);
        },
    );
}

fn muted(ui: &mut Ui, p: &Palette, text: String) {
    ui.add(egui::Label::new(RichText::new(text).color(p.ink_2)).wrap());
}

/// Column widths as shares of the row: Secret, Expires, Subject, Names, Issuer, Used by. With a
/// pane open the list keeps Secret, Expires and Subject (the mock hides the rest).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn widths(total: f32, narrowed: bool) -> Vec<f32> {
    let shares: &[f32] = if narrowed {
        &[0.42, 0.30, 0.28]
    } else {
        &[0.20, 0.15, 0.17, 0.21, 0.13, 0.14]
    };
    let usable = total - 24.0 - 8.0 * f32::from(u8::try_from(shares.len()).unwrap_or(6));
    shares.iter().map(|s| (usable * s).max(60.0)).collect()
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn row(ui: &mut Ui, ctx: &ContentCtx<'_>, r: &CertRow, (w, selected): (&[f32], bool)) -> bool {
    let p = ctx.theme.palette;
    let tone = match &r.status {
        CertStatus::Read { expiry, .. } => expiry.tone(),
        CertStatus::Unsupported(_) => Tone::Idle,
    };
    let fill = if selected {
        Some(p.accent_soft)
    } else {
        tint(&p, tone)
    };
    let mut clicked = false;
    Frame::new()
        .fill(fill.unwrap_or(egui::Color32::TRANSPARENT))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let name = sanitize_log_text(r.name.clone());
                let first = w.first().copied().unwrap_or(120.0);
                cell(ui, first, |ui| {
                    let b = ui.add(Button::new(RichText::new(&name).color(p.ink)).frame(false));
                    b.widget_info(|| {
                        WidgetInfo::labeled(WidgetType::Button, true, format!("Open {name}"))
                    });
                    clicked = b.clicked();
                    ui.label(RichText::new(&r.namespace).size(12.0).color(p.ink_3));
                });
                match &r.status {
                    CertStatus::Read { cert, expiry } => {
                        cell(ui, w.get(1).copied().unwrap_or(80.0), |ui| {
                            pill(ui, &p, pill_tone(expiry.tone()), &expiry.label());
                            ui.label(
                                RichText::new(cert.not_after_day())
                                    .size(12.0)
                                    .color(p.ink_3),
                            );
                        });
                        cell(ui, w.get(2).copied().unwrap_or(80.0), |ui| {
                            muted(ui, &p, subject_of(cert));
                        });
                        if w.len() > 3 {
                            cell(ui, w.get(3).copied().unwrap_or(80.0), |ui| {
                                muted(ui, &p, names_of(cert));
                            });
                            cell(ui, w.get(4).copied().unwrap_or(80.0), |ui| {
                                muted(ui, &p, issuer_of(cert));
                            });
                        }
                    }
                    CertStatus::Unsupported(why) => {
                        cell(ui, w.get(1).copied().unwrap_or(80.0), |ui| {
                            pill(ui, &p, PillTone::Warn, "Unsupported");
                        });
                        let span: f32 =
                            w.iter().skip(2).take(if w.len() > 3 { 3 } else { 1 }).sum();
                        let gaps = if w.len() > 3 { 16.0 } else { 0.0 };
                        cell(ui, span + gaps, |ui| {
                            muted(ui, &p, sanitize_log_text(format!("{}: {why}", r.name)));
                        });
                    }
                }
                if w.len() > 3 {
                    cell(ui, w.get(5).copied().unwrap_or(80.0), |ui| {
                        let used = used_by_text(&r.used_by);
                        ui.add(egui::Label::new(RichText::new(used).color(p.ink_2)).wrap())
                            .on_hover_text(used_by_hover(&r.used_by, &r.namespace));
                    });
                }
            });
        });
    clicked
}

fn header(ui: &mut Ui, p: &Palette, w: &[f32]) {
    let titles = [
        "Secret",
        "Expires",
        "Subject",
        "Names (SANs)",
        "Issuer",
        "Used by",
    ];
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

/// The list: header, then the rows soonest expiry first.
fn list(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    report: &CertificateReport,
    narrowed: bool,
) {
    let p = ctx.theme.palette;
    let w = widths(ui.available_width(), narrowed);
    header(ui, &p, &w);
    ui.add_space(4.0);
    let Some(current) = ctx.view.current else {
        return;
    };
    ScrollArea::vertical()
        .id_salt("certificates-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let mut shown = 0;
            for r in report
                .rows
                .iter()
                .filter(|r| ctx.view.scope.covers(&r.namespace))
            {
                shown += 1;
                let key = Key {
                    context: current.clone(),
                    namespace: r.namespace.clone(),
                    name: r.name.clone(),
                };
                let selected = state.selected.as_ref() == Some(&key);
                if row(ui, ctx, r, (&w, selected)) {
                    state.selected = Some(key.clone());
                    state.pane.select(key);
                    side_pane::picked(ui.ctx());
                }
            }
            if shown == 0 {
                ui.label(RichText::new("No TLS Secrets in this scope.").color(p.ink_3));
            }
            ui.add_space(6.0);
            note(ui, &ctx.theme, KEY_NOTE);
        });
}

/// The Certificates body of the Secrets screen.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    let shared = shared(ui);
    let mut read = locked(&shared);
    read.refresh(feeds.api, ctx);
    if read.ticket.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    let Some(reads) = read.reads.as_ref() else {
        ui.label(RichText::new("Reading certificates\u{2026}").color(ctx.theme.palette.ink_2));
        return;
    };
    let Some(report) = read.report() else {
        unreadable_line(ui, ctx, reads);
        return;
    };
    let tone = if report.expired > 0 {
        LineTone::Bad
    } else if report.expiring > 0 {
        LineTone::Warn
    } else {
        LineTone::Ok
    };
    line(
        ui,
        &ctx.theme,
        tone,
        egui_phosphor::regular::CERTIFICATE,
        &report.summary(),
    );
    ui.add_space(8.0);
    // The pane shows the Secret's own row, from the Secrets list.
    let rows: &[SecretRow] = match states::classify(feeds.secrets.as_ref().and_then(|f| f.result)) {
        Body::Rows { rows, .. } => rows,
        Body::Connecting | Body::Forbidden(_) | Body::Failed(_) | Body::Unsupported(_) => &[],
    };
    if std::mem::take(&mut state.close_detail) {
        state.pane.escape();
    }
    let open = state.pane.key().cloned();
    let Some(key) = open else {
        state.selected = None;
        list(ui, ctx, state, report, false);
        return;
    };
    let theme = ctx.theme;
    let split = side_pane::begin(ui, state.pane.mode());
    split.list_ui(ui, |ui| list(ui, ctx, state, report, true));
    let row = rows.iter().find(|r| key.is(r));
    drop(read);
    let event = split.pane_ui(ui, &theme, ("Secret", "Close details"), |ui| match row {
        Some(row) => detail::show(ui, ctx, &key, row, (feeds.reveal, feeds.api), out),
        None => detail::certificate_only(ui, ctx, &key, feeds.api),
    });
    if let Some(event) = event {
        state.pane.apply(event);
    }
}

/// The Certificate section of a TLS Secret's pane (`gCertSec`).
pub(super) fn section(ui: &mut Ui, ctx: &ContentCtx<'_>, api: &kubecortex_api::Api, key: &Key) {
    let p = ctx.theme.palette;
    let shared = shared(ui);
    let mut read = locked(&shared);
    read.refresh(api, ctx);
    if read.ticket.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    ui.label(
        RichText::new("Certificate")
            .font(theme::semibold_font(13.0))
            .color(p.ink_2),
    );
    ui.add_space(6.0);
    let Some(reads) = read.reads.as_ref() else {
        ui.label(RichText::new("Reading the certificate\u{2026}").color(p.ink_3));
        return;
    };
    let Some(report) = read.report() else {
        let text = match &reads.secrets {
            QueryResult::Error(e) => format!(
                "Unknown: the certificate could not be read ({}).",
                sanitize_log_text(e.message.clone())
            ),
            QueryResult::Unsupported { reason } => {
                format!("Not read: {}.", sanitize_log_text(reason.clone()))
            }
            QueryResult::Value(_) => "Not read.".to_owned(),
        };
        ui.add(egui::Label::new(RichText::new(text).color(p.ink_3)).wrap());
        return;
    };
    let Some(r) = report.row(&key.namespace, &key.name) else {
        ui.label(RichText::new("Not in the latest read of TLS Secrets.").color(p.ink_3));
        return;
    };
    match &r.status {
        CertStatus::Unsupported(why) => {
            ui.horizontal(|ui| {
                pill(ui, &p, PillTone::Warn, "Unsupported");
            });
            ui.add(
                egui::Label::new(
                    RichText::new(sanitize_log_text(format!("{}: {why}", r.name))).color(p.ink_2),
                )
                .wrap(),
            );
        }
        CertStatus::Read { cert, expiry } => {
            ui.horizontal(|ui| {
                pill(ui, &p, pill_tone(expiry.tone()), &expiry_title(*expiry));
            });
            ui.add_space(6.0);
            egui::Grid::new("certificate-facts")
                .num_columns(2)
                .spacing([14.0, 6.0])
                .show(ui, |ui| {
                    let chain = if cert.chain_len <= 1 {
                        "leaf only".to_owned()
                    } else {
                        format!("leaf and {} more in the bundle", cert.chain_len - 1)
                    };
                    for (label, value) in [
                        ("Subject", subject_of(cert)),
                        ("Names (SANs)", names_of(cert)),
                        ("Issuer", issuer_of(cert)),
                        ("Valid from", cert.not_before_day()),
                        ("Valid until", cert.not_after_day()),
                        ("Public key", cert.key.label()),
                        ("Chain", chain),
                        ("Used by", used_by_text(&r.used_by)),
                    ] {
                        ui.label(RichText::new(label).color(p.ink_3));
                        ui.add(egui::Label::new(RichText::new(value).color(p.ink)).wrap());
                        ui.end_row();
                    }
                });
        }
    }
    ui.add_space(8.0);
    note(ui, &ctx.theme, KEY_NOTE);
}

fn expiry_title(expiry: Expiry) -> String {
    match expiry {
        Expiry::NotYetValid => "not valid yet".to_owned(),
        Expiry::Expired { .. } => expiry.label(),
        Expiry::Soon { .. } | Expiry::Later { .. } => format!("expires {}", expiry.label()),
    }
}
