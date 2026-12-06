//! The parts of the `GitOps` applications list (Wave 29, `w29ListApps` and its neighbours in
//! `design/mock/index.html`): the mode switch, the summary tiles, the health bar, the facet
//! column, the card view, the `ApplicationSet` pane, and the Sources and Projects modes. Every
//! figure comes from `kubecortex_core` (rule C5); this module only draws it.

use super::ListMode;
use super::common::Tone;
use super::common::{self, Cell, Row};
use crate::screens::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use crate::theme::Palette;
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Sense, Ui, vec2};
use kubecortex_core::{
    ArgoAppSetRow, ArgoHealth, ArgoSync, FacetPicks, FluxState, GitOpsCell, GitOpsItem, GitOpsKind,
    GitOpsSummary, HealthSegment, Lifecycle, ProjectSummary, SourceSummary, SummaryTile,
    facet_counts,
};

/// The Applications, Sources and Projects switch (the mock's `w29ModeSeg`). Returns the mode
/// picked, if another one was.
pub(super) fn mode_switch(ui: &mut Ui, mode: ListMode) -> Option<ListMode> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (each, label) in [
            (ListMode::Applications, "Applications"),
            (ListMode::Sources, "Sources"),
            (ListMode::Projects, "Projects"),
        ] {
            if ui.selectable_label(mode == each, label).clicked() && mode != each {
                picked = Some(each);
            }
        }
    });
    ui.add_space(10.0);
    picked
}

/// What a click on a summary tile asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TileClick {
    /// All: clear the tile and every facet.
    ClearAll,
    /// Filter by this tile, or clear it when it was the one picked (`None`).
    Set(Option<SummaryTile>),
}

/// The summary tiles (the mock's `w29Tiles`): each a count over the whole list; a click filters
/// by it, a second click clears it. All clears every filter. Returns the click.
pub(super) fn tiles(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (picked, any_facet): (Option<SummaryTile>, bool),
    summary: &GitOpsSummary,
) -> Option<TileClick> {
    let p = ctx.theme.palette;
    let mut click = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for tile in SummaryTile::ALL {
            let n = summary.tile(tile);
            let on = match tile {
                SummaryTile::All => picked.is_none() && !any_facet,
                SummaryTile::OutOfSync
                | SummaryTile::DegradedOrFailing
                | SummaryTile::Suspended
                | SummaryTile::Progressing => picked == Some(tile),
            };
            let tone = match tile {
                SummaryTile::All => p.ink,
                SummaryTile::OutOfSync | SummaryTile::Progressing => p.warn,
                SummaryTile::DegradedOrFailing => p.bad,
                SummaryTile::Suspended => p.ink_3,
            };
            let text = RichText::new(format!("{n}\n{}", tile.label())).color(tone);
            let button = egui::Button::new(text)
                .selected(on)
                .min_size(vec2(120.0, 44.0));
            if ui.add(button).clicked() {
                click = Some(match tile {
                    SummaryTile::All => TileClick::ClearAll,
                    SummaryTile::OutOfSync
                    | SummaryTile::DegradedOrFailing
                    | SummaryTile::Suspended
                    | SummaryTile::Progressing => TileClick::Set((!on).then_some(tile)),
                });
            }
        }
    });
    ui.add_space(8.0);
    click
}

/// A segment's colour: known values in their tone, unknown and no value neutral and apart.
fn segment_colour(p: &Palette, segment: &HealthSegment) -> Color32 {
    match segment {
        HealthSegment::Healthy => p.ok,
        HealthSegment::FluxReady => p.ok.gamma_multiply(0.6),
        HealthSegment::Progressing => p.warn,
        HealthSegment::FluxReconciling => p.warn.gamma_multiply(0.6),
        HealthSegment::Degraded => p.bad,
        HealthSegment::FluxFailing => p.bad.gamma_multiply(0.65),
        HealthSegment::Missing => p.warn.gamma_multiply(0.4),
        HealthSegment::Suspended | HealthSegment::FluxSuspended => p.ink_3,
        HealthSegment::Terminating => p.ink_2,
        HealthSegment::Unknown => p.line_2,
        HealthSegment::NoValue => p.sheet_3,
        HealthSegment::Unsupported(_) => p.line,
    }
}

