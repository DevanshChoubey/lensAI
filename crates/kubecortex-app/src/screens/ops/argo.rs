//! Argo CD applications (`SCREENS["argo-apps"]`, `argoBody` and `PANE_DETAIL["argo-apps"]` in
//! `design/mock/index.html`): the list from `Api::watch_argo_apps`, the side pane, and the full
//! details (two fact columns, Resources and History) when it is expanded. Sync is an
//! [`OpsAsk::ArgoSync`]; the dialog shows the engine's dry run and warnings.
//!
//! The tick column and the toolbar's "Sync N applications" (Wave 15): ticks are kept while the
//! filter hides their rows and counted ("N selected, M hidden by the filter"), and the sync
//! covers every ticked application ([`OpsRequest::SyncMany`]). On a protected context (rule A11)
//! there is no bulk sync at all (owner decision 2026-12-01): no tick column, no toolbar, one
//! muted line instead; each application's own Sync stays.
//!
//! Left out (listed in the report): Refresh and Hard refresh (the mock draws none of them on this
//! screen's rows).

use super::a11;
use super::common::{self, Cell, ListPane, Row, Tone};
use super::{DetailKey, OpsFeed, OpsRequest, Out, Sub, words};
use crate::screens::states;
use crate::shell::{ContentCtx, FilterSpec, matches_any};
use egui::{RichText, Ui};
use kubecortex_api::ChangeKind;
use kubecortex_core::{ArgoAppRow, OperatorFamily, QueryResult, Reported};
use std::collections::BTreeSet;
use std::time::SystemTime;

const ICON: &str = egui_phosphor::regular::GIT_BRANCH;

/// Draws the screen.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    if common::gate(ui, ctx, feed, (OperatorFamily::ArgoCd, "Argo CD"), out) {
        return;
    }
    let listing = feed.argo.as_ref();
    let result = listing.and_then(|l| l.result);
    ctx.set_reading_again(listing.and_then(|l| l.reading_again));
    ctx.list_freshness_line(
        ui,
        result,
        ("application", "applications"),
        listing.and_then(|l| l.started),
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let started = listing.and_then(|l| l.started);
    let Some(apps) = apps_or_state(ui, ctx, feed, (result, started)) else {
        return;
    };
    if apps.is_empty() {
        let partial = states::is_partial(result);
        states::empty_in_scope(ui, &theme, "Argo CD applications", partial);
        return;
    }
    let shown = filter_field(ui, ctx, sub, apps);
    let bulk = !protected(feed);
    let (ticks, all, rows) = table_rows(ctx, &mut sub.ticks, (apps, &shown), bulk);
    let mut bar = None;
    let list = ListPane {
        id: "argo-apps",
        columns: columns(bulk),
        rows: &rows,
        labels: ("Application", "Close details"),
    };
    let mut page = std::mem::take(&mut sub.page);
    common::filtered_list_with_pane(
        ui,
        ctx,
        sub,
        (&list, &all),
        |ui, ctx| {
            bar = bulk_bar(ui, ctx, feed, (&ticks, bulk));
            // The notice names every application it is about, shown or hidden by the filter.
            unknown_banner(ui, ctx, apps);
            if shown.is_empty() {
                common::no_match(ui, ctx, ("application", "applications"), apps.len());
            }
        },
        |ui, ctx, key, expanded, tab| {
            let Some(app) = apps.iter().find(|a| key_of(a) == key) else {
                return;
            };
            out.push(Out::Ops(OpsRequest::Read(detail_key(app))));
            let detail = feed
                .argo_detail
                .as_ref()
                .filter(|d| *d.key == detail_key(app))
                .and_then(|d| d.result);
            super::argo_page::pane(
                ui,
                ctx,
                (app, detail),
                (expanded, tab, &mut page),
                feed,
                out,
            );
        },
    );
    sub.page = page;
    apply(bar, sub, ticks, out);
    common::muted(
        ui,
        &theme,
        "Health and sync come from each Application's status, written by the Argo CD \
         controller. KubeCortex AI shows them as reported. Click a row for its details; double click \
         for the full page.",
    );
}

/// The applications to draw, or `None` after drawing the loading, failed or unsupported state.
fn apps_or_state<'a>(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (result, since): (Option<&'a QueryResult<Vec<ArgoAppRow>>>, Option<SystemTime>),
) -> Option<&'a [ArgoAppRow]> {
    let theme = ctx.theme;
    let name = ctx.context().map_or("this context", |c| c.name.as_str());
    match states::classify(result) {
        states::Body::Connecting => {
            let title = ("Argo CD applications", name);
            states::loading(ui, &theme, title, &columns(!protected(feed)), since);
            None
        }
        states::Body::Forbidden(error) if ctx.view.scope.names().len() > 1 => {
            states::refused(ui, ctx, "Argo CD applications", error);
            None
        }
        states::Body::Forbidden(error) | states::Body::Failed(error) => {
            states::failed(ui, &theme, "Argo CD applications", name, error);
            None
        }
        states::Body::Unsupported(reason) => {
            states::unsupported(ui, &theme, "Argo CD applications", reason);
            None
        }
        states::Body::Rows { rows, .. } => Some(rows),
    }
}

