//! The `GitOps` applications list (`SCREENS["argo-apps"]` and `w29ListApps` in
//! `design/mock/index.html`, Wave 29): Argo CD Applications and `ApplicationSets` and Flux
//! Kustomizations and `HelmReleases` in one table, most urgent first, with summary tiles, a health
//! bar, counted facets, a card view, and the Sources and Projects modes ([`super::gitops_parts`]).
//! The Application side pane and page are [`super::argo_page`]; Flux rows open the Flux pane.
//!
//! The tick column and the toolbar's "Sync N applications" (Wave 15): ticks are kept while the
//! filter hides their rows and counted ("N selected, M hidden by the filter"), and the sync
//! covers every ticked application ([`OpsRequest::SyncMany`]). Only Applications not being
//! deleted can be ticked. On a protected context (rule A11) there is no bulk sync at all (owner
//! decision 2026-12-01): no tick column, no toolbar, one muted line instead.
//!
//! Wave 30: each row has its own Sync (Applications) or Reconcile (Kustomizations and
//! `HelmReleases`) through the same confirmation ([`super::gitops_acts`]); the Name, Project and
//! Activity headers sort ([`super::gitops_sort`]); without a readable Argo CD the Flux rows are
//! listed with one line saying why ([`super::gitops_head`]).
//!
//! Left out (listed in `docs/plans/wave-30.md`): Argo CD repository rows in Sources mode.

use super::a11;
use super::common::{self, Cell, ListPane, Row, Tone};
use super::gitops_acts as acts;
use super::gitops_head as head;
use super::gitops_parts as parts;
use super::gitops_sort as sort;
use super::{DetailKey, ListMode, OpsFeed, OpsRequest, Out, Sub};
use crate::screens::states;
use crate::shell::{ContentCtx, FilterSpec, matches_any};
use egui::{RichText, Ui};
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    ArgoAppRow, ArgoAppSetRow, ArgoProjectRow, FacetGroup, FluxRow, GitOpsItem, GitOpsKind,
    GitOpsSort, GitOpsSummary, OperatorFamily, QueryResult, Reported, gitops_items, in_view,
    project_summaries, sort_items, source_summaries,
};
use std::collections::BTreeSet;
use std::time::SystemTime;