/// The health bar and its legend (the mock's `w29Bar`): one segment per value with its count;
/// an unknown, unsupported or missing value is its own segment, never part of Healthy.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
#[expect(
    clippy::cast_precision_loss,
    reason = "counts of objects in one list, far below 2^24"
)]
pub(super) fn health_bar(ui: &mut Ui, ctx: &ContentCtx<'_>, summary: &GitOpsSummary) {
    let p = ctx.theme.palette;
    let total: u32 = summary.segments.iter().map(|(_, n)| n).sum();
    if total == 0 {
        return;
    }
    let width = ui.available_width().min(900.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 8.0), Sense::hover());
    let mut x = rect.left();
    for (segment, n) in &summary.segments {
        let w = rect.width() * (*n as f32) / (total as f32);
        let part = egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2(w, rect.height()));
        ui.painter()
            .rect_filled(part, CornerRadius::ZERO, segment_colour(&p, segment));
        x += w;
    }
    ui.add_space(4.0);
    // One wrapped row: a nested horizontal would take the whole width and push the list wider
    // than its column.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (segment, n) in &summary.segments {
            ui.label(RichText::new("■").color(segment_colour(&p, segment)));
            ui.label(
                RichText::new(format!("{} {n}", segment.label()))
                    .size(12.0)
                    .color(p.ink_2),
            );
            ui.add_space(8.0);
        }
    });
    ui.add_space(10.0);
}

/// The facet column (the mock's `w29Facets`): every value with its count over what the tile and
/// the other groups let through; ticking values filters (AND across groups, OR within).
pub(super) fn facets(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (items, tile): (&[GitOpsItem], Option<SummaryTile>),
    picks: &mut FacetPicks,
) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Filters").strong().color(p.ink_2));
        if picks.values().any(|v| !v.is_empty()) && ui.small_button("Clear").clicked() {
            picks.clear();
        }
    });
    for facet in facet_counts(items, tile, picks) {
        ui.add_space(6.0);
        ui.label(RichText::new(facet.group.label()).size(11.0).color(p.ink_3));
        for (value, n) in facet.values {
            let on = picks.get(&facet.group).is_some_and(|s| s.contains(&value));
            if crate::tick::tick(ui, &p, on, &format!("{value} ({n})")) {
                let set = picks.entry(facet.group).or_default();
                if on {
                    set.remove(&value);
                } else {
                    set.insert(value);
                }
            }
        }
    }
}

/// The row's kind line: tool, kind and where it is (the mock's `w29KindLine`).
pub(super) fn kind_line(item: &GitOpsItem) -> String {
    let tool = item.tool().label();
    match item.kind {
        GitOpsKind::Application => {
            let mut out = format!("{tool} · Application");
            if let Some(project) = &item.project {
                out.push_str(" · ");
                out.push_str(project);
            }
            if let Some(parent) = &item.parent {
                out.push_str(" · in ");
                out.push_str(parent);
            }
            out
        }
        GitOpsKind::ApplicationSet => format!("{tool} · ApplicationSet"),
        GitOpsKind::Kustomization | GitOpsKind::HelmRelease => format!(
            "{tool} · {} · {}",
            item.kind.label(),
            item.namespace.as_deref().unwrap_or("")
        ),
    }
}

/// The Sync cell: Argo CD's sync, or Flux readiness, or why there is none.
pub(super) fn sync_pill(item: &GitOpsItem) -> (PillTone, String) {
    if item.lifecycle == Lifecycle::Terminating {
        return (PillTone::Idle, "Hidden while being deleted".to_owned());
    }
    match item.kind {
        GitOpsKind::Kustomization | GitOpsKind::HelmRelease => flux_pill(&item.flux),
        GitOpsKind::ApplicationSet => (PillTone::Idle, "No sync of its own".to_owned()),
        GitOpsKind::Application => match &item.sync {
            GitOpsCell::Value(s) => (
                match s {
                    ArgoSync::Synced => PillTone::Ok,
                    ArgoSync::OutOfSync => PillTone::Warn,
                    ArgoSync::Unknown => PillTone::Idle,
                },
                s.as_str().to_owned(),
            ),
            other @ (GitOpsCell::Unsupported(_)
            | GitOpsCell::NotRecorded
            | GitOpsCell::NotApplicable) => cell_words(other),
        },
    }
}

