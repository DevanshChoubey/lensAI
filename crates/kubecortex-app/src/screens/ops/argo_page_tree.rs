//! The Tree tab of the application page (`w29TreeTab` in `design/mock/index.html`): what the
//! Application declares, as a graph or a table, with its Sync and Health as the controller
//! reports them. Workloads and Everything add what the declared resources own (`ReplicaSets`,
//! Jobs and Pods in the destination namespace, Wave 30), indented under their owner; a kind that
//! could not be read is named, never drawn as empty. Ticks of declared rows drive a selective
//! sync.

use super::a11;
use super::argo_graph;
use super::argo_page::{DELETING, ICON_SYNC, disabled, health_chip};
use super::argo_page_owned::{self, OwnedRead};
use super::argo_tree_items::{self, TreeItem};
use super::common::{self, Cell, Row};
use super::{OpsAsk, OpsFeed, OpsRequest, Out, PageState, TreeScope, words};
use crate::screens::beside_pane;
use crate::screens::name_cell::name_cell;
use crate::screens::pill::PillTone;
use crate::screens::pill::pill;
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::text_cell;
use crate::shell::ContentCtx;
use crate::theme;
use crate::tick::tick_bare;
use egui::{RichText, Ui};
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    ArgoAppDetail, ArgoAppRow, ArgoResource, Found, FoundHealth, HealthSource, OwnedNode,
    OwnedTree, QueryResult, Reported, SyncResource, is_workload_kind,
};

/// Why a selective sync needs a tick first.
const NOTHING_TICKED: &str = "Tick a declared resource to sync it on its own";

/// The Tree tab: the switches, the lineage, the honest line about owned objects, and the body.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn tree(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (app, d): (&ArgoAppRow, &ArgoAppDetail),
    (page, wide): (&mut PageState, bool),
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let owned = (page.tree.scope != TreeScope::Declared)
        .then(|| argo_page_owned::read(feed, (app, d), out));
    let shown = Shown {
        scope: page.tree.scope,
        tree: owned.as_ref().and_then(|o: &OwnedRead<'_>| o.tree.as_ref()),
    };
    let items = tree_items(d, &shown);
    let vis = argo_tree_items::visible(&items, &page.picks);
    let nodes = graph_nodes(app, d, &shown, &vis);
    let graph_room = ui.available_width() - if wide { FILTERS_W + 24.0 } else { 0.0 };
    common::section(ui, &theme, |ui| {
        ui.horizontal(|ui| {
            switches(ui, page);
            info(ui, ctx, &notes(feed, app));
            if !page.tree.table {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let fit = argo_graph::fit_percent(&nodes, graph_room);
                    argo_graph::zoom_controls(ui, &mut page.tree.zoom, fit);
                });
            }
        });
    });
    let mut body = |ui: &mut Ui, page: &mut PageState| {
        if page.tree.table {
            declared_table(ui, ctx, (d, &shown, &vis), (page, wide));
            let ticked: Vec<SyncResource> = d
                .resources
                .iter()
                .filter(|r| page.ticks.contains(&key_of(r)))
                .map(sync_resource)
                .collect();
            selective_sync(ui, ctx, feed, app, ticked, out);
        } else {
            argo_graph::show(ui, ctx, &nodes, page.tree.zoom, None);
        }
    };
    if wide {
        ui.horizontal_top(|ui| {
            let down = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(egui::vec2(FILTERS_W, 0.0), down, |ui| {
                ui.set_width(FILTERS_W);
                ui.add_space(12.0);
                argo_tree_items::column(ui, ctx, &items, &mut page.picks);
            });
            ui.separator();
            let room = egui::vec2(ui.available_width(), ui.available_height().max(420.0));
            ui.allocate_ui_with_layout(room, down, |ui| {
                body(ui, page);
            });
        });
    } else {
        body(ui, page);
    }
    // What the walk could not read or left out, under what it drew.
    if let Some(owned) = &owned {
        common::section(ui, &theme, |ui| {
            super::issue_line::lines_inline(ui, ctx, "tree-gaps", &owned.issues);
            for line in &owned.lines {
                common::muted(ui, &theme, line);
            }
        });
    }
}

/// The Filters column's width on the expanded page (the mock's `.w29tt` first column).
const FILTERS_W: f32 = 200.0;

