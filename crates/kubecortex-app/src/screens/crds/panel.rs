//! The panel of an opened kind (`kindDetail` for `crds` in the mock): the head, the facts
//! discovery gave (group, version, scope) and the instances with the columns the server printed.
//!
//! Left out, not faked: the mock's "Schema" fact and its "View definition" button. Discovery does
//! not read the schema, and no action opens a definition yet; a button that does nothing is
//! worse than none.

use super::{RowKey, State};
use crate::screens::kinds::{cell, list};
use crate::screens::ns_cell::with_age;
use crate::screens::states::{self, Body, Tone};
use crate::screens::table::{self, Column, TableSpec};
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{Frame, Grid, Margin, RichText, Sense, Stroke, Ui, vec2};
use kubecortex_core::{
    Access, Cell, ContextId, CrdKind, CustomList, GatedPatchTarget, KindRow, QueryResult,
    ResultScope,
};

use crate::screens::Feed;

/// The width of a column after the first, by heading. Layout only.
fn width_of(title: &str) -> f32 {
    match title {
        "Age" => 60.0,
        "Ready" | "Status" => 92.0,
        _ => 100.0,
    }
}

/// The Name column's least width.
const NAME_MIN: f32 = 150.0;
/// The panel's side margin around its sections, on each side.
const PANEL_PAD: f32 = 16.0;

/// The width the instances table wants: the name column and every other column in full.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn wanted_width(result: Option<&QueryResult<Vec<CustomList>>>) -> f32 {
    let Some(QueryResult::Value(snapshot)) = result else {
        return 0.0;
    };
    let Some(list) = snapshot.value.first() else {
        return 0.0;
    };
    let others: f32 = list.columns.iter().skip(1).map(|t| width_of(t)).sum();
    NAME_MIN + others + 2.0 * PANEL_PAD
}

/// Draws the panel for `crd`; `feed` is the instances watch, `None` before it exists (or when
/// `crd` is forbidden and none is opened).
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    crd: &CrdKind,
    feed: Option<&Feed<'_, CustomList>>,
) {
    head(ui, ctx, crd);
    facts(ui, ctx, crd);
    let theme = &ctx.theme;
    section(ui, theme, |ui| {
        ui.label(
            RichText::new("Instances")
                .font(theme::semibold_font(13.0))
                .color(theme.palette.ink),
        );
    });
    ui.add_space(8.0);
    Frame::new()
        .inner_margin(Margin::symmetric(16, 0))
        .show(ui, |ui| match crd.access {
            Access::Forbidden => forbidden(ui, ctx, crd),
            Access::Listable => instances(ui, ctx, state, crd, feed),
        });
}

/// `.dsec`: a section of the panel.
fn section(ui: &mut Ui, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    let rect = ui.min_rect();
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0, theme.palette.line),
    );
}

/// `.dhead`: the icon box, "`CustomResourceDefinition`, cluster-scoped on <swatch> context", the
/// kind's name and the close button.
fn head(ui: &mut Ui, ctx: &ContentCtx<'_>, crd: &CrdKind) {
    let p = ctx.theme.palette;
    Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, egui::CornerRadius::same(10), p.accent_soft);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    ctx.nav.icon(),
                    egui::FontId::proportional(19.0),
                    p.accent,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    crumb(ui, ctx);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&crd.kind)
                                .font(theme::semibold_font(15.0))
                                .color(p.ink),
                        )
                        .wrap(),
                    );
                });
            });
        });
}

/// `.crumbs`: a definition is cluster-scoped, whatever its instances are.
fn crumb(ui: &mut Ui, ctx: &ContentCtx<'_>) {
    let p = ctx.theme.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(
            RichText::new("CustomResourceDefinition, cluster-scoped on")
                .size(12.0)
                .color(p.ink_3),
        );
        if let Some(context) = ctx.context() {
            // The swatch and the name stay on one line.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                ui.painter().rect_filled(rect, 2.0, context.color);
                ui.label(
                    RichText::new(context.name_cut(crate::shell::CONTEXT_CHIP_CHARS))
                        .size(12.0)
                        .color(p.ink_2),
                )
                .on_hover_text(context.name_tip());
            });
        }
    });
}

/// `dl.facts`: what discovery knows of the kind.
fn facts(ui: &mut Ui, ctx: &ContentCtx<'_>, crd: &CrdKind) {
    let p = ctx.theme.palette;
    let scope = if crd.namespaced {
        "Namespaced"
    } else {
        "Cluster-scoped"
    };
    section(ui, &ctx.theme, |ui| {
        Grid::new("crd-facts")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .min_col_width(118.0)
            .show(ui, |ui| {
                for (label, value) in [
                    ("Group", crd.group.as_str()),
                    ("Version", crd.version.as_str()),
                    ("Scope", scope),
                ] {
                    ui.label(RichText::new(label).color(p.ink_3));
                    ui.add(egui::Label::new(RichText::new(value).color(p.ink)).extend());
                    ui.end_row();
                }
            });
    });
}

