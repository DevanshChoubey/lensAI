//! The Cost screen (`SCREENS.cost`, Wave 40). `OpenCost`'s allocation per namespace or workload for
//! 24 hours, 7 days or 30 days, with CPU and memory requested against used. Money is integer
//! cents (`kubecortex_core::Cents`): a figure `OpenCost` sent that is not a usable number makes its
//! row Unsupported and keeps it out of the total, never $0.00. Not installed, proxy forbidden
//! and no data yet are each one compact line (never a banner).

use super::{Kept, cell, muted, num_cell, widths};
use crate::screens::checks_ui::{LineTone, line};
use crate::screens::logs::widgets::segment;
use crate::screens::metrics::{MetricsEvent, words::settings_link};
use crate::screens::pill::{PillTone, pill};
use crate::screens::{Feeds, Request, Target, side_pane};
use crate::shell::{ContentCtx, NavItem, format_hms};
use crate::theme::{self, Palette};
use egui::{
    Button, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Ui, WidgetInfo, WidgetType,
};
use kubecortex_core::{
    ContextId, CostAmounts, CostGroup, CostReply, CostRow, CostRowValue, CostSourceStatus,
    CostUsage, CostWindow, Freshness, OpenCostService, ProxyAccess, QueryResult, cores_text,
    gib_text, sanitize_log_text, used_percent,
};
use std::time::Duration;

/// The Role rule an admin adds for the service proxy, as the Settings card shows it.
pub(crate) const PROXY_RULE: &str =
    "- apiGroups: [\"\"]\n  resources: [\"services/proxy\"]\n  verbs: [\"get\"]";

/// What the screen remembers between frames.
#[derive(Clone)]
pub(crate) struct State {
    context: Option<ContextId>,
    window: CostWindow,
    group: CostGroup,
    asked: Option<(CostWindow, CostGroup)>,
    kept: Kept<CostReply>,
    pane: side_pane::Pane<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            context: None,
            window: CostWindow::Week,
            group: CostGroup::Namespace,
            asked: None,
            kept: Kept::default(),
            pane: side_pane::Pane::default(),
        }
    }
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").finish_non_exhaustive()
    }
}

impl State {
    fn refresh(&mut self, ui: &Ui, api: &kubecortex_api::Api, context: &ContextId) {
        if self.context.as_ref() != Some(context) {
            *self = Self::default();
            self.context = Some(context.clone());
        }
        let ask = (self.window, self.group);
        if self.asked != Some(ask) {
            // A different window or grouping is a different read; the old answer is dropped.
            self.kept = Kept::default();
            self.asked = Some(ask);
        }
        if self.kept.poll() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        if self.kept.wants_read(ui) {
            self.kept.ticket = Some(api.cost_reads(context, self.window, self.group));
        }
    }
}

fn service_words(s: &OpenCostService) -> String {
    format!("{}/{} port {}", s.namespace, s.service, s.port)
}

fn money(cents: kubecortex_core::Cents) -> String {
    cents.to_string()
}

fn row_total(a: &CostAmounts) -> String {
    a.total().map_or_else(|| "out of range".to_owned(), money)
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn bar(ui: &mut Ui, p: &Palette, label: &str, (used, requested): (u64, u64), words: &str) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(p.ink));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let share =
                used_percent(used, requested).map_or_else(String::new, |s| format!(" {s}%"));
            ui.label(
                RichText::new(format!("{words}{share}"))
                    .monospace()
                    .color(p.ink_2),
            );
        });
    });
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 8.0), egui::Sense::hover());
    let shown = used_percent(used, requested).unwrap_or(0).min(100);
    let share = f32::from(u8::try_from(shown).unwrap_or(100)) / 100.0;
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), p.sheet_3);
    let mut fill = rect;
    fill.set_width(rect.width() * share);
    ui.painter()
        .rect_filled(fill, CornerRadius::same(4), p.accent);
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::ProgressIndicator,
            true,
            format!("{label}: {shown}% of requests used"),
        )
    });
}

fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    window: CostWindow,
    r: &CostRow,
    out: &mut Vec<Request>,
) {
    let p = ctx.theme.palette;
    ScrollArea::vertical()
        .id_salt("cost-pane")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(16, 0))
                .show(ui, |ui| {
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(
                    RichText::new(sanitize_log_text(r.name.clone()))
                        .font(theme::semibold_font(16.0))
                        .color(p.ink),
                );
                pill(ui, &p, PillTone::Idle, window.phrase());
            });
            let sub = match (&r.kind, &r.namespace) {
                (Some(k), Some(n)) => format!("{k} in {n}"),
                (None, None) => "Namespace".to_owned(),
                (Some(k), None) => k.clone(),
                (None, Some(n)) => n.clone(),
            };
            ui.label(RichText::new(sanitize_log_text(sub)).color(p.ink_3));
            let item = match r.kind.as_deref() {
                None => Some(NavItem::Namespaces),
                Some("Deployment") => Some(NavItem::Deployments),
                Some("StatefulSet") => Some(NavItem::StatefulSets),
                Some("DaemonSet") => Some(NavItem::DaemonSets),
                Some("CronJob") => Some(NavItem::CronJobs),
                Some(_) => None,
            };
            if let Some(item) = item
                && ui
                    .add(Button::new(format!("Open in {}", item.title())))
                    .clicked()
            {
                out.push(Request::Open(Target::Screen(item)));
            }
            match &r.value {
                CostRowValue::Unsupported { reason } => {
                    ui.add_space(10.0);
                    pill(ui, &p, PillTone::Warn, "Unsupported");
                    muted(
                        ui,
                        &p,
                        &format!(
                            "OpenCost's figure is not usable ({}). This row has no cost and is \
                             not counted as $0.00.",
                            sanitize_log_text(reason.clone())
                        ),
                    );
                }
                CostRowValue::Known { amounts, usage } => known(ui, &p, window, amounts, usage),
            }
                });
        });
}

fn known(ui: &mut Ui, p: &Palette, window: CostWindow, a: &CostAmounts, u: &CostUsage) {
    ui.add_space(10.0);
    egui::Grid::new("cost-facts")
        .num_columns(2)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            let storage = if a.storage.get() == 0 {
                "none".to_owned()
            } else {
                money(a.storage)
            };
            for (k, v) in [
                ("Cost", row_total(a)),
                ("CPU", money(a.cpu)),
                ("Memory", money(a.memory)),
                ("Storage", storage),
            ] {
                ui.label(RichText::new(k).color(p.ink_3));
                ui.label(RichText::new(v).color(p.ink));
                ui.end_row();
            }
        });
    ui.add_space(10.0);
    ui.label(
        RichText::new("Requests compared with usage")
            .font(theme::semibold_font(13.0))
            .color(p.ink_2),
    );
    bar(
        ui,
        p,
        "CPU",
        (u.cpu_used_millis, u.cpu_requested_millis),
        &format!(
            "{} cores used of {} requested",
            cores_text(u.cpu_used_millis),
            cores_text(u.cpu_requested_millis)
        ),
    );
    bar(
        ui,
        p,
        "Memory",
        (u.memory_used_bytes, u.memory_requested_bytes),
        &format!(
            "{} GiB used of {} requested",
            gib_text(u.memory_used_bytes),
            gib_text(u.memory_requested_bytes)
        ),
    );
    ui.add_space(6.0);
    muted(
        ui,
        p,
        &format!(
            "Averages over the {}, from OpenCost. A low share means pods asked for more than \
             they used on average; KubeCortex AI shows the numbers and does not change any request.",
            window.phrase()
        ),
    );
}

fn key_of(group: CostGroup, r: &CostRow) -> String {
    match group {
        CostGroup::Namespace => format!("ns.{}", r.name),
        CostGroup::Workload => format!("wl.{}/{}", r.namespace.as_deref().unwrap_or(""), r.name),
    }
}

fn usage_text(used: u64, requested: u64, f: fn(u64) -> String) -> String {
    let share = used_percent(used, requested).map_or_else(String::new, |s| format!(" {s}%"));
    format!("{} / {}{share}", f(requested), f(used))
}

