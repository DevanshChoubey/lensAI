//! The Deployments table (`SCREENS.deployments` in `design/mock/index.html`): name, namespace,
//! ready, up to date, available, rollout pill, strategy, images, age, and the row buttons.
//! Every figure and word is the row's (rule C5); the screen sorts and filters for display only.

use super::words::{rollout_detail, rollout_label, rollout_tone, strategy_name};
use super::{RowKey, State};
use crate::screens::beside_pane;
use crate::screens::name_cell::{self, name_cell};
use crate::screens::ns_cell::namespace_link;
use crate::screens::pill::pill;
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::ContentCtx;
use crate::theme::Theme;
use egui::{Align, Button, Layout, RichText, Ui, WidgetInfo, WidgetType, vec2};
use kubecortex_core::{Action, DeploymentRow, ObjectRef, ResourceKind, age_since};
use std::cmp::{Ordering, Reverse};

pub(super) const NAME: usize = 0;
pub(super) const NAMESPACE: usize = 1;
const READY: usize = 2;
const UPDATED: usize = 3;
const AVAILABLE: usize = 4;
const ROLLOUT: usize = 5;
const STRATEGY: usize = 6;
const IMAGE: usize = 7;
const AGE: usize = 8;
const ACTIONS: usize = 9;

const fn column(title: &'static str, width: Option<f32>, right: bool, optional: bool) -> Column {
    Column {
        title,
        width,
        min_width: 160.0,
        right,
        enabled: true,
        optional,
    }
}

pub(super) const COLUMNS: [Column; 10] = [
    column("Name", None, false, false),
    column("Namespace", Some(110.0), false, false),
    column("Ready", Some(70.0), false, false),
    column("Up to date", Some(84.0), true, true),
    column("Available", Some(78.0), true, true),
    column("Rollout", Some(124.0), false, false),
    column("Strategy", Some(120.0), false, true),
    column("Image", Some(180.0), false, true),
    column("Age", Some(60.0), true, false),
    column("", Some(76.0), true, false),
];

/// What the user did in the list this frame, for the screen to act on.
#[derive(Debug, Default)]
pub(super) struct Picked {
    pub(super) sort: Option<usize>,
    pub(super) clicked: Option<RowKey>,
    pub(super) opened: Option<RowKey>,
    pub(super) scope: Option<String>,
    pub(super) action: Option<(Action, ObjectRef)>,
}

/// Orders by the sorted column, then namespace, then name (rule A7: a stable tie-break, the same
/// whichever way the column runs).
fn compare(a: &DeploymentRow, b: &DeploymentRow, sort: Sort) -> Ordering {
    let primary = match sort.column {
        NAME => a.name.cmp(&b.name),
        READY => (a.ready, a.desired).cmp(&(b.ready, b.desired)),
        UPDATED => a.updated.cmp(&b.updated),
        AVAILABLE => a.available.cmp(&b.available),
        ROLLOUT => rollout_label(a).cmp(&rollout_label(b)),
        STRATEGY => strategy_name(&a.strategy).cmp(&strategy_name(&b.strategy)),
        IMAGE => a.images.first().cmp(&b.images.first()),
        // Ascending age is youngest first, so the creation time runs backwards.
        AGE => Reverse(a.created).cmp(&Reverse(b.created)),
        _ => a.namespace.cmp(&b.namespace),
    };
    let primary = if sort.descending {
        primary.reverse()
    } else {
        primary
    };
    primary
        .then_with(|| a.namespace.cmp(&b.namespace))
        .then_with(|| a.name.cmp(&b.name))
}

/// Rows whose name or namespace contains `filter`, ignoring case, in display order.
pub(super) fn visible<'a>(
    rows: &'a [DeploymentRow],
    filter: &str,
    sort: Sort,
) -> Vec<&'a DeploymentRow> {
    let needle = filter.trim().to_lowercase();
    let mut shown: Vec<&DeploymentRow> = rows
        .iter()
        .filter(|r| {
            needle.is_empty()
                || r.name.to_lowercase().contains(&needle)
                || r.namespace.to_lowercase().contains(&needle)
        })
        .collect();
    shown.sort_by(|a, b| compare(a, b, sort));
    shown
}

/// The object a row's button acts on, in the context that is open now.
pub(super) fn target_of(ctx: &ContentCtx<'_>, row: &DeploymentRow) -> Option<ObjectRef> {
    Some(ObjectRef {
        context: ctx.view.current?.clone(),
        namespace: Some(row.namespace.clone()),
        kind: ResourceKind::Deployment,
        name: row.name.clone(),
    })
}