/// RBAC refuses the list: said in words, and no watch was opened for it.
fn forbidden(ui: &mut Ui, ctx: &ContentCtx<'_>, crd: &CrdKind) {
    let context = ctx.context().map_or("this context", |c| c.name.as_str());
    let resource = format!("{}.{}", crd.plural, crd.group);
    states::card(
        ui,
        &ctx.theme,
        Tone::Warn,
        theme::icons::LOCK_SIMPLE,
        &format!("You cannot list {} instances here", crd.kind),
        &[
            format!(
                "Your credentials for {context} are not allowed to list {resource}. This is an RBAC refusal, not an empty list."
            ),
            format!("Ask a cluster admin for the {resource}: list permission, or switch context."),
        ],
    );
}

/// The instances: the state their watch is in, or the table with the server's columns.
fn instances(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    crd: &CrdKind,
    feed: Option<&Feed<'_, CustomList>>,
) {
    let theme = &ctx.theme;
    let context = ctx.context().map_or("this context", |c| c.name.as_str());
    let result = feed.and_then(|f| f.result);
    let plural = crd.plural.as_str();
    let scope = if crd.namespaced {
        crate::screens::scope_words(ctx.view.scope)
    } else {
        "this cluster".to_owned()
    };
    let scope = scope.as_str();
    let what = match result {
        Some(QueryResult::Value(snapshot)) => snapshot.value.first().map_or_else(
            || plural.to_owned(),
            |list| match list.rows.len() {
                1 => format!("1 {}", crd.kind.to_lowercase()),
                n => format!("{n} {plural}"),
            },
        ),
        Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => plural.to_owned(),
    };
    ctx.set_reading_again(feed.and_then(|f| f.reading_again));
    ctx.counted_freshness_line(ui, result, (&what, plural), feed.and_then(|f| f.started));
    ui.add_space(12.0);
    let since = feed.and_then(|f| f.started);
    match states::classify(result) {
        Body::Connecting => states::loading_names(ui, theme, (plural, context), since),
        Body::Forbidden(error) if !crd.namespaced => {
            states::forbidden(ui, theme, plural, context, scope, error);
        }
        Body::Forbidden(error) => states::refused(ui, ctx, plural, error),
        Body::Failed(error) => states::failed(ui, theme, plural, context, error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, plural, reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            // One list travels in the snapshot; none means nothing has been delivered yet.
            let Some(list) = rows.first() else {
                states::loading_names(ui, theme, (plural, context), since);
                return;
            };
            if let Some(missing) = missing {
                partial(ui, theme, missing);
            }
            if list.rows.is_empty() && missing.is_some() {
                states::empty_but_partial(ui, theme, plural);
            } else if list.rows.is_empty() {
                states::empty(ui, theme, plural, scope, live);
            } else {
                if missing.is_none() {
                    // The mock's `.muted` note (`kindDetail`, `crds`), above the table here: the table fills
                    // the rest of the panel, so nothing fits under it.
                    ui.label(
                        RichText::new("Columns come from the CRD's additionalPrinterColumns.")
                            .size(12.0)
                            .color(theme.palette.ink_3),
                    );
                    ui.add_space(8.0);
                }
                table(ui, ctx, state, (crd, list));
            }
        }
    }
}

/// The banner of a list that is partial. Its words are the backend's, verbatim: for these lists
/// the missing part is usually the printer columns, which fall back to Name, Namespace and Age.
fn partial(ui: &mut Ui, theme: &Theme, scope: &ResultScope) {
    let missing = match scope {
        ResultScope::Partial { missing } => missing,
        // The note under the bar has named what each namespace lacks.
        ResultScope::Complete | ResultScope::Namespaces { .. } => return,
    };
    let p = theme.palette;
    let title = if missing.is_empty() {
        "Partial list: part of what was asked is missing".to_owned()
    } else {
        format!("Partial list: {} could not be read", missing.len())
    };
    states::warn_banner(ui, theme, &title, |ui| {
        for line in missing {
            ui.add(
                egui::Label::new(RichText::new(line).monospace().size(12.0).color(p.ink)).wrap(),
            );
        }
        ui.label(
            RichText::new("The columns shown are the ones the server sent with these rows.")
                .color(p.ink),
        );
    });
}

/// The columns of `list`: the first is the name and takes what is left; every other one is
/// dropped, last first, when the panel is too narrow (and then named).
fn columns(list: &CustomList) -> Vec<Column> {
    list.columns
        .iter()
        .enumerate()
        .map(|(index, title)| Column {
            title: "",
            width: (index != list::NAME).then(|| width_of(title)),
            min_width: NAME_MIN,
            right: false,
            enabled: true,
            optional: index != list::NAME,
        })
        .collect()
}