/// The Health cell: Argo CD's health as the controller reported it, or why there is none.
pub(super) fn health_pill(item: &GitOpsItem) -> (PillTone, String) {
    if item.lifecycle == Lifecycle::Terminating {
        return (PillTone::Idle, "Hidden while being deleted".to_owned());
    }
    match item.kind {
        GitOpsKind::Kustomization | GitOpsKind::HelmRelease => {
            (PillTone::Idle, "Flux reports readiness".to_owned())
        }
        GitOpsKind::ApplicationSet => (PillTone::Idle, "No health of its own".to_owned()),
        GitOpsKind::Application => match &item.health {
            GitOpsCell::Value(h) => (
                match h {
                    ArgoHealth::Healthy => PillTone::Ok,
                    ArgoHealth::Progressing | ArgoHealth::Missing => PillTone::Warn,
                    ArgoHealth::Degraded => PillTone::Bad,
                    ArgoHealth::Suspended | ArgoHealth::Unknown => PillTone::Idle,
                },
                h.as_str().to_owned(),
            ),
            other @ (GitOpsCell::Unsupported(_)
            | GitOpsCell::NotRecorded
            | GitOpsCell::NotApplicable) => cell_words(other),
        },
    }
}

fn flux_pill(cell: &GitOpsCell<FluxState>) -> (PillTone, String) {
    match cell {
        GitOpsCell::Value(state) => (
            match state {
                FluxState::Ready => PillTone::Ok,
                FluxState::Failing => PillTone::Bad,
                FluxState::Reconciling => PillTone::Warn,
                FluxState::Suspended | FluxState::NoCondition => PillTone::Idle,
            },
            state.label().to_owned(),
        ),
        other @ (GitOpsCell::Unsupported(_)
        | GitOpsCell::NotRecorded
        | GitOpsCell::NotApplicable) => cell_words(other),
    }
}

/// Words for a cell with no value of its own.
fn cell_words<T>(cell: &GitOpsCell<T>) -> (PillTone, String) {
    match cell {
        GitOpsCell::Value(_) => (PillTone::Idle, String::new()),
        GitOpsCell::Unsupported(reason) => (PillTone::Idle, super::words::unsupported(reason)),
        GitOpsCell::NotRecorded => (PillTone::Idle, "not recorded".to_owned()),
        GitOpsCell::NotApplicable => (PillTone::Idle, "—".to_owned()),
    }
}