fn row(
    ui: &mut Ui,
    p: &Palette,
    r: &CostRow,
    (w, selected, group): (&[f32], bool, CostGroup),
) -> bool {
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
                let name = sanitize_log_text(r.name.clone());
                cell(ui, w.first().copied().unwrap_or(120.0), |ui| {
                    match &r.value {
                        CostRowValue::Known { .. } => {
                            let b =
                                ui.add(Button::new(RichText::new(&name).color(p.ink)).frame(false));
                            b.widget_info(|| {
                                WidgetInfo::labeled(
                                    WidgetType::Button,
                                    true,
                                    format!("Open {name}"),
                                )
                            });
                            clicked = b.clicked();
                        }
                        CostRowValue::Unsupported { .. } => {
                            ui.label(RichText::new(&name).color(p.ink));
                        }
                    }
                    if group == CostGroup::Workload
                        && let (Some(k), Some(n)) = (&r.kind, &r.namespace)
                    {
                        ui.label(RichText::new(format!("{k}, {n}")).size(12.0).color(p.ink_3));
                    }
                });
                match &r.value {
                    CostRowValue::Known { amounts, usage } => {
                        known_cells(ui, p, w, (amounts, usage));
                    }
                    CostRowValue::Unsupported { .. } => {
                        num_cell(ui, w.get(1).copied().unwrap_or(80.0), |ui| {
                            pill(ui, p, PillTone::Warn, "Unsupported");
                        });
                        for width in w.iter().skip(2) {
                            num_cell(ui, *width, |ui| {
                                ui.label(RichText::new("unknown").color(p.ink_3));
                            });
                        }
                    }
                }
            });
        });
    clicked
}

fn known_cells(ui: &mut Ui, p: &Palette, w: &[f32], (a, u): (&CostAmounts, &CostUsage)) {
    let at = |i: usize| w.get(i).copied().unwrap_or(80.0);
    num_cell(ui, at(1), |ui| {
        ui.label(
            RichText::new(row_total(a))
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
    });
    if w.len() > 4 {
        num_cell(ui, at(2), |ui| {
            ui.label(RichText::new(money(a.cpu)).color(p.ink_2));
        });
        num_cell(ui, at(3), |ui| {
            ui.label(RichText::new(money(a.memory)).color(p.ink_2));
        });
        num_cell(ui, at(4), |ui| {
            if a.storage.get() == 0 {
                ui.label(RichText::new("none").color(p.ink_3));
            } else {
                ui.label(RichText::new(money(a.storage)).color(p.ink_2));
            }
        });
    }
    let cpu = usage_text(u.cpu_used_millis, u.cpu_requested_millis, cores_text);
    num_cell(
        ui,
        at(w.len().saturating_sub(if w.len() > 4 { 2 } else { 1 })),
        |ui| {
            ui.label(RichText::new(cpu).monospace().size(12.0).color(p.ink_2));
        },
    );
    if w.len() > 4 {
        let mem = usage_text(u.memory_used_bytes, u.memory_requested_bytes, gib_text);
        num_cell(ui, at(w.len() - 1), |ui| {
            ui.label(RichText::new(mem).monospace().size(12.0).color(p.ink_2));
        });
    }
}

fn header(ui: &mut Ui, p: &Palette, group: CostGroup, w: &[f32]) {
    let first = match group {
        CostGroup::Namespace => "Namespace",
        CostGroup::Workload => "Workload",
    };
    let wide = [
        "Cost",
        "CPU",
        "Memory",
        "Storage",
        "CPU cores req. / used",
        "Memory GiB req. / used",
    ];
    let narrow = ["Cost", "CPU cores req. / used"];
    let rest: &[&str] = if w.len() > 4 { &wide } else { &narrow };
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.spacing_mut().item_spacing.x = 8.0;
        let head = |title: &str| RichText::new(title).size(12.0).color(p.ink_3);
        cell(ui, w.first().copied().unwrap_or(120.0), |ui| {
            ui.label(head(first));
        });
        for (title, width) in rest.iter().zip(w.iter().skip(1)) {
            num_cell(ui, *width, |ui| {
                ui.label(head(title));
            });
        }
    });
}

fn list(ui: &mut Ui, p: &Palette, state: &mut State, reply: &CostReply, narrowed: bool) {
    let w = if narrowed {
        widths(ui.available_width(), &[0.40, 0.25, 0.35])
    } else {
        widths(
            ui.available_width(),
            &[0.20, 0.12, 0.10, 0.10, 0.10, 0.19, 0.19],
        )
    };
    header(ui, p, reply.group, &w);
    ui.add_space(4.0);
    ScrollArea::vertical()
        .id_salt("cost-list")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for r in &reply.rows {
                let key = key_of(reply.group, r);
                let selected = state.pane.key() == Some(&key);
                if row(ui, p, r, (&w, selected, reply.group)) {
                    state.pane.select(key);
                    side_pane::picked(ui.ctx());
                }
            }
            ui.add_space(6.0);
            muted(
                ui,
                p,
                "Requested is what pods asked for; used is the average over the window. A peak \
                 above the average is not shown. Cost is allocated by OpenCost from requests and \
                 usage, whichever is larger.",
            );
        });
}