/// Draws the table over `shown`; returns what was clicked.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &State,
    shown: &[&DeploymentRow],
    narrowed: bool,
) -> Picked {
    let mut columns = COLUMNS;
    if let Some(namespace) = columns.get_mut(NAMESPACE) {
        namespace.enabled = ctx.view.scope.spans_namespaces();
    }
    if narrowed {
        beside_pane::fit_columns(ui, &ctx.theme, &mut columns);
    }
    let spec = TableSpec {
        id: "deployments-table",
        columns: &columns,
        sort: state.sort,
        row_count: shown.len(),
    };
    let mut picked = Picked::default();
    let key_of = |row: &DeploymentRow| {
        ctx.view.current.map(|context| RowKey {
            context: context.clone(),
            namespace: row.namespace.clone(),
            name: row.name.clone(),
        })
    };
    let mut events = table::show(
        ui,
        &ctx.theme,
        &spec,
        &|row| {
            shown
                .get(row)
                .and_then(|r| key_of(r))
                .is_some_and(|key| state.selected.as_ref() == Some(&key))
        },
        &mut |ui, row, col| {
            if let Some(deployment) = shown.get(row) {
                cell(ui, ctx, deployment, col, &mut picked);
            }
        },
    );
    let object = |row: usize| {
        shown
            .get(row)
            .and_then(|r| key_of(r))
            .map(|key| key.object())
    };
    events.menus(ctx.nav, &object, shown.len());
    picked.sort = events.header_clicked;
    picked.clicked = events
        .row_clicked
        .and_then(|row| shown.get(row))
        .and_then(|r| key_of(r));
    picked.opened = events
        .row_double_clicked
        .and_then(|row| shown.get(row))
        .and_then(|r| key_of(r));
    picked
}

/// One cell of a visible row.
fn cell(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &DeploymentRow, col: usize, picked: &mut Picked) {
    let p = ctx.theme.palette;
    match col {
        NAME => {
            let font = name_cell::body(ui);
            name_cell(ui, &row.name, font, p.ink);
        }
        NAMESPACE => {
            if namespace_link(ui, &ctx.theme, &row.namespace) {
                picked.scope = Some(row.namespace.clone());
            }
        }
        READY => {
            pill(
                ui,
                &p,
                rollout_tone(&row.rollout),
                &format!("{}/{}", row.ready, row.desired),
            );
        }
        UPDATED => text_cell(ui, RichText::new(row.updated.to_string()).color(p.ink)),
        AVAILABLE => text_cell(ui, RichText::new(row.available.to_string()).color(p.ink)),
        ROLLOUT => {
            let response = pill(ui, &p, rollout_tone(&row.rollout), &rollout_label(row));
            if let Some(detail) = rollout_detail(&row.rollout) {
                response.on_hover_text(detail);
            }
        }
        STRATEGY => text_cell(
            ui,
            RichText::new(strategy_name(&row.strategy)).color(p.ink_3),
        ),
        IMAGE => images_cell(ui, &ctx.theme, row),
        AGE => text_cell(
            ui,
            RichText::new(row.created.map_or_else(
                || "unknown".to_owned(),
                |created| age_since(created, ctx.view.now),
            ))
            .color(p.ink_3),
        ),
        ACTIONS => actions_cell(ui, ctx, row, picked),
        _ => {}
    }
}

/// `name:tag` of an image reference: the registry and path are long and say little at a glance;
/// the hover and the detail panel show the whole reference.
fn short_image(image: &str) -> &str {
    image.rsplit('/').next().unwrap_or(image)
}

/// The first image, and how many more there are. The hover lists them all.
fn images_cell(ui: &mut Ui, theme: &Theme, row: &DeploymentRow) {
    let p = theme.palette;
    let Some(first) = row.images.first() else {
        text_cell(ui, RichText::new("none").color(p.ink_3));
        return;
    };
    let more = row.images.len().saturating_sub(1);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if more > 0 {
            ui.label(RichText::new(format!("+{more}")).color(p.ink_3));
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            text_cell_response(
                ui,
                RichText::new(short_image(first))
                    .font(egui::FontId::monospace(12.0))
                    .color(p.ink_3),
            )
            .on_hover_text(row.images.join("\n"));
        });
    });
}

/// The Scale and Restart buttons (`.rowacts` in the mock). Each asks for a confirmation; neither
/// changes anything.
fn actions_cell(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &DeploymentRow, picked: &mut Picked) {
    let Some(target) = target_of(ctx, row) else {
        return;
    };
    ui.spacing_mut().item_spacing.x = 2.0;
    // Right to left: the first button added is the rightmost.
    if icon_button(
        ui,
        &ctx.theme,
        egui_phosphor::regular::ARROWS_CLOCKWISE,
        "Restart",
        &row.name,
    ) {
        picked.action = Some((Action::RestartDeployment, target.clone()));
    }
    if icon_button(
        ui,
        &ctx.theme,
        egui_phosphor::regular::SLIDERS_HORIZONTAL,
        "Scale",
        &row.name,
    ) {
        picked.action = Some((
            Action::ScaleDeployment {
                replicas: row.desired,
            },
            target,
        ));
    }
}

/// A frameless icon button named "<verb> <name>" for assistive technology and tests.
fn icon_button(ui: &mut Ui, theme: &Theme, icon: &str, verb: &str, name: &str) -> bool {
    let response = ui.add(
        Button::new(RichText::new(icon).size(15.0).color(theme.palette.ink_2))
            .frame(false)
            .min_size(vec2(28.0, 28.0)),
    );
    let label = format!("{verb} {name}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    let clicked = response.clicked();
    response.on_hover_text(verb);
    clicked
}