fn target_of(crd: &CrdKind, row: &KindRow, context: &ContextId) -> GatedPatchTarget {
    GatedPatchTarget {
        context: context.clone(),
        group: crd.group.clone(),
        version: crd.version.clone(),
        kind: crd.kind.clone(),
        plural: crd.plural.clone(),
        namespace: row.namespace.clone(),
        name: row.name.clone(),
    }
}

/// Names the columns there is no room for.
fn no_room(ui: &mut Ui, p: &theme::Palette, list: &CustomList, columns: &[Column]) {
    let hidden: Vec<&str> = {
        let shown = table::visible_columns(columns, ui.available_width());
        list.columns
            .iter()
            .enumerate()
            .filter(|(index, _)| !shown.contains(index))
            .map(|(_, title)| title.as_str())
            .collect()
    };
    if !hidden.is_empty() {
        ui.label(
            RichText::new(format!(
                "No room for the {} column{}: widen the window.",
                hidden.join(", "),
                if hidden.len() == 1 { "" } else { "s" }
            ))
            .size(12.0)
            .color(p.warn),
        );
        ui.add_space(6.0);
    }
}

/// The table, sorted by `Cell::sort_key`, and a note naming any column there was no room for.
fn table(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    (crd, list): (&CrdKind, &CustomList),
) {
    let p = ctx.theme.palette;
    let columns = columns(list);
    no_room(ui, &p, list, &columns);
    let shown = list::visible(&list.rows, "", state.sort);
    let step = std::mem::take(&mut state.keys.step);
    move_selection(ui, state, &shown, step);
    let spec = TableSpec {
        id: "crds-instances",
        columns: &columns,
        sort: state.sort,
        row_count: shown.len(),
    };
    let key_of = |row: &KindRow| -> RowKey { (row.namespace.clone(), row.name.clone()) };
    let now = ctx.view.now;
    let selected = state.selected.clone();
    let mut events = table::show_titled(
        ui,
        &ctx.theme,
        &spec,
        Some(&list.columns),
        &|row| {
            shown
                .get(row)
                .is_some_and(|r| selected.as_ref() == Some(&key_of(r)))
        },
        &mut |ui, row, col| {
            let Some(row) = shown.get(row) else {
                return;
            };
            match row.cells.get(col) {
                Some(value) if col == list::NAME => cell::draw_name(ui, &p, now, value),
                Some(value) => {
                    let namespace = row.namespace.as_deref();
                    match namespace
                        .filter(|_| list.columns.get(col).map(String::as_str) == Some("Namespace"))
                    {
                        Some(name) => {
                            with_age(ui, &p, name, |ui| cell::draw(ui, &p, now, value));
                        }
                        None => cell::draw(ui, &p, now, value),
                    }
                }
                None => cell::draw(
                    ui,
                    &p,
                    now,
                    &Cell::Unknown {
                        reason: "the backend sent no value".to_owned(),
                    },
                ),
            }
        },
    );
    events.custom_menus(&|row| {
        let (row, context) = shown.get(row).copied().zip(ctx.view.current)?;
        Some(target_of(crd, row, context))
    });
    if let Some(column) = events.header_clicked {
        state.sort = state.sort.clicked(column);
    }
    if let Some(row) = events.row_clicked.and_then(|row| shown.get(row)) {
        state.selected = Some(key_of(row));
    }
}

/// Answers the arrow keys while an instance has the whole panel, and the table is not drawn.
pub(super) fn step(ui: &Ui, state: &mut State, feed: Option<&Feed<'_, CustomList>>) {
    let step = std::mem::take(&mut state.keys.step);
    if let Some(QueryResult::Value(snapshot)) = feed.and_then(|f| f.result)
        && let Some(list) = snapshot.value.first()
    {
        let shown = list::visible(&list.rows, "", state.sort);
        move_selection(ui, state, &shown, step);
    }
}

/// Moves the selected instance by `step` rows over the rows as shown (the keymap's `Rows`),
/// starting at the first when none is selected, and scrolls it into view.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn move_selection(ui: &Ui, state: &mut State, shown: &[&KindRow], step: i32) {
    if step == 0 {
        return;
    }
    let at = state.selected.as_ref().and_then(|key| {
        shown
            .iter()
            .position(|r| (r.namespace.clone(), r.name.clone()) == *key)
    });
    let Some(target) = super::step_index(at, step, shown.len()) else {
        return;
    };
    state.selected = shown
        .get(target)
        .map(|r| (r.namespace.clone(), r.name.clone()));
    let id = ui.make_persistent_id(egui::Id::new("crds-instances"));
    let mut scroll = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default();
    let top = table::row_height(ui.ctx()) * f32::from(u16::try_from(target).unwrap_or(u16::MAX));
    let view = (ui.available_height() - table::HEADER_HEIGHT).max(table::row_height(ui.ctx()));
    if top < scroll.offset.y {
        scroll.offset.y = top;
    } else if top + table::row_height(ui.ctx()) > scroll.offset.y + view {
        scroll.offset.y = top + table::row_height(ui.ctx()) - view;
    }
    scroll.store(ui.ctx(), id);
}