/// The Source cell: repository, then revision and path.
pub(super) fn source_words(item: &GitOpsItem) -> String {
    let s = &item.source;
    let repo = s.repo.as_deref().unwrap_or("not set");
    let mut out = repo.replace("https://", "");
    if let Some(more) = s.more {
        out.push_str(" (+");
        out.push_str(&more.to_string());
        out.push_str(" more)");
    }
    let rest: Vec<&str> = [s.revision.as_deref(), s.path.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    if !rest.is_empty() {
        out.push_str(" · ");
        out.push_str(&rest.join(" · "));
    }
    out
}

/// The Activity cell (the mock's `w29ActText`).
pub(super) fn activity_words(item: &GitOpsItem, now: std::time::SystemTime) -> String {
    let words = item.activity.kind.words();
    match item.activity.at {
        Some(at) => format!("{words} · {}", common::ago(Some(at), now, "")),
        None => words,
    }
}

/// The badges after the name: "Sync failed" on an Argo CD row whose last operation failed,
/// whatever its sync says, and "Terminating".
pub(super) fn badges(item: &GitOpsItem) -> Vec<(PillTone, String)> {
    let mut out = Vec::new();
    if item.sync_failed && item.kind == GitOpsKind::Application {
        out.push((PillTone::Bad, "Sync failed".to_owned()));
    }
    if item.lifecycle == Lifecycle::Terminating {
        out.push((PillTone::Warn, "Terminating".to_owned()));
    }
    out
}

/// The status cells of a row: Sync, with any badge, then Health.
pub(super) fn status_cells(item: &GitOpsItem) -> [Cell; 2] {
    let (st, sl) = sync_pill(item);
    let mut sync = vec![(st, sl)];
    sync.extend(badges(item));
    let (ht, hl) = health_pill(item);
    [Cell::Pills(sync), Cell::Pill(ht, hl)]
}

/// The card view (the mock's `aview=grid`): one card per object; a click opens its pane. Returns
/// the key clicked.
pub(super) fn cards(ui: &mut Ui, ctx: &ContentCtx<'_>, items: &[&GitOpsItem]) -> Option<String> {
    let p = ctx.theme.palette;
    let mut clicked = None;
    let width = 300.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
        for item in items {
            let response = Frame::new()
                .fill(p.sheet)
                .stroke(egui::Stroke::new(1.0, p.line))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.label(RichText::new(&item.name).strong().color(p.ink));
                    ui.label(RichText::new(kind_line(item)).size(12.0).color(p.ink_3));
                    ui.horizontal_wrapped(|ui| {
                        let (st, sl) = sync_pill(item);
                        pill(ui, &p, st, &sl);
                        let (ht, hl) = health_pill(item);
                        pill(ui, &p, ht, &hl);
                        for (tone, words) in badges(item) {
                            pill(ui, &p, tone, &words);
                        }
                    });
                    let project = item.project.as_deref().unwrap_or("—");
                    ui.label(RichText::new(format!("Project: {project}")).size(12.0));
                    ui.label(RichText::new(format!("Source: {}", source_words(item))).size(12.0));
                    ui.label(
                        RichText::new(format!("Activity: {}", activity_words(item, ctx.view.now)))
                            .size(12.0),
                    );
                })
                .response;
            if ui
                .interact(response.rect, ui.id().with(item.key()), Sense::click())
                .clicked()
            {
                clicked = Some(item.key());
            }
        }
    });
    clicked
}

/// The pane of an `ApplicationSet`: what generates it and how many applications it made. It has
/// no health or sync of its own.
pub(super) fn set_pane(ui: &mut Ui, ctx: &ContentCtx<'_>, set: &ArgoAppSetRow) {
    let theme = ctx.theme;
    let ns = set.namespace.as_deref().unwrap_or("");
    common::head(
        ui,
        ctx,
        (
            egui_phosphor::regular::STACK,
            &format!("ApplicationSet in {ns}"),
            &set.name,
        ),
        |ui| {
            common::muted(
                ui,
                &theme,
                "An ApplicationSet has no health or sync of its own; see the applications it \
                 generates.",
            );
        },
        |_| {},
    );
    let generated = set
        .applications
        .map_or_else(|| "not reported".to_owned(), |n| n.to_string());
    let mut facts = vec![
        (
            "Generators",
            if set.generators.is_empty() {
                "none".to_owned()
            } else {
                set.generators.join(", ")
            },
        ),
        (
            "Template project",
            set.template_project
                .clone()
                .unwrap_or_else(|| "not set".to_owned()),
        ),
        ("Applications", generated),
    ];
    if let Some(error) = &set.error {
        facts.push(("Error", error.clone()));
    }
    common::section(ui, &theme, |ui| common::facts(ui, &theme, "appset", &facts));
    if !set.conditions.is_empty() {
        common::section(ui, &theme, |ui| {
            common::heading(ui, &theme, "Conditions");
            for c in &set.conditions {
                let status = c.status.as_deref().unwrap_or("");
                let message = c.message.as_deref().unwrap_or("");
                common::line(ui, &theme, &format!("{} {status}: {message}", c.kind));
            }
        });
    }
}