/// Draws the screen.
#[expect(
    clippy::too_many_lines,
    reason = "the list's parts in the order drawn; the parts themselves live in gitops_parts"
)]
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let flux_here = head::flux_installed(feed);
    let absent = if flux_here {
        head::argo_presence_line(feed)
    } else {
        None
    };
    if absent.is_none() && common::gate(ui, ctx, feed, (OperatorFamily::ArgoCd, "Argo CD"), out) {
        return;
    }
    let listing = feed.argo.as_ref();
    let result = listing.and_then(|l| l.result);
    let started = listing.and_then(|l| l.started);
    let side = match absent {
        Some(line) => Some(head::ArgoSide::Line(line)),
        None => head::argo_from_watch(result, flux_here),
    };
    let argo_line = match &side {
        Some(head::ArgoSide::Line(line)) => Some(line.clone()),
        Some(head::ArgoSide::Rows(_)) | None => None,
    };
    let (sets, flux, mut gaps) = others(feed, argo_line.is_none());
    if argo_line.is_none() {
        ctx.set_reading_again(listing.and_then(|l| l.reading_again));
    }
    let argo_n = match &side {
        Some(head::ArgoSide::Rows(rows)) => Some(rows.len() + sets.len()),
        Some(head::ArgoSide::Line(_)) | None => None,
    };
    let flux_n = (flux_here && !feed.flux.is_empty()).then(|| gitops_items(&[], &[], &flux).len());
    head::freshness(ui, ctx, feed, (argo_n, flux_n), argo_line.is_some());
    ui.add_space(12.0);
    let theme = ctx.theme;
    let apps: &[ArgoAppRow] = match side {
        Some(head::ArgoSide::Rows(rows)) => rows,
        Some(head::ArgoSide::Line(line)) => {
            gaps.insert(0, line);
            &[]
        }
        None => {
            let Some(apps) = apps_or_state(ui, ctx, feed, (result, started)) else {
                return;
            };
            apps
        }
    };
    let pane_open = sub.pane.key().is_some();
    // With a pane open, the switch, tiles and bar stand in the list's column (`above`), so the
    // pane keeps the whole height beside it.
    if !pane_open || sub.mode != ListMode::Applications {
        let picked = parts::mode_switch(ui, sub.mode);
        pick_mode(sub, picked);
    }
    let items = gitops_items(apps, &sets, &flux);
    match sub.mode {
        ListMode::Sources => {
            // The Flux objects' gaps too: "Used by" counts only the objects read.
            let (sources, mut source_gaps) = sources_of(feed);
            source_gaps.extend(gaps.iter().cloned());
            let rows = source_summaries(&sources, &flux);
            parts::sources(ui, ctx, &rows, &source_gaps);
            return;
        }
        ListMode::Projects => {
            // The ApplicationSets' gaps too: each project counts only the sets read.
            let (projects, mut project_gaps) = projects_of(feed);
            project_gaps.extend(gaps.iter().cloned());
            let rows = project_summaries(&projects, &items);
            if let Some(name) = parts::projects(ui, ctx, &rows, &project_gaps) {
                sub.mode = ListMode::Applications;
                sub.tile = None;
                sub.picks.clear();
                sub.picks
                    .insert(FacetGroup::Project, std::iter::once(name).collect());
            }
            return;
        }
        ListMode::Applications => {}
    }
    if items.is_empty() {
        parts::gaps_line(ui, ctx, &gaps);
        let partial = states::is_partial(result);
        states::empty_in_scope(ui, &theme, "GitOps applications", partial);
        return;
    }
    let summary = GitOpsSummary::of(&items);
    let any_facet = sub.picks.values().any(|v| !v.is_empty());
    let mut asked = Asked::default();
    if !pane_open {
        parts::gaps_line(ui, ctx, &gaps);
        asked.tile = parts::tiles(ui, ctx, (sub.tile, any_facet), &summary);
        parts::health_bar(ui, ctx, &summary);
    }
    let mut ordered = items.clone();
    sort_items(&mut ordered, sub.sort);
    sub.header.arrow = sort::arrow(sub.sort);
    let shown = filter_field(ui, ctx, sub, &ordered);
    let bulk = !protected(feed);
    if !bulk {
        sub.ticks.clear();
    }
    let shown_apps: Vec<&ArgoAppRow> = shown.iter().filter_map(|i| app_of(apps, i)).collect();
    let ticks = Ticks::of(&mut sub.ticks, apps, &shown_apps);
    let gates = acts::gates(feed);
    let all: Vec<Row> = ordered
        .iter()
        .map(|i| row(ctx, i, apps, &sub.ticks, (bulk, &gates)))
        .collect();
    let rows: Vec<Row> = shown
        .iter()
        .map(|i| row(ctx, i, apps, &sub.ticks, (bulk, &gates)))
        .collect();
    let list = ListPane {
        id: "argo-apps",
        columns: columns(bulk),
        rows: &rows,
        labels: ("Application", "Close details"),
    };
    let mut page_state = std::mem::take(&mut sub.page);
    let mut picks = std::mem::take(&mut sub.picks);
    let flags = (sub.sort, sub.cards && !pane_open);
    let (tile, mode) = (sub.tile, sub.mode);
    let above = |ui: &mut Ui, ctx: &mut ContentCtx<'_>, asked: &mut Asked| {
        if pane_open {
            asked.mode = parts::mode_switch(ui, mode);
            parts::gaps_line(ui, ctx, &gaps);
            asked.tile = parts::tiles(ui, ctx, (tile, any_facet), &summary);
            parts::health_bar(ui, ctx, &summary);
        }
        let controls = controls(ui, ctx, feed, (&ticks, bulk), flags);
        asked.bar = controls.bar;
        asked.urgent = controls.urgent;
        asked.cards = controls.cards;
        unknown_banner(ui, ctx, apps);
        if shown.is_empty() {
            common::no_match(ui, ctx, ("application", "applications"), items.len());
        }
    };
    let mut draw_pane =
        |ui: &mut Ui, ctx: &mut ContentCtx<'_>, key: &str, expanded: bool, tab: &mut usize| {
            item_pane(
                ui,
                ctx,
                (key, expanded, tab),
                (apps, &sets, &mut page_state),
                feed,
                out,
            );
        };
    if pane_open {
        common::filtered_list_with_pane(
            ui,
            ctx,
            sub,
            (&list, &all),
            |ui, ctx| above(ui, ctx, &mut asked),
            &mut draw_pane,
        );
    } else {
        // Both columns end at the bottom of the window: each scrolls on its own, so no row is
        // ever out of reach below the fold.
        let room = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(FACETS, room),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(FACETS);
                    egui::ScrollArea::vertical()
                        .id_salt("gitops-facets")
                        .max_height(room)
                        .show(ui, |ui| parts::facets(ui, ctx, (&items, tile), &mut picks));
                },
            );
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(width, room),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_max_height(room);
                    if flags.1 {
                        above(ui, ctx, &mut asked);
                        asked.card = egui::ScrollArea::vertical()
                            .id_salt("gitops-cards")
                            .auto_shrink([false, false])
                            .show(ui, |ui| parts::cards(ui, ctx, &shown))
                            .inner;
                        return;
                    }
                    common::filtered_list_with_pane(
                        ui,
                        ctx,
                        sub,
                        (&list, &all),
                        |ui, ctx| above(ui, ctx, &mut asked),
                        &mut draw_pane,
                    );
                },
            );
        });
    }
    sub.page = page_state;
    sub.picks = picks;
    if asked.urgent {
        sub.sort = GitOpsSort::Urgency;
    }
    if let Some(sort) = sort::of_header(sub.header.clicked.take()) {
        sub.sort = sort;
    }
    if asked.cards {
        sub.cards = !sub.cards;
    }
    pick_mode(sub, asked.mode);
    match asked.tile {
        Some(parts::TileClick::ClearAll) => {
            sub.tile = None;
            sub.picks.clear();
        }
        Some(parts::TileClick::Set(tile)) => sub.tile = tile,
        None => {}
    }
    if let Some(key) = asked.card {
        sub.pane.select(key);
    }
    apply(asked.bar, sub, ticks, out);
    let pressed = sub.pressed.take();
    if let Some(ask) = pressed
        .and_then(|key| ordered.iter().find(|i| i.key() == key))
        .and_then(acts::ask)
    {
        out.push(Out::Ops(OpsRequest::Confirm(ask)));
    }
    common::muted(
        ui,
        &theme,
        "Health and sync come from each Application's status, written by the Argo CD \
         controller; Flux readiness from each object's Ready condition. KubeCortex AI shows them \
         as reported. Click a row for its details; double click for the full page.",
    );
}