fn toolbar(ui: &mut Ui, ctx: &ContentCtx<'_>, state: &mut State) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let windows: Vec<(&str, bool)> = CostWindow::ALL
            .iter()
            .map(|w| (w.label(), *w == state.window))
            .collect();
        if let Some(i) = segment(ui, &ctx.theme, &windows)
            && let Some(w) = CostWindow::ALL.get(i)
        {
            state.window = *w;
            state.pane.close();
        }
        let groups = [
            ("By namespace", state.group == CostGroup::Namespace),
            ("By workload", state.group == CostGroup::Workload),
        ];
        if let Some(i) = segment(ui, &ctx.theme, &groups) {
            state.group = if i == 0 {
                CostGroup::Namespace
            } else {
                CostGroup::Workload
            };
            state.pane.close();
        }
    });
    ui.add_space(8.0);
}

/// The 403 line: a permission, not a network problem, and the Role that would grant it.
fn forbidden_line(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    service: &OpenCostService,
    review: ProxyAccess,
) {
    let p = ctx.theme.palette;
    line(
        ui,
        &ctx.theme,
        LineTone::Warn,
        egui_phosphor::regular::LOCK_SIMPLE,
        &format!(
            "No permission: your account may not use the service proxy in {}, so cost cannot be read.",
            service.namespace
        ),
    );
    let agrees = match review {
        ProxyAccess::Denied => " A SelfSubjectAccessReview agrees.",
        ProxyAccess::Allowed => {
            " A SelfSubjectAccessReview says it is allowed, so something else refused it."
        }
        ProxyAccess::NotChecked => "",
    };
    muted(
        ui,
        &p,
        &format!(
            "The API server answered 403 for get services/proxy on {}.{agrees} This is a permission, not a network problem. A cluster admin can grant it with a Role in {}:",
            service_words(service),
            service.namespace
        ),
    );
    rule_box(ui, &p);
}

/// The mock's "Cost source settings": Settings > This context for the context these figures came
/// from, named, as a Metrics tab's settings link does (Settings would start on the first one).
fn settings(ui: &mut Ui, ctx: &ContentCtx<'_>, out: &mut Vec<Request>) {
    if let Some(context) = ctx.view.current
        && settings_link(ui, &ctx.theme, "Cost source settings")
    {
        out.push(Request::Metrics(MetricsEvent::Settings(context.clone())));
    }
}

fn warn(ui: &mut Ui, ctx: &ContentCtx<'_>, text: &str) {
    line(
        ui,
        &ctx.theme,
        LineTone::Warn,
        egui_phosphor::regular::WARNING,
        text,
    );
}

/// One line for a source that is not delivering figures, from how it answered. `None` when it is.
pub(crate) fn source_line(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    source: &CostSourceStatus,
    window: CostWindow,
    out: &mut Vec<Request>,
) -> bool {
    let p = ctx.theme.palette;
    let context = ctx.view.current.map_or(String::new(), ToString::to_string);
    match source {
        CostSourceStatus::Reachable { .. } => return false,
        CostSourceStatus::NotInstalled => {
            line(
                ui,
                &ctx.theme,
                LineTone::Info,
                egui_phosphor::regular::MINUS_CIRCLE,
                &format!(
                    "Not installed: no OpenCost Service was found in {context}, so there are no cost figures."
                ),
            );
            muted(
                ui,
                &p,
                "KubeCortex AI looked for a Service labelled app.kubernetes.io/name=opencost in \
                 the namespaces you can list. It does not install anything and reads cost only \
                 through OpenCost's own API.",
            );
        }
        CostSourceStatus::ProxyForbidden {
            service, review, ..
        } => forbidden_line(ui, ctx, service, *review),
        CostSourceStatus::NoData { .. } => {
            line(
                ui,
                &ctx.theme,
                LineTone::Info,
                egui_phosphor::regular::HOURGLASS,
                &format!(
                    "No data yet: OpenCost answered, but has no allocation for the {}. These are unknown, not $0.00.",
                    window.phrase()
                ),
            );
            muted(
                ui,
                &p,
                "OpenCost needs about 10 minutes of Prometheus data after it starts.",
            );
        }
        CostSourceStatus::Unreachable { service, detail } => {
            let at = service
                .as_ref()
                .map_or(String::new(), |s| format!(" at {}", service_words(s)));
            line(
                ui,
                &ctx.theme,
                LineTone::Warn,
                egui_phosphor::regular::WARNING,
                &format!(
                    "Cost could not be read from OpenCost{at}: {}.",
                    sanitize_log_text(detail.clone())
                ),
            );
        }
    }
    settings(ui, ctx, out);
    true
}