/// The notes behind the (i) next to the scope switch: what health the Tree shows and where it
/// comes from, and the app of apps that declares this Application.
fn notes(feed: &OpsFeed<'_>, app: &ArgoAppRow) -> String {
    let mut words = String::from(
        "Health on a declared resource is the Argo CD controller's verdict. Owned objects get \
         none: their health, and a declared resource's when the controller does not record it, \
         is found by KubeCortex AI from the object's own status (not the controller's verdict).",
    );
    if matches!(app.health_source, HealthSource::AppTree) {
        words.push_str(
            " This Argo CD keeps resource health outside the Application (resourceHealthSource \
             appTree), so it is not recorded here.",
        );
    }
    if let Some(parent) = parent_of(feed, &app.name) {
        words.push_str(" Part of the app of apps ");
        words.push_str(&parent);
        words.push_str(": it declares this Application.");
    }
    words
}

/// The (i) icon: the words on hover, and as its accessible name.
fn info(ui: &mut Ui, ctx: &ContentCtx<'_>, words: &str) {
    let response = ui
        .add(
            egui::Label::new(
                RichText::new(egui_phosphor::regular::INFO)
                    .size(15.0)
                    .color(ctx.theme.palette.ink_3),
            )
            .sense(egui::Sense::hover()),
        )
        .on_hover_text(words);
    let words = words.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &words));
}

/// The objects the scope shows, for the filters: each declared resource kept, and what it owns.
fn tree_items(d: &ArgoAppDetail, shown: &Shown<'_>) -> Vec<TreeItem> {
    let mut items = Vec::new();
    for r in d.resources.iter().filter(|r| shown.keeps(r)) {
        let key = key_of(r);
        let sync = match &r.sync {
            Reported::Absent => "No sync status".to_owned(),
            Reported::Value(_) | Reported::Unsupported { .. } => words::sync(&r.sync).1,
        };
        let sync = Some(sync);
        let health = declared_health(r, shown.found_of(&key)).text;
        let namespace = r.namespace.clone().unwrap_or_default();
        items.push(TreeItem {
            key,
            parent: "app".to_owned(),
            kind: r.kind.clone(),
            sync,
            health: plain_health(&health),
        });
        for n in shown.under(r) {
            items.push(TreeItem {
                key: n.key(&namespace),
                parent: n.parent.clone(),
                kind: n.kind.kind_name().to_owned(),
                sync: None,
                health: n.found.health.word().to_owned(),
            });
        }
    }
    items
}

/// A health word for the filters: a found chip says why (`CrashLoopBackOff, 3 restarts`); the
/// filter groups it under its health word instead.
fn plain_health(text: &str) -> String {
    text.to_owned()
}

/// A declared resource's health chip: the controller's verdict, or (when it records none) what
/// KubeCortex AI found from the object's status, or "not recorded".
fn declared_health(r: &ArgoResource, found: Option<&Found>) -> argo_graph::Chip {
    match (&r.health, found) {
        (Reported::Absent, Some(found)) => found_chip(found),
        (Reported::Absent, None) | (Reported::Value(_) | Reported::Unsupported { .. }, _) => {
            let (tone, text) = health_chip(&r.health);
            argo_graph::Chip {
                tone,
                text,
                found: false,
                full: None,
            }
        }
    }
}

/// A chip for what KubeCortex AI found: the health word, marked as found.
fn found_chip(found: &Found) -> argo_graph::Chip {
    let tone = match found.health {
        FoundHealth::Healthy => PillTone::Ok,
        FoundHealth::Progressing => PillTone::Warn,
        FoundHealth::Degraded => PillTone::Bad,
        FoundHealth::Unknown => PillTone::Idle,
    };
    argo_graph::Chip {
        tone,
        text: found.health.word().to_owned(),
        found: true,
        full: None,
    }
}

/// The chip for why, when the found health is not plain (`CrashLoopBackOff, 3 restarts`).
fn why_chip(found: &Found) -> Option<argo_graph::Chip> {
    match found.health {
        FoundHealth::Degraded => found.why.as_ref().map(|why| argo_graph::Chip {
            tone: PillTone::Bad,
            text: why.clone(),
            found: true,
            full: None,
        }),
        FoundHealth::Healthy | FoundHealth::Progressing | FoundHealth::Unknown => None,
    }
}