/// The facet column's width.
const FACETS: f32 = 210.0;

/// What the controls above the list asked for this frame.
#[derive(Default)]
struct Asked {
    bar: Option<Bar>,
    urgent: bool,
    cards: bool,
    card: Option<String>,
    tile: Option<parts::TileClick>,
    mode: Option<ListMode>,
}

/// Switches to `picked`, closing any pane (its row is not in the other mode).
fn pick_mode(sub: &mut Sub, picked: Option<ListMode>) {
    if let Some(mode) = picked {
        sub.mode = mode;
        sub.pane = crate::screens::side_pane::Pane::default();
    }
}

/// The bulk toolbar (or the protected line), the sort switch and the view switch.
fn controls(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (ticks, bulk): (&Ticks, bool),
    (order, cards): (GitOpsSort, bool),
) -> Asked {
    let theme = ctx.theme;
    let mut asked = Asked {
        bar: bulk_bar(ui, ctx, feed, (ticks, bulk)),
        ..Asked::default()
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new(order.words()).color(theme.palette.ink_3));
        if order != GitOpsSort::Urgency
            && common::button(ui, &theme, ("", "Most urgent first"), false)
        {
            asked.urgent = true;
        }
        let view = if cards { "Table" } else { "Cards" };
        if common::button(ui, &theme, ("", view), false) {
            asked.cards = true;
        }
    });
    ui.add_space(8.0);
    asked
}