/// The Sources mode (the mock's `w29ListSources`): the Flux sources with their fetch state.
pub(super) fn sources(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    rows: &[SourceSummary],
    gaps: &[String],
) {
    let theme = ctx.theme;
    gaps_line(ui, ctx, gaps);
    common::muted(
        ui,
        &theme,
        "Argo CD repositories are not listed: Argo CD keeps repository state in its API server, \
         not in a resource KubeCortex AI reads.",
    );
    ui.add_space(8.0);
    if rows.is_empty() {
        common::muted(ui, &theme, "No Flux source was read in this scope.");
        return;
    }
    let table: Vec<Row> = rows
        .iter()
        .map(|s| {
            let (tone, state) = match &s.state {
                GitOpsCell::Value(FluxState::Ready) => (PillTone::Ok, "Fetched".to_owned()),
                GitOpsCell::Value(FluxState::Failing) => (PillTone::Bad, "Failing".to_owned()),
                GitOpsCell::Value(other) => (PillTone::Idle, other.label().to_owned()),
                other @ (GitOpsCell::Unsupported(_)
                | GitOpsCell::NotRecorded
                | GitOpsCell::NotApplicable) => cell_words(other),
            };
            Row {
                key: format!("{}/{}", s.kind.kind_name(), s.name),
                cells: vec![
                    Cell::NameSub(
                        s.name.clone(),
                        format!(
                            "Flux · {} · {}",
                            s.kind.kind_name(),
                            s.namespace.as_deref().unwrap_or("")
                        ),
                    ),
                    Cell::Text(s.url.clone().unwrap_or_else(|| "not set".to_owned())),
                    Cell::Pill(tone, state),
                    Cell::Text(
                        s.revision
                            .clone()
                            .unwrap_or_else(|| "not reported".to_owned()),
                    ),
                    Cell::Muted(common::ago(s.fetched_since, ctx.view.now, "not reported")),
                    Cell::Muted(s.interval.clone().unwrap_or_else(|| "not set".to_owned())),
                    Cell::Text(if s.used_by.is_empty() {
                        "none read".to_owned()
                    } else {
                        s.used_by.join(", ")
                    }),
                ],
            }
        })
        .collect();
    let columns = vec![
        common::column("Source", None, false),
        common::column("URL", Some(240.0), false),
        common::column("Fetch", Some(110.0), false),
        common::column("Last fetched revision", Some(260.0), false),
        common::column("Changed", Some(90.0), true),
        common::column("Every", Some(70.0), true),
        common::column("Used by", Some(200.0), true),
    ];
    common::table(ui, ctx, ("gitops-sources", &columns), &table, None);
}

/// The Projects mode (the mock's `w29ListProjects`): each project with its applications' health
/// counted as reported. A click filters the list by the project.
pub(super) fn projects(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    rows: &[ProjectSummary],
    gaps: &[String],
) -> Option<String> {
    let theme = ctx.theme;
    let p = theme.palette;
    gaps_line(ui, ctx, gaps);
    if rows.is_empty() {
        common::muted(ui, &theme, "No AppProject was read in this scope.");
        return None;
    }
    let mut picked = None;
    for project in rows {
        let response = Frame::new()
            .stroke(egui::Stroke::new(1.0, p.line))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&project.name).strong().color(p.ink));
                    if !project.listed {
                        common::muted(ui, &theme, "named by an application; not read");
                    }
                });
                if let Some(description) = &project.description {
                    common::muted(ui, &theme, description);
                }
                ui.horizontal_wrapped(|ui| {
                    let apps = match project.applications {
                        1 => "1 application".to_owned(),
                        n => format!("{n} applications"),
                    };
                    ui.label(apps);
                    if project.sets > 0 {
                        let s = if project.sets == 1 { "" } else { "s" };
                        ui.label(format!("+ {} ApplicationSet{s}", project.sets));
                    }
                    for (segment, n) in &project.health {
                        let tone = match segment {
                            HealthSegment::Healthy => PillTone::Ok,
                            HealthSegment::Degraded => PillTone::Bad,
                            HealthSegment::Progressing | HealthSegment::Missing => PillTone::Warn,
                            HealthSegment::FluxReady
                            | HealthSegment::FluxReconciling
                            | HealthSegment::FluxFailing
                            | HealthSegment::Suspended
                            | HealthSegment::FluxSuspended
                            | HealthSegment::Terminating
                            | HealthSegment::Unknown
                            | HealthSegment::NoValue
                            | HealthSegment::Unsupported(_) => PillTone::Idle,
                        };
                        pill(ui, &p, tone, &format!("{n} {}", segment.label()));
                    }
                });
                if !project.destinations.is_empty() {
                    common::muted(
                        ui,
                        &theme,
                        &format!("Destinations allowed: {}", project.destinations.join("; ")),
                    );
                }
            })
            .response;
        if ui
            .interact(
                response.rect,
                ui.id().with(("project", &project.name)),
                Sense::click(),
            )
            .clicked()
        {
            picked = Some(project.name.clone());
        }
        ui.add_space(6.0);
    }
    picked
}