/// The graph's cards: the Application, each declared resource kept, and what it owns, faint
/// where only something below matched the filters.
fn graph_nodes(
    app: &ArgoAppRow,
    d: &ArgoAppDetail,
    shown: &Shown<'_>,
    vis: &argo_tree_items::Visible,
) -> Vec<argo_graph::GraphNode> {
    let chip = |(tone, text): (PillTone, String)| argo_graph::Chip {
        tone,
        text,
        found: false,
        full: None,
    };
    let (ht, hl) = health_chip(&app.health);
    let mut nodes = vec![argo_graph::GraphNode {
        key: "app".to_owned(),
        parent: None,
        side: false,
        dim: false,
        kind: "Application · Argo CD".to_owned(),
        name: app.name.clone(),
        chips: vec![chip(words::sync(&app.sync)), chip((ht, hl))],
        edge: Some(ht),
        icon: egui_phosphor::regular::GIT_BRANCH,
    }];
    for r in d.resources.iter().filter(|r| shown.keeps(r)) {
        let key = key_of(r);
        if !vis.kept.contains(&key) {
            continue;
        }
        let found = shown.found_of(&key);
        let health = declared_health(r, found);
        let mut chips = vec![chip(words::sync(&r.sync))];
        if r.kind != "Application" {
            chips.push(health.clone());
        }
        if let Some(why) = found
            .filter(|_| matches!(r.health, Reported::Absent))
            .and_then(why_chip)
        {
            chips.push(why);
        }
        nodes.push(argo_graph::GraphNode {
            dim: vis.dim.contains(&key),
            key,
            parent: Some("app".to_owned()),
            side: false,
            kind: r.kind.clone(),
            name: r.name.clone(),
            chips,
            edge: Some(health.tone),
            icon: kind_icon(&r.kind),
        });
        let namespace = r.namespace.clone().unwrap_or_default();
        for n in shown.under(r) {
            let key = n.key(&namespace);
            if !vis.kept.contains(&key) {
                continue;
            }
            let mut chips = vec![found_chip(&n.found)];
            chips.extend(graph_why_chip(&n.found));
            nodes.push(argo_graph::GraphNode {
                dim: vis.dim.contains(&key),
                key,
                parent: Some(n.parent.clone()),
                side: false,
                kind: n.kind.kind_name().to_owned(),
                name: n.name.clone(),
                edge: Some(found_chip(&n.found).tone),
                chips,
                icon: kind_icon(n.kind.kind_name()),
            });
        }
    }
    nodes
}

/// The kind's icon (the mock's `W29_KIC`).
fn kind_icon(kind: &str) -> &'static str {
    use egui_phosphor::regular as i;
    match kind {
        "Application" => i::GIT_BRANCH,
        "ApplicationSet" => i::GIT_FORK,
        "Deployment" => i::STACK,
        "StatefulSet" => i::STACK_SIMPLE,
        "ReplicaSet" => i::COPY,
        "Service" => i::SHARE_NETWORK,
        "ConfigMap" => i::FILE_CODE,
        "CronJob" => i::CLOCK_COUNTER_CLOCKWISE,
        "Job" => i::LIGHTNING,
        "HorizontalPodAutoscaler" => i::GAUGE,
        "PodDisruptionBudget" => i::SHIELD,
        "ServiceAccount" => i::IDENTIFICATION_CARD,
        "PersistentVolumeClaim" => i::CYLINDER,
        _ => i::CUBE,
    }
}

/// What the scope shows: the declared resources it keeps and the owned objects under them.
struct Shown<'t> {
    scope: TreeScope,
    tree: Option<&'t OwnedTree>,
}