/// The `ApplicationSets` and the Flux Kustomizations and `HelmReleases` read for the list, and a
/// line for each read that has no rows to give (loading, refused, not installed).
fn others(feed: &OpsFeed<'_>, argo: bool) -> (Vec<ArgoAppSetRow>, Vec<FluxRow>, Vec<String>) {
    let mut gaps = Vec::new();
    // Without Argo CD, the one Argo CD line says it all: no ApplicationSet lines too.
    let sets_read = feed.argo_sets.as_ref().filter(|_| argo);
    let sets = match sets_read.map(|l| states::classify(l.result)) {
        None if !argo => Vec::new(),
        None => {
            gaps.push("ApplicationSets are not read on this screen.".to_owned());
            Vec::new()
        }
        Some(states::Body::Rows {
            rows,
            live,
            missing,
        }) => {
            if !live {
                gaps.push(STALE_SETS.to_owned());
            }
            if missing.is_some() {
                gaps.push("ApplicationSets: only part of the scope could be listed.".to_owned());
            }
            rows.to_vec()
        }
        Some(states::Body::Connecting) => {
            gaps.push("ApplicationSets: still reading.".to_owned());
            Vec::new()
        }
        Some(states::Body::Forbidden(e) | states::Body::Failed(e)) => {
            gaps.push(format!(
                "ApplicationSets could not be listed: {}",
                e.message
            ));
            Vec::new()
        }
        Some(states::Body::Unsupported(reason)) => {
            gaps.push(format!("ApplicationSets: {reason}"));
            Vec::new()
        }
    };
    let flux = if feed.flux.is_empty() {
        gaps.push("Flux is not read here, so no Flux object is listed.".to_owned());
        Vec::new()
    } else {
        let (rows, refusals, waiting) = super::flux::merged(feed);
        if waiting {
            gaps.push("Flux: still reading.".to_owned());
        }
        let stale = feed.flux.iter().any(|(_, l)| {
            matches!(
                states::classify(l.result),
                states::Body::Rows { live: false, .. }
            )
        });
        if stale {
            gaps.push(STALE_FLUX.to_owned());
        }
        gaps.extend(refusals.into_iter().map(|r| format!("Flux {r}")));
        rows.into_iter().cloned().collect()
    };
    (sets, flux, gaps)
}

/// Said when the `ApplicationSets`' watch has dropped: the rows are the last seen (rule A2).
const STALE_SETS: &str = "ApplicationSets: the watch dropped; these rows are the last state \
                          seen, not live.";

/// Said when a Flux watch has dropped: its rows are the last seen (rule A2).
const STALE_FLUX: &str = "Flux: a watch dropped; its rows are the last state seen, not live.";

/// The Flux sources read for the Sources mode, and what could not be read.
fn sources_of(feed: &OpsFeed<'_>) -> (Vec<FluxRow>, Vec<String>) {
    let mut rows = Vec::new();
    let mut gaps = Vec::new();
    if feed.flux_sources.is_empty() {
        gaps.push("Flux sources are not read here.".to_owned());
    }
    for (kind, listing) in &feed.flux_sources {
        match states::classify(listing.result) {
            states::Body::Rows {
                rows: r,
                live,
                missing,
            } => {
                if !live {
                    gaps.push(format!(
                        "{}: the watch dropped; these rows are the last state seen, not live.",
                        kind.kind_name()
                    ));
                }
                if missing.is_some() {
                    gaps.push(format!(
                        "{}: only part of the scope could be listed.",
                        kind.kind_name()
                    ));
                }
                rows.extend(r.iter().cloned());
            }
            states::Body::Connecting => gaps.push(format!("{}: still reading.", kind.kind_name())),
            states::Body::Forbidden(e) | states::Body::Failed(e) => {
                gaps.push(format!("{}: {}", kind.kind_name(), e.message));
            }
            states::Body::Unsupported(reason) => {
                gaps.push(format!("{}: {reason}", kind.kind_name()));
            }
        }
    }
    (rows, gaps)
}

/// The `AppProjects` read for the Projects mode, and what could not be read.
fn projects_of(feed: &OpsFeed<'_>) -> (Vec<ArgoProjectRow>, Vec<String>) {
    match feed
        .argo_projects
        .as_ref()
        .map(|l| states::classify(l.result))
    {
        None => (
            Vec::new(),
            vec!["AppProjects are not read on this screen.".to_owned()],
        ),
        Some(states::Body::Rows {
            rows,
            live,
            missing,
        }) => {
            let mut gaps = Vec::new();
            if !live {
                gaps.push(
                    "AppProjects: the watch dropped; these rows are the last state seen, not live."
                        .to_owned(),
                );
            }
            if missing.is_some() {
                gaps.push("AppProjects: only part of the scope could be listed.".to_owned());
            }
            (rows.to_vec(), gaps)
        }
        Some(states::Body::Connecting) => {
            (Vec::new(), vec!["AppProjects: still reading.".to_owned()])
        }
        Some(states::Body::Forbidden(e) | states::Body::Failed(e)) => (
            Vec::new(),
            vec![format!("AppProjects could not be listed: {}", e.message)],
        ),
        Some(states::Body::Unsupported(reason)) => {
            (Vec::new(), vec![format!("AppProjects: {reason}")])
        }
    }
}

/// The Application row behind an item, when it is one.
fn app_of<'a>(apps: &'a [ArgoAppRow], item: &GitOpsItem) -> Option<&'a ArgoAppRow> {
    match item.kind {
        GitOpsKind::Application => apps.iter().find(|a| key_of(a) == item.key()),
        GitOpsKind::ApplicationSet | GitOpsKind::Kustomization | GitOpsKind::HelmRelease => None,
    }
}