/// The Role rule in a code box.
pub(crate) fn rule_box(ui: &mut Ui, p: &Palette) {
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.label(
                RichText::new(PROXY_RULE)
                    .monospace()
                    .size(12.0)
                    .color(p.ink),
            );
        });
}

fn summary(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    reply: &CostReply,
    at: Option<std::time::SystemTime>,
    out: &mut Vec<Request>,
) {
    let CostSourceStatus::Reachable { service } = &reply.source else {
        return;
    };
    let t = reply.totals();
    let what = match reply.group {
        CostGroup::Namespace => "namespaces",
        CostGroup::Workload => "workloads",
    };
    let version = service.version.as_deref().map_or(String::new(), |v| {
        format!(" {}", sanitize_log_text(v.to_owned()))
    });
    let when = at.map_or(String::new(), |at| {
        format!(" at {}", format_hms(at, ctx.view.zone))
    });
    let total = t
        .total
        .map_or_else(|| "a total that does not fit".to_owned(), money);
    let left_out = if t.unsupported > 0 {
        format!(", not counting {} Unsupported", t.unsupported)
    } else {
        String::new()
    };
    line(
        ui,
        &ctx.theme,
        LineTone::Info,
        egui_phosphor::regular::INFO,
        &format!(
            "From OpenCost{version} at {}{when}, through the API server proxy, {}. {total} across {} {what}{left_out}. Prices are OpenCost's own estimates in USD, not a bill.",
            service_words(service),
            reply.window.phrase(),
            t.counted
        ),
    );
    settings(ui, ctx, out);
    if t.unsupported > 0 {
        ui.add_space(4.0);
        let names: Vec<&str> = reply
            .rows
            .iter()
            .filter(|r| matches!(r.value, CostRowValue::Unsupported { .. }))
            .map(|r| r.name.as_str())
            .collect();
        line(
            ui,
            &ctx.theme,
            LineTone::Info,
            egui_phosphor::regular::WARNING_CIRCLE,
            &format!(
                "Unsupported: OpenCost returned a figure for {} that is not a usable number. That row has no cost, and is not counted as $0.00.",
                sanitize_log_text(names.join(", "))
            ),
        );
    }
}

/// Draws the Cost body.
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
    let (reply, at) = match &state.kept.read {
        None => {
            toolbar(ui, ctx, state);
            ui.label(RichText::new("Reading the allocations\u{2026}").color(p.ink_2));
            return;
        }
        Some(QueryResult::Value(s)) => {
            let at = match s.freshness {
                Freshness::Snapshot { at } => Some(at),
                Freshness::Live | Freshness::Stale { .. } => None,
            };
            (s.value.clone(), at)
        }
        Some(QueryResult::Unsupported { reason }) => {
            let why = sanitize_log_text(reason.clone());
            return warn(ui, ctx, &format!("Cost is not available here: {why}."));
        }
        Some(QueryResult::Error(e)) => {
            let why = sanitize_log_text(e.to_string());
            return warn(ui, ctx, &format!("Cost could not be read: {why}."));
        }
    };
    if matches!(reply.source, CostSourceStatus::Reachable { .. }) {
        toolbar(ui, ctx, state);
    }
    if source_line(ui, ctx, &reply.source, reply.window, out) {
        return;
    }
    muted(
        ui,
        &p,
        "Allocations are read once, not watched; F5 reads them again.",
    );
    ui.add_space(4.0);
    summary(ui, ctx, &reply, at, out);
    ui.add_space(8.0);
    if let Some(k) = state.pane.key().cloned()
        && !reply.rows.iter().any(|r| key_of(reply.group, r) == k)
    {
        state.pane.close();
    }
    let open = state
        .pane
        .key()
        .and_then(|k| reply.rows.iter().find(|r| &key_of(reply.group, r) == k))
        .cloned();
    let Some(open) = open else {
        list(ui, &p, state, &reply, false);
        return;
    };
    let theme = ctx.theme;
    let split = side_pane::begin(ui, state.pane.mode());
    split.list_ui(ui, |ui| list(ui, &p, state, &reply, true));
    let window = reply.window;
    let event = split.pane_ui(ui, &theme, ("Cost", "Close details"), |ui| {
        pane(ui, ctx, window, &open, out);
    });
    if let Some(event) = event {
        state.pane.apply(event);
    }
}