/// The line in place of the bulk toolbar on a protected context (the mock's `prod-bulk` line).
const NO_BULK: &str = "Sync several at once: not offered on production. Sync each application on \
                       its own; each asks for its name typed.";

/// The ticks read against the list, then every row and the rows shown. On a protected context
/// (`bulk` false) there are no ticks, since nothing could use them, and no tick column.
fn table_rows(
    ctx: &ContentCtx<'_>,
    ticks: &mut BTreeSet<String>,
    (apps, shown): (&[ArgoAppRow], &[&ArgoAppRow]),
    bulk: bool,
) -> (Ticks, Vec<Row>, Vec<Row>) {
    if !bulk {
        ticks.clear();
    }
    let read = Ticks::of(ticks, apps, shown);
    let all = apps.iter().map(|a| row(ctx, a, ticks, bulk)).collect();
    let rows = shown.iter().map(|a| row(ctx, a, ticks, bulk)).collect();
    (read, all, rows)
}

/// The bulk toolbar, or on a protected context the line in its place (no toolbar at all).
fn bulk_bar(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (ticks, bulk): (&Ticks, bool),
) -> Option<Bar> {
    if bulk {
        return toolbar(ui, ctx, feed, ticks);
    }
    common::muted(ui, &ctx.theme, NO_BULK);
    ui.add_space(8.0);
    None
}

/// Whether the open context is protected (rule A11), read as the banner reads it. With no Api
/// handed over (tests of the drawing alone) it is not.
fn protected(feed: &OpsFeed<'_>) -> bool {
    feed.api
        .is_some_and(|(api, context)| api.is_production(context))
}

/// The ticked applications, in the list's order, and how many of them the filter hides.
struct Ticks {
    /// `(namespace, name)` of each ticked application.
    apps: Vec<(String, String)>,
    hidden: usize,
}

impl Ticks {
    /// Reads the ticks against the list. A tick whose application left the list is dropped: it
    /// can no longer be synced.
    fn of(ticks: &mut BTreeSet<String>, apps: &[ArgoAppRow], shown: &[&ArgoAppRow]) -> Self {
        ticks.retain(|k| apps.iter().any(|a| key_of(a) == *k));
        let ticked: Vec<&ArgoAppRow> = apps.iter().filter(|a| ticks.contains(&key_of(a))).collect();
        let hidden = ticked
            .iter()
            .filter(|a| !shown.iter().any(|s| key_of(s) == key_of(a)))
            .count();
        Self {
            apps: ticked
                .iter()
                .map(|a| (a.namespace.clone().unwrap_or_default(), a.name.clone()))
                .collect(),
            hidden,
        }
    }
}

/// The width the toolbar's words and buttons need on one line.
const BAR_LINE: f32 = 500.0;

/// What the toolbar asked for.
#[derive(Clone, Copy)]
enum Bar {
    Sync,
    Clear,
}

/// The bulk toolbar (the mock's `bar`): how many are ticked and how many of those the filter
/// hides, "Sync N applications" (gated like Sync, rule A11) and Clear.
fn toolbar(ui: &mut Ui, ctx: &ContentCtx<'_>, feed: &OpsFeed<'_>, ticks: &Ticks) -> Option<Bar> {
    let theme = ctx.theme;
    let n = ticks.apps.len();
    let said = match (n, ticks.hidden) {
        (0, _) => "Tick applications to sync several at once".to_owned(),
        (n, 0) => format!("{n} selected"),
        (n, hidden) => format!("{n} selected, {hidden} hidden by the filter"),
    };
    let label = match n {
        0 => "Sync applications".to_owned(),
        1 => "Sync 1 application".to_owned(),
        n => format!("Sync {n} applications"),
    };
    let name = format!("{n} applications");
    let namespace = common_namespace(&ticks.apps);
    let mut asked = None;
    let said = RichText::new(said).color(theme.palette.ink_3);
    // Beside a pane the words stand over the buttons: the buttons would reach into the pane.
    let narrow = ui.available_width() < BAR_LINE;
    if narrow {
        ui.label(said.clone());
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if !narrow {
            ui.label(said);
        }
        let sync = a11::Action {
            kind: ChangeKind::ArgoSync,
            target: (namespace, "Application", &name),
            button: (egui_phosphor::regular::ARROWS_CLOCKWISE, &label),
            primary: false,
        };
        if ui
            .add_enabled_ui(n > 0, |ui| a11::action(ui, ctx, feed, &sync))
            .inner
        {
            asked = Some(Bar::Sync);
        }
        if n > 0 && common::button(ui, &theme, ("", "Clear"), false) {
            asked = Some(Bar::Clear);
        }
    });
    ui.add_space(8.0);
    asked
}