impl Shown<'_> {
    /// Whether a declared resource is in the scope: Workloads keeps the workload kinds only (the
    /// mock's `W29_WL`).
    fn keeps(&self, r: &ArgoResource) -> bool {
        match self.scope {
            TreeScope::Declared | TreeScope::Everything => true,
            TreeScope::Workloads => is_workload_kind(&r.kind),
        }
    }

    /// What KubeCortex AI found for the declared resource with `key`.
    fn found_of(&self, key: &str) -> Option<&Found> {
        self.tree.and_then(|t| t.found_of(key))
    }

    /// The owned objects under the declared resource `r`, in the walk's order.
    fn under<'s>(&'s self, r: &ArgoResource) -> impl Iterator<Item = &'s OwnedNode> {
        let root = key_of(r);
        self.tree
            .into_iter()
            .flat_map(|t| t.nodes.iter())
            .filter(move |n| n.root == root)
    }
}

/// The graph and table switch, and the scope (the mock's `atview` and `atmode`).
fn switches(ui: &mut Ui, page: &mut PageState) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if ui.selectable_label(!page.tree.table, "Graph").clicked() {
            page.tree.table = false;
        }
        if ui.selectable_label(page.tree.table, "Table").clicked() {
            page.tree.table = true;
        }
        ui.add_space(12.0);
        for (scope, label) in [
            (TreeScope::Declared, "Declared"),
            (TreeScope::Workloads, "Workloads"),
            (TreeScope::Everything, "Everything"),
        ] {
            if ui
                .selectable_label(page.tree.scope == scope, label)
                .clicked()
            {
                page.tree.scope = scope;
            }
        }
    });
}

/// The app of apps that declares this Application, when the list shows one.
pub(super) fn parent_of(feed: &OpsFeed<'_>, name: &str) -> Option<String> {
    let QueryResult::Value(snapshot) = feed.argo.as_ref()?.result? else {
        return None;
    };
    snapshot
        .value
        .iter()
        .find(|a| a.child_apps.iter().any(|child| child == name))
        .map(|a| a.name.clone())
}

/// The key a declared resource is ticked by: `Kind/namespace/name`.
pub(super) fn key_of(r: &ArgoResource) -> String {
    format!(
        "{}/{}/{}",
        r.kind,
        r.namespace.as_deref().unwrap_or(""),
        r.name
    )
}

/// The health cell: the controller's value, or "not recorded" when it reports none.
pub(super) fn health_cell(r: &ArgoResource) -> Cell {
    match &r.health {
        Reported::Absent => Cell::Muted("not recorded".to_owned()),
        Reported::Value(_) | Reported::Unsupported { .. } => {
            let (tone, label) = words::health(&r.health);
            Cell::Pill(tone, label)
        }
    }
}

/// The sync cell, in words.
pub(super) fn sync_cell(r: &ArgoResource) -> Cell {
    let (tone, label) = words::sync(&r.sync);
    Cell::Pill(tone, label)
}

fn sync_resource(r: &ArgoResource) -> SyncResource {
    SyncResource {
        group: r.group.clone(),
        kind: r.kind.clone(),
        namespace: r.namespace.clone(),
        name: r.name.clone(),
    }
}