/// The pane of the row `key`: an Application's page, an `ApplicationSet`'s facts, or the Flux
/// object's pane.
fn item_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    (key, expanded, tab): (&str, bool, &mut usize),
    (apps, sets, page): (&[ArgoAppRow], &[ArgoAppSetRow], &mut super::PageState),
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    if let Some(app) = apps.iter().find(|a| key_of(a) == key) {
        out.push(Out::Ops(OpsRequest::Read(detail_key(app))));
        let detail = feed
            .argo_detail
            .as_ref()
            .filter(|d| *d.key == detail_key(app))
            .and_then(|d| d.result);
        super::argo_page::pane(ui, ctx, (app, detail), (expanded, tab, page), feed, out);
        return;
    }
    if let Some(set) = sets.iter().find(|s| {
        format!(
            "ApplicationSet/{}/{}",
            s.namespace.as_deref().unwrap_or(""),
            s.name
        ) == key
    }) {
        parts::set_pane(ui, ctx, set);
        return;
    }
    let flux = feed
        .flux
        .iter()
        .filter_map(|(_, l)| l.result)
        .filter_map(|r| match r {
            QueryResult::Value(snapshot) => Some(snapshot.value.iter()),
            QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
        })
        .flatten()
        .find(|r| super::flux::key_of(r) == key);
    if let Some(row) = flux {
        out.push(Out::Ops(OpsRequest::Read(super::flux::detail_key(row))));
        let detail = feed
            .flux_detail
            .as_ref()
            .filter(|d| *d.key == super::flux::detail_key(row))
            .and_then(|d| d.result);
        super::flux::pane(ui, ctx, (row, detail), expanded, feed, out);
    }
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

/// Draws the header filter and returns the objects it, the tile and the facets let through, in
/// the list's order. ↓ or Enter in the field moves to the first of them.
fn filter_field<'a>(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    items: &'a [GitOpsItem],
) -> Vec<&'a GitOpsItem> {
    let filter = ctx.filter().to_owned();
    let shown: Vec<&GitOpsItem> = items
        .iter()
        .filter(|i| in_view(i, sub.tile, &sub.picks) && matches(i, &filter))
        .collect();
    let spec = FilterSpec {
        noun: "applications",
        shown: shown.len(),
        total: items.len(),
        by_namespace: true,
        hint: Some("Filter by name, project, namespace or kind"),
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
            common::column("Name", None, false),
            common::column("Project", Some(110.0), true),
            common::column("Sync", Some(150.0), false),
            common::column("Health", Some(150.0), false),
            common::column("Source", Some(200.0), true),
            common::column("Activity", Some(200.0), true),
            common::column("", Some(40.0), false),
        ])
        .collect()
}

/// Whether the header filter lets `item` through: its name, its project, the namespace it
/// deploys to or its kind (the mock's `lfAny(i.n, i.proj, i.dest, i.kind)`). An Application's
/// own namespace is not matched: every Application lives in Argo CD's namespace, so it would
/// match every row.
pub(super) fn matches(item: &GitOpsItem, filter: &str) -> bool {
    let fields = [
        Some(item.name.as_str()),
        item.project.as_deref(),
        item.destination.as_deref(),
        Some(item.kind.label()),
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

fn row(
    ctx: &ContentCtx<'_>,
    item: &GitOpsItem,
    apps: &[ArgoAppRow],
    ticks: &BTreeSet<String>,
    (bulk, gates): (bool, &acts::Gates),
) -> Row {
    let key = item.key();
    // Only an Application that is not being deleted can be synced with others.
    let tick = bulk.then(|| match app_of(apps, item) {
        Some(app) if app.deleting.is_none() => {
            Cell::Tick(ticks.contains(&key), format!("Select {}", app.name))
        }
        Some(_) | None => Cell::Text(String::new()),
    });
    let [sync, health] = parts::status_cells(item);
    Row {
        cells: tick
            .into_iter()
            .chain([
                Cell::NameSub(item.name.clone(), parts::kind_line(item)),
                Cell::Text(item.project.clone().unwrap_or_else(|| "—".to_owned())),
                sync,
                health,
                Cell::Text(parts::source_words(item)),
                Cell::Muted(parts::activity_words(item, ctx.view.now)),
                acts::cell(item, gates),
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
