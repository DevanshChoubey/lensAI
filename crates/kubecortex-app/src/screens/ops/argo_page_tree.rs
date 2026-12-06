//! The Tree tab of the application page (`w29TreeTab` in `design/mock/index.html`): what the
//! Application declares, as a graph or a table, with its Sync and Health as the controller
//! reports them. Workloads and Everything add what the declared resources own (`ReplicaSets`,
//! Jobs and Pods in the destination namespace, Wave 30), indented under their owner; a kind that
//! could not be read is named, never drawn as empty. Ticks of declared rows drive a selective
//! sync.

use super::a11;
use super::argo_page::{DELETING, ICON_SYNC, disabled, health_chip};
use super::argo_page_owned::{self, OwnedRead};
use super::common::{self, Cell, Row};
use super::{OpsAsk, OpsFeed, OpsRequest, Out, PageState, TreeScope, words};
use crate::screens::beside_pane;
use crate::screens::name_cell::name_cell;
use crate::screens::pill::pill;
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::text_cell;
use crate::shell::ContentCtx;
use crate::theme;
use crate::tick::tick_bare;
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    ArgoAppDetail, ArgoAppRow, ArgoResource, HealthSource, OwnedNode, OwnedTree, QueryResult,
    Reported, SyncResource, is_workload_kind,
};

/// Why a selective sync needs a tick first.
const NOTHING_TICKED: &str = "Tick a declared resource to sync it on its own";

/// The Tree tab: the switches, the lineage, the honest line about owned objects, and the body.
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
    common::section(ui, &theme, |ui| {
        switches(ui, page);
        if let Some(parent) = parent_of(feed, &app.name) {
            common::muted(
                ui,
                &theme,
                &format!("Part of the app of apps {parent}: it declares this Application."),
            );
        }
        if matches!(app.health_source, HealthSource::AppTree) {
            common::muted(
                ui,
                &theme,
                "Argo CD 3 keeps resource health outside the Application (resourceHealthSource \
                 appTree), so a declared resource's health is not recorded here.",
            );
        }
    });
    let shown = Shown {
        scope: page.tree.scope,
        tree: owned.as_ref().and_then(|o: &OwnedRead<'_>| o.tree.as_ref()),
    };
    if page.tree.table {
        declared_table(ui, ctx, (d, &shown), (page, wide));
        let ticked: Vec<SyncResource> = d
            .resources
            .iter()
            .filter(|r| page.ticks.contains(&key_of(r)))
            .map(sync_resource)
            .collect();
        selective_sync(ui, ctx, feed, app, ticked, out);
    } else {
        graph(ui, ctx, app, d, &shown);
    }
    // What the walk could not read or left out, under what it drew.
    if let Some(owned) = &owned {
        common::section(ui, &theme, |ui| {
            for line in &owned.lines {
                common::line(ui, &theme, line);
            }
        });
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

/// The Graph view: the Application, then a column of the declared resources it leads to.
fn graph(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    app: &ArgoAppRow,
    d: &ArgoAppDetail,
    shown: &Shown<'_>,
) {
    let theme = ctx.theme;
    common::section(ui, &theme, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let (ht, hl) = health_chip(&app.health);
            let (st, sl) = words::sync(&app.sync);
            card(ui, ctx, "Application", &app.name, &[(ht, hl), (st, sl)]);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for r in d.resources.iter().filter(|r| shown.keeps(r)) {
                    let (st, sl) = words::sync(&r.sync);
                    let mut chips = vec![(st, sl)];
                    if r.kind != "Application" {
                        let (ht, hl) = health_chip(&r.health);
                        chips.push((ht, hl));
                    }
                    let kind = format!("{} {}", r.kind, r.namespace.as_deref().unwrap_or(""));
                    card(ui, ctx, kind.trim_end(), &r.name, &chips);
                    for n in shown.under(r) {
                        owned_card(ui, ctx, n);
                    }
                }
            });
        });
    });
}

/// One owned object in the graph, indented by its depth under the declared resource.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn owned_card(ui: &mut Ui, ctx: &ContentCtx<'_>, n: &OwnedNode) {
    let depth = f32::from(u16::try_from(n.depth).unwrap_or(u16::MAX));
    ui.horizontal(|ui| {
        ui.add_space(24.0 * depth);
        let chips = vec![(crate::screens::pill::PillTone::Idle, phase_words(n))];
        card(ui, ctx, n.kind.kind_name(), &n.name, &chips);
    });
}

/// An owned object's state: a Pod's phase as reported, else that it has no verdict.
fn phase_words(n: &OwnedNode) -> String {
    n.phase.as_ref().map_or_else(
        || "owned, no controller verdict".to_owned(),
        |phase| format!("owned, phase {phase}"),
    )
}

/// One node of the graph: its kind, its name and its chips.
fn card(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    kind: &str,
    name: &str,
    chips: &[(crate::screens::pill::PillTone, String)],
) {
    let p = ctx.theme.palette;
    Frame::new()
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(ctx.theme.radii.m))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.label(RichText::new(kind).size(12.0).color(p.ink_3));
            ui.label(
                RichText::new(name)
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            );
            ui.horizontal_wrapped(|ui| {
                for (tone, label) in chips {
                    pill(ui, &p, *tone, label);
                }
            });
        });
}

/// The declared resources in the scope as a table with a tick box each, and what they own
/// indented under them.
fn declared_table(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (d, shown): (&ArgoAppDetail, &Shown<'_>),
    (page, wide): (&mut PageState, bool),
) {
    // The key each row ticks by: declared rows only.
    let mut keys: Vec<Option<String>> = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    for r in d.resources.iter().filter(|r| shown.keeps(r)) {
        let key = key_of(r);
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
                health_cell(r),
            ],
        });
        keys.push(Some(key));
        let namespace = r.namespace.clone().unwrap_or_default();
        for n in shown.under(r) {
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
        common::column("Health", Some(126.0), false),
    ];
    if let Some(i) = grid(ui, ctx, "argo-tree", &columns, &rows)
        && let Some(Some(key)) = keys.get(i)
        && !page.ticks.remove(key)
    {
        page.ticks.insert(key.clone());
    }
}

/// An owned object's row: its kind indented by depth, no tick, "owned" for sync (the mock's
/// `w29TreeTable`), and no controller verdict for health; a Pod's phase is said under its name.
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
            Cell::Muted("owned".to_owned()),
            Cell::Muted("no controller verdict".to_owned()),
        ],
    }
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
                }
            });
        });
    });
    beside_pane::hidden_note(ui, &theme, &hidden);
    toggled
}