/// Does what the toolbar asked: the bulk sync goes to the app; Clear drops every tick.
fn apply(bar: Option<Bar>, sub: &mut Sub, ticks: Ticks, out: &mut Vec<Out>) {
    match bar {
        Some(Bar::Sync) => out.push(Out::Ops(OpsRequest::SyncMany(ticks.apps))),
        Some(Bar::Clear) => sub.ticks.clear(),
        None => {}
    }
}

/// The namespace every ticked application shares, or words that say they differ (never `None`,
/// which would read as cluster-scoped).
fn common_namespace(apps: &[(String, String)]) -> Option<&str> {
    let first = apps.first().map(|(ns, _)| ns.as_str())?;
    Some(if apps.iter().all(|(ns, _)| ns == first) {
        first
    } else {
        "several"
    })
}

/// Draws the header filter and returns the applications it lets through. ↓ or Enter in the
/// field moves to the first of them.
fn filter_field<'a>(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    apps: &'a [ArgoAppRow],
) -> Vec<&'a ArgoAppRow> {
    let filter = ctx.filter().to_owned();
    let shown: Vec<&ArgoAppRow> = apps.iter().filter(|a| matches(a, &filter)).collect();
    let spec = FilterSpec {
        noun: "applications",
        shown: shown.len(),
        total: apps.len(),
        by_namespace: true,
        hint: Some("Filter by name, project or namespace"),
        to_rows: true,
    };
    if ctx.filter_field(ui, &spec) {
        sub.keys.step += 1;
    }
    shown
}

/// The list's columns, in the mock's order; the tick column only with the bulk sync.
fn columns(bulk: bool) -> Vec<crate::screens::table::Column> {
    let tick = bulk.then(|| common::column("", Some(38.0), false));
    tick.into_iter()
        .chain([
            common::column("Application", None, false),
            common::column("Health", Some(150.0), false),
            common::column("Sync", Some(120.0), false),
            common::column("Destination", Some(170.0), true),
            common::column("Git revision", Some(120.0), true),
            common::column("Last sync", Some(90.0), false),
        ])
        .collect()
}

/// Whether the header filter lets `app` through: its name, its project or the namespace it
/// deploys to (the mock's `lfAny(a.n, a.proj, a.dest)`). Its own namespace is not matched: every
/// Application lives in Argo CD's namespace, so it would match every row.
pub(super) fn matches(app: &ArgoAppRow, filter: &str) -> bool {
    let fields = [
        Some(app.name.as_str()),
        app.project.as_deref(),
        app.destination.namespace.as_deref(),
    ];
    matches_any(filter, fields.into_iter().flatten())
}

/// The list key of an application.
pub(super) fn key_of(app: &ArgoAppRow) -> String {
    format!("{}/{}", app.namespace.as_deref().unwrap_or(""), app.name)
}

fn detail_key(app: &ArgoAppRow) -> DetailKey {
    DetailKey::Argo {
        namespace: app.namespace.clone().unwrap_or_default(),
        name: app.name.clone(),
        version: app.resource_version.clone(),
    }
}

fn row(ctx: &ContentCtx<'_>, a: &ArgoAppRow, ticks: &BTreeSet<String>, bulk: bool) -> Row {
    let (ht, hl) = words::health(&a.health);
    let (st, sl) = words::sync(&a.sync);
    let key = key_of(a);
    let tick = bulk.then(|| Cell::Tick(ticks.contains(&key), format!("Select {}", a.name)));
    Row {
        cells: tick
            .into_iter()
            .chain([
                Cell::Name(a.name.clone()),
                Cell::Pill(ht, hl),
                Cell::Pill(st, sl),
                Cell::Text(destination(a)),
                Cell::Text(
                    a.git_revision
                        .clone()
                        .unwrap_or_else(|| "not set".to_owned()),
                ),
                Cell::Muted(common::ago(a.last_sync, ctx.view.now, "never")),
            ])
            .collect(),
        key,
    }
}

pub(super) fn destination(a: &ArgoAppRow) -> String {
    let d = &a.destination;
    let cluster = d
        .name
        .clone()
        .or_else(|| d.server.clone())
        .unwrap_or_else(|| "not set".to_owned());
    match &d.namespace {
        Some(ns) => format!("{cluster}, {ns}"),
        None => cluster,
    }
}

/// The notice for values the app does not know: each one named, never counted as healthy.
fn unknown_banner(ui: &mut Ui, ctx: &ContentCtx<'_>, apps: &[ArgoAppRow]) {
    let mut lines = Vec::new();
    for a in apps {
        if let Reported::Unsupported { reason } = &a.health {
            lines.push(format!("{} reports health: {reason}.", a.name));
        }
        if let Reported::Unsupported { reason } = &a.sync {
            lines.push(format!("{} reports sync: {reason}.", a.name));
        }
    }
    if lines.is_empty() {
        return;
    }
    lines.push(
        "It is shown as reported and never mapped to a colour or counted as healthy.".to_owned(),
    );
    common::notice(
        ui,
        &ctx.theme,
        Tone::Warn,
        "An application reports a value this version does not know",
        &lines,
    );
}