/// What was not read, said above the list: never an empty list in its place (rule A1).
pub(super) fn gaps_line(ui: &mut Ui, ctx: &ContentCtx<'_>, gaps: &[String]) {
    if gaps.is_empty() {
        return;
    }
    common::notice(
        ui,
        &ctx.theme,
        Tone::Warn,
        "Part of the list is not read",
        gaps,
    );
    ui.add_space(8.0);
}

#[cfg(test)]
mod tests {
    //! provenance: derived from the Wave 29 mock (`design/mock/index.html`, `w29Badges`: "a 'Sync
    //! failed' badge even when sync says Synced", only on Argo CD rows; `w29KindLine`), owner
    //! approved 2026-12-06; and Argo CD's `status.operationState.phase` values (argo-cd
    //! `pkg/apis/application/v1alpha1/types.go`, read 2026-12-06). The objects are fictional.
    use super::*;
    use crate::screens::pill::PillTone;
    use kubecortex_core::{ArgoAppRow, CustomObject, FluxResourceKind, FluxRow, gitops_items};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    fn object(ns: &str, name: &str, fields: &Value) -> CustomObject {
        CustomObject {
            namespace: Some(ns.to_owned()),
            name: name.to_owned(),
            resource_version: "1".to_owned(),
            created: None,
            labels: BTreeMap::new(),
            annotations: BTreeMap::new(),
            fields: fields.as_object().map_or_else(BTreeMap::new, |m| {
                m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
            }),
            lifecycle: kubecortex_core::ObjectLifecycle::default(),
        }
    }

    #[test]
    fn a_failed_operation_is_badged_although_sync_says_synced() {
        let app = ArgoAppRow::from_object(&object(
            "argocd",
            "payments-gateway",
            &json!({"spec": {"project": "payments"},
                    "status": {"health": {"status": "Healthy"}, "sync": {"status": "Synced"},
                               "operationState": {"phase": "Failed"}}}),
        ));
        let items = gitops_items(&[app], &[], &[]);
        let item = &items[0];
        let [sync, _] = status_cells(item);
        let super::common::Cell::Pills(pills) = sync else {
            panic!("the sync cell holds pills");
        };
        assert_eq!(
            pills,
            vec![
                (PillTone::Ok, "Synced".to_owned()),
                (PillTone::Bad, "Sync failed".to_owned())
            ]
        );
        assert_eq!(kind_line(item), "Argo CD · Application · payments");
    }

    #[test]
    fn a_failing_flux_object_is_not_badged_sync_failed() {
        // The badge is an Argo CD one; Flux says Failing in its own cell.
        let row = FluxRow::from_object(
            FluxResourceKind::Kustomization,
            &object(
                "flux-system",
                "payments",
                &json!({"status": {"conditions": [{"type": "Ready", "status": "False",
                         "reason": "ReconciliationFailed"}]}}),
            ),
        );
        let items = gitops_items(&[], &[], &[row]);
        assert_eq!(badges(&items[0]).len(), 0);
        assert_eq!(sync_pill(&items[0]), (PillTone::Bad, "Failing".to_owned()));
    }
}