/// The declared resources in the scope as a table with a tick box each, and what they own
/// indented under them.
fn declared_table(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (d, shown, vis): (&ArgoAppDetail, &Shown<'_>, &argo_tree_items::Visible),
    (page, wide): (&mut PageState, bool),
) {
    // The key each row ticks by: declared rows only.
    let mut keys: Vec<Option<String>> = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    for r in d.resources.iter().filter(|r| shown.keeps(r)) {
        let key = key_of(r);
        if !vis.kept.contains(&key) {
            continue;
        }
        let name = if r.kind == "Application" {
            Cell::NameSub(r.name.clone(), "opens its own page".to_owned())
        } else {
            Cell::Name(r.name.clone())
        };
        rows.push(Row {
            key: key.clone(),
            cells: vec![
                Cell::Tick(
                    page.ticks.contains(&key),
                    format!("Select {} {}", r.kind, r.name),
                ),
                Cell::Text(r.kind.clone()),
                name,
                Cell::Text(r.namespace.clone().unwrap_or_default()),
                sync_cell(r),
                chip_cell(&declared_health(r, shown.found_of(&key))),
            ],
        });
        keys.push(Some(key));
        let namespace = r.namespace.clone().unwrap_or_default();
        for n in shown.under(r) {
            if !vis.kept.contains(&n.key(&namespace)) {
                continue;
            }
            rows.push(owned_row(n, &namespace));
            keys.push(None);
        }
    }
    let columns = vec![
        common::column("", Some(28.0), false),
        common::column("Kind", Some(110.0), false),
        common::column("Name", None, false),
        Column {
            enabled: wide,
            ..common::column("Namespace", Some(110.0), false)
        },
        common::column("Sync", Some(116.0), false),
        common::column("Health", Some(if wide { 400.0 } else { 160.0 }), false),
    ];
    if let Some(i) = grid(ui, ctx, "argo-tree", &columns, &rows)
        && let Some(Some(key)) = keys.get(i)
        && !page.ticks.remove(key)
    {
        page.ticks.insert(key.clone());
    }
}

/// An owned object's row: its kind indented by depth, no tick, "—" for sync (it has none of its
/// own), and no controller verdict for health; a Pod's phase is said under its name.
fn owned_row(n: &OwnedNode, namespace: &str) -> Row {
    let indent = "    ".repeat(n.depth);
    let name = match &n.phase {
        Some(phase) => Cell::NameSub(n.name.clone(), format!("phase {phase}")),
        None => Cell::Name(n.name.clone()),
    };
    Row {
        key: n.key(namespace),
        cells: vec![
            Cell::Text(String::new()),
            Cell::Text(format!("{indent}{}", n.kind.kind_name())),
            name,
            Cell::Text(namespace.to_owned()),
            Cell::Muted("—".to_owned()),
            found_cell(&n.found),
        ],
    }
}

/// The short mark after a health KubeCortex AI found (the (i) by the scope switch says what it
/// means).
const FOUND_MARK: &str = "found";

/// A chip as a table cell: a found one is marked.
fn chip_cell(chip: &argo_graph::Chip) -> Cell {
    if chip.found {
        Cell::Pills(vec![
            (chip.tone, chip.text.clone()),
            (PillTone::Idle, FOUND_MARK.to_owned()),
        ])
    } else {
        Cell::Pill(chip.tone, chip.text.clone())
    }
}

/// The graph's why chip for an owned object: `Reason ×N` on the card, the full words on hover
/// (`CrashLoopBackOff, 7 restarts` becomes `CrashLoopBackOff ×7`). Other reasons stay as they are.
fn graph_why_chip(found: &Found) -> Option<argo_graph::Chip> {
    let mut chip = why_chip(found)?;
    let short = chip.text.rsplit_once(", ").and_then(|(reason, rest)| {
        rest.strip_suffix(" restarts")
            .map(|n| format!("{reason} \u{00d7}{n}"))
    });
    if let Some(short) = short {
        chip.full = Some(std::mem::replace(&mut chip.text, short));
    }
    Some(chip)
}

/// An owned object's health cell: what KubeCortex AI found, why when it is not plain, marked.
fn found_cell(found: &Found) -> Cell {
    let chip = found_chip(found);
    let mut pills = vec![(chip.tone, chip.text)];
    pills.extend(why_chip(found).map(|why| (why.tone, why.text)));
    pills.push((PillTone::Idle, FOUND_MARK.to_owned()));
    Cell::Pills(pills)
}

/// "Sync N resources" for the ticked declared resources: one confirmation, sent for those only.
fn selective_sync(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    app: &ArgoAppRow,
    ticked: Vec<SyncResource>,
    out: &mut Vec<Out>,
) {
    let ns = app.namespace.as_deref().unwrap_or("");
    let label = match ticked.len() {
        1 => "Sync 1 resource".to_owned(),
        n => format!("Sync {n} resources"),
    };
    let button = (ICON_SYNC, label.as_str());
    common::section(ui, &ctx.theme, |ui| {
        if app.deleting.is_some() {
            disabled(ui, ctx, button, DELETING, true);
        } else if ticked.is_empty() {
            disabled(ui, ctx, button, NOTHING_TICKED, true);
        } else {
            let action = a11::Action {
                kind: ChangeKind::ArgoSync,
                target: (Some(ns), "Application", app.name.as_str()),
                button,
                primary: false,
            };
            if a11::action(ui, ctx, feed, &action) {
                out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::ArgoSyncSelected {
                    namespace: ns.to_owned(),
                    name: app.name.clone(),
                    resources: ticked,
                })));
            }
        }
    });
}

/// A table of `rows` sized to them, drawn with the tick boxes of [`Cell::Tick`]. Returns the row
/// whose tick box was clicked. Rows are never selected here: the list's pane is not this table.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn grid(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    id: &'static str,
    columns: &[Column],
    rows: &[Row],
) -> Option<usize> {
    let theme = ctx.theme;
    let p = theme.palette;
    let width = ui.available_width();
    let mut columns = columns.to_vec();
    let hidden = beside_pane::fit_small(&mut columns, width);
    let rows_height =
        table::row_height(ui.ctx()) * f32::from(u16::try_from(rows.len()).unwrap_or(u16::MAX));
    let height = table::HEADER_HEIGHT + rows_height + 2.0;
    let mut toggled = None;
    ui.push_id(id, |ui| {
        ui.allocate_ui(egui::vec2(width, height), |ui| {
            ui.set_height(height);
            let spec = TableSpec {
                id,
                columns: &columns,
                sort: Sort {
                    column: usize::MAX,
                    descending: false,
                },
                row_count: rows.len(),
            };
            table::show(ui, &theme, &spec, &|_| false, &mut |ui, row, col| {
                let Some(cell) = rows.get(row).and_then(|r| r.cells.get(col)) else {
                    return;
                };
                match cell {
                    Cell::Name(name) => {
                        name_cell(ui, name, theme::semibold_font(13.0), p.ink);
                    }
                    Cell::NameSub(name, sub) => {
                        super::filter::draw_name_sub(ui, &theme, name, sub);
                    }
                    Cell::Text(text) => text_cell(ui, RichText::new(text).color(p.ink)),
                    Cell::Muted(text) => text_cell(ui, RichText::new(text).color(p.ink_3)),
                    Cell::Pill(tone, text) => {
                        pill(ui, &p, *tone, text);
                    }
                    Cell::Pills(pills) => {
                        ui.horizontal(|ui| {
                            for (tone, text) in pills {
                                pill(ui, &p, *tone, text);
                            }
                        });
                    }
                    Cell::Tick(on, label) => {
                        if tick_bare(ui, &p, *on, label) {
                            toggled = Some(row);
                        }
                    }
                    // The Tree's rows have no action button of their own.
                    Cell::Act(_) => {}
                    // Never built for the Tree, drawn as the list draws them all the same.
                    Cell::Edged(..) | Cell::Toned(..) | Cell::Mono(..) | Cell::Stacked { .. } => {
                        super::common::draw_cell(ui, &theme, cell, row, (&mut toggled, &mut None));
                    }
                }
            });
        });
    });
    beside_pane::hidden_note(ui, &theme, &hidden);
    toggled
}

#[cfg(test)]
mod tests {
    //! provenance: derived by hand from the Pod's status. A container waiting in
    //! `CrashLoopBackOff` after 7 restarts reads `CrashLoopBackOff, 7 restarts` (the words the
    //! core's found-health rule makes, `kubecortex-core` `tests_w30_found.rs`); the graph card
    //! shortens the count to `CrashLoopBackOff ×7` and keeps those words for the hover.
    use super::*;
    use kubecortex_core::{Found, FoundHealth};

    fn degraded(why: &str) -> Found {
        Found {
            health: FoundHealth::Degraded,
            why: Some(why.to_owned()),
        }
    }

    #[test]
    fn the_graph_card_shortens_a_restart_count_and_keeps_the_full_words() {
        let chip = graph_why_chip(&degraded("CrashLoopBackOff, 7 restarts")).expect("a chip");
        assert_eq!(chip.text, "CrashLoopBackOff \u{00d7}7");
        assert_eq!(chip.full.as_deref(), Some("CrashLoopBackOff, 7 restarts"));
        assert!(chip.found, "still marked as found by KubeCortex AI");
    }

    #[test]
    fn a_reason_without_a_restart_count_is_drawn_as_it_is() {
        let chip = graph_why_chip(&degraded("ImagePullBackOff")).expect("a chip");
        assert_eq!(chip.text, "ImagePullBackOff");
        assert_eq!(chip.full, None);
    }

    #[test]
    fn a_healthy_object_has_no_why_chip() {
        let found = Found {
            health: FoundHealth::Healthy,
            why: None,
        };
        assert!(graph_why_chip(&found).is_none());
    }
}
