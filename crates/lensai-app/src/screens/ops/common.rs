//! The parts every operator screen shares: the list with its right side pane, the pane's head,
//! facts and sections (`paneHead`, `dl.facts`, `.dsec` in `design/mock/index.html`), the tool
//! panels and the notices. They draw what they are handed and count nothing (rule C5).

use super::{Keys, Out, Sub};
use crate::screens::pill::{PillTone, pill};
use crate::screens::side_pane;
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::screens::{text_cell, text_cell_response};
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{
    Align2, Button, CornerRadius, FontId, Frame, Grid, Margin, RichText, Sense, Stroke, Ui, vec2,
};
use lensai_core::Reported;

/// One cell of a list row, already in words.
#[derive(Debug, Clone)]
pub(super) enum Cell {
    /// The object's name (semibold), with an optional muted line under it as a tooltip.
    Name(String),
    /// Plain text.
    Text(String),
    /// The name with the mock's muted `.sub` words after it (kind, namespace).
    NameSub(String, String),
    /// Muted text (a time, "not set").
    Muted(String),
    /// A status pill.
    Pill(PillTone, String),
    /// Several small pills in a row (scaler badges).
    Pills(Vec<(PillTone, String)>),
    /// The row's tick box, ticked or not, named for screen readers ("Select catalog"). A click
    /// on it toggles the row's key in [`Sub`]'s ticks, never opens the row.
    Tick(bool, String),
}

/// One list row: the key its pane opens with, and its cells by column.
#[derive(Debug, Clone)]
pub(super) struct Row {
    pub(super) key: String,
    pub(super) cells: Vec<Cell>,
}

/// A table column: title, width (`None` is the flexible one) and whether a pane drops it.
pub(super) fn column(title: &'static str, width: Option<f32>, optional: bool) -> Column {
    Column {
        title,
        width,
        // A fixed column keeps its width so its pills are never cut.
        min_width: width.unwrap_or(160.0),
        right: false,
        enabled: true,
        optional,
    }
}

/// Draws a table of `rows` with no sort arrow (the engine's order, rule A7). Returns the clicked
/// and double clicked rows.
pub(super) fn table(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    spec: (&'static str, &[Column]),
    rows: &[Row],
    current: Option<&str>,
) -> (Option<usize>, Option<usize>) {
    let (clicked, opened, _) = table_ticks(ui, ctx, spec, rows, current);
    (clicked, opened)
}

/// [`table`], also returning the row whose tick box was clicked.
fn table_ticks(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (id, columns): (&'static str, &[Column]),
    rows: &[Row],
    current: Option<&str>,
) -> (Option<usize>, Option<usize>, Option<usize>) {
    let mut toggled = None;
    let spec = TableSpec {
        id,
        columns,
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: rows.len(),
    };
    let p = ctx.theme.palette;
    let events = table::show(
        ui,
        &ctx.theme,
        &spec,
        &|row| rows.get(row).zip(current).is_some_and(|(r, c)| r.key == c),
        &mut |ui, row, col| {
            let Some(cell) = rows.get(row).and_then(|r| r.cells.get(col)) else {
                return;
            };
            match cell {
                Cell::Name(name) => {
                    text_cell_response(
                        ui,
                        RichText::new(name)
                            .font(theme::semibold_font(13.0))
                            .color(p.ink),
                    )
                    .on_hover_text(name);
                }
                Cell::NameSub(name, sub) => super::filter::draw_name_sub(ui, &ctx.theme, name, sub),
                Cell::Text(text) => {
                    text_cell_response(ui, RichText::new(text).color(p.ink)).on_hover_text(text);
                }
                Cell::Muted(text) => text_cell(ui, RichText::new(text).color(p.ink_3)),
                Cell::Pill(tone, text) => {
                    pill(ui, &p, *tone, text);
                }
                Cell::Pills(pills) => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (tone, text) in pills {
                            pill(ui, &p, *tone, text);
                        }
                    });
                }
                Cell::Tick(on, label) => {
                    if tick_box(ui, *on, label) {
                        toggled = Some(row);
                    }
                }
            }
        },
    );
    (events.row_clicked, events.row_double_clicked, toggled)
}

/// A tick box named `label`. True when it was clicked. A click on it is the box's, never a row
/// click (`table::show`).
fn tick_box(ui: &mut Ui, on: bool, label: &str) -> bool {
    let mut on = on;
    let response = ui.add(egui::Checkbox::without_text(&mut on));
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, label));
    response.changed()
}

/// [`table`] sized to its rows, for a table inside a panel or a pane section (the list tables
/// fill the space left).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn table_fit(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    spec: (&'static str, &[Column]),
    rows: &[Row],
    current: Option<&str>,
) -> (Option<usize>, Option<usize>) {
    let rows_height =
        table::row_height(ui.ctx()) * f32::from(u16::try_from(rows.len()).unwrap_or(u16::MAX));
    let height = table::HEADER_HEIGHT + rows_height + 2.0;
    let width = ui.available_width();
    // Scoped by the table's id: sibling tables in one pane would otherwise share row ids.
    ui.push_id(spec.0, |ui| {
        ui.allocate_ui(vec2(width, height), |ui| {
            ui.set_height(height);
            table(ui, ctx, spec, rows, current)
        })
        .inner
    })
    .inner
}

/// The list and, when a row is open, its side pane beside it (or the pane alone, expanded).
/// `above` draws what goes over the table (banners); `pane` draws the open row's pane.
pub(super) struct ListPane<'r> {
    pub(super) id: &'static str,
    pub(super) columns: Vec<Column>,
    pub(super) rows: &'r [Row],
    /// The pane's header label ("Application") and the close button's name.
    pub(super) labels: (&'static str, &'static str),
}

/// Draws a [`ListPane`]: keys first, then the split.
pub(super) fn list_with_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    list: &ListPane<'_>,
    above: impl FnOnce(&mut Ui, &mut ContentCtx<'_>),
    pane: impl FnOnce(&mut Ui, &mut ContentCtx<'_>, &str, bool, &mut usize),
) {
    filtered_list_with_pane(ui, ctx, sub, (list, list.rows), above, pane);
}

/// [`list_with_pane`] for a list the header filter narrows: `list.rows` are the rows shown,
/// `all` every row of the list. The keys move over the rows shown; an open pane stays open while
/// its row is in `all`, shown or not (as on Pods). When the filter hides every row no table is
/// drawn: `above` says so (the "No ... match" card).
pub(super) fn filtered_list_with_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    (list, all): (&ListPane<'_>, &[Row]),
    above: impl FnOnce(&mut Ui, &mut ContentCtx<'_>),
    pane: impl FnOnce(&mut Ui, &mut ContentCtx<'_>, &str, bool, &mut usize),
) {
    apply_keys(sub, list.rows);
    sub.pane.close_if(|key| !all.iter().any(|r| &r.key == key));
    let hidden_all = list.rows.is_empty() && !all.is_empty();
    let open = sub.pane.key().cloned();
    let Some(key) = open else {
        above(ui, ctx);
        if hidden_all {
            return;
        }
        let (clicked, opened, toggled) =
            table_ticks(ui, ctx, (list.id, &list.columns), list.rows, None);
        pick(ui, sub, list.rows, clicked, opened);
        toggle(sub, list.rows, toggled);
        return;
    };
    let expanded = sub.pane.is_expanded();
    let split = side_pane::begin(ui, sub.pane.mode());
    let mut picked = (None, None, None);
    split.list_ui(ui, |ui| {
        above(ui, ctx);
        if hidden_all {
            return;
        }
        let mut columns = list.columns.clone();
        table::drop_optional(&mut columns);
        picked = table_ticks(ui, ctx, (list.id, &columns), list.rows, Some(&key));
    });
    pick(ui, sub, list.rows, picked.0, picked.1);
    toggle(sub, list.rows, picked.2);
    let theme = ctx.theme;
    let tab = &mut sub.tab;
    let event = split.pane_ui(ui, &theme, list.labels, |ui| {
        egui::ScrollArea::vertical()
            .id_salt((list.id, "pane"))
            .auto_shrink([false, false])
            .show(ui, |ui| pane(ui, ctx, &key, expanded, tab));
    });
    if let Some(event) = event {
        sub.pane.apply(event);
    }
}

fn pick(ui: &Ui, sub: &mut Sub, rows: &[Row], clicked: Option<usize>, opened: Option<usize>) {
    if let Some(row) = clicked.and_then(|i| rows.get(i)) {
        sub.pane.select(row.key.clone());
        side_pane::picked(ui.ctx());
    }
    if let Some(row) = opened.and_then(|i| rows.get(i)) {
        sub.pane.expand(row.key.clone());
    }
}

/// Ticks or unticks the row whose box was clicked.
fn toggle(sub: &mut Sub, rows: &[Row], toggled: Option<usize>) {
    if let Some(row) = toggled.and_then(|i| rows.get(i))
        && !sub.ticks.remove(&row.key)
    {
        sub.ticks.insert(row.key.clone());
    }
}

/// Esc steps the pane back; Up and Down move the open row; Enter expands it.
fn apply_keys(sub: &mut Sub, rows: &[Row]) {
    let keys: Keys = std::mem::take(&mut sub.keys);
    if keys.close {
        sub.pane.escape();
    }
    if sub.pane.is_expanded() {
        return;
    }
    if keys.step != 0 {
        let at = sub
            .pane
            .key()
            .and_then(|key| rows.iter().position(|r| &r.key == key));
        let target =
            crate::screens::crds::step_index(at, keys.step, rows.len()).and_then(|i| rows.get(i));
        if let Some(row) = target {
            sub.pane.select(row.key.clone());
        }
    }
    if keys.open
        && let Some(key) = sub.pane.key().cloned()
    {
        sub.pane.expand(key);
    }
}

/// The header filter hid every row (the mock's `noMatch`): the card with the list's total and a
/// Clear filter button, which empties the filter.
pub(super) fn no_match(ui: &mut Ui, ctx: &mut ContentCtx<'_>, nouns: (&str, &str), total: usize) {
    let theme = ctx.theme;
    let filter = ctx.filter().trim().to_owned();
    let miss = crate::screens::states::Miss {
        nouns,
        filter: &filter,
        total,
        scope: Some(ctx.view.scope),
    };
    if crate::screens::states::list_no_match(ui, &theme, &miss) {
        ctx.clear_filter();
    }
}

/// `.dsec`: a padded section with a rule under it.
pub(super) fn section(ui: &mut Ui, theme: &Theme, add: impl FnOnce(&mut Ui)) {
    let rect = Frame::new()
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            add(ui);
        })
        .response
        .rect;
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0, theme.palette.line),
    );
}

/// A section heading (`.dsec h3`).
pub(super) fn heading(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::semibold_font(13.0))
            .color(theme.palette.ink_2),
    );
    ui.add_space(4.0);
}

/// `paneHead`: the icon, "<kind> in <namespace> on <context>", the name, the pills under it and
/// the actions.
pub(super) fn head(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (icon, crumb, name): (&str, &str, &str),
    pills: impl FnOnce(&mut Ui),
    actions: impl FnOnce(&mut Ui),
) {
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
                    .rect_filled(rect, CornerRadius::same(10), p.accent_soft);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    icon,
                    FontId::proportional(19.0),
                    p.accent,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let context = ctx.context().map_or("this context", |c| c.name.as_str());
                    ui.label(
                        RichText::new(format!("{crumb} on {context}"))
                            .size(12.0)
                            .color(p.ink_3),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(name)
                                .font(theme::semibold_font(15.0))
                                .color(p.ink),
                        )
                        .wrap(),
                    );
                });
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                pills(ui);
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                actions(ui);
            });
        });
}

/// `.btn` (or `.btn.primary`) with an icon. True when clicked.
pub(super) fn button(
    ui: &mut Ui,
    theme: &Theme,
    (icon, label): (&str, &str),
    primary: bool,
) -> bool {
    let p = theme.palette;
    let (fill, ink, line) = if primary {
        (p.accent, p.accent_ink, p.accent)
    } else {
        (p.sheet, p.ink, p.line_2)
    };
    let text = if icon.is_empty() {
        label.to_owned()
    } else {
        format!("{icon} {label}")
    };
    // Its own row, so a justified column (the tool panels) does not stretch it.
    ui.horizontal(|ui| {
        ui.add(
            Button::new(RichText::new(text).color(ink))
                .fill(fill)
                .stroke(Stroke::new(1.0, line))
                .corner_radius(CornerRadius::same(theme.radii.m))
                .min_size(vec2(0.0, theme.spacing.control_height)),
        )
        .clicked()
    })
    .inner
}

/// `dl.facts`: label and value pairs, in one column (`id` keeps grids apart).
pub(super) fn facts(ui: &mut Ui, theme: &Theme, id: &str, rows: &[(&str, String)]) {
    let p = theme.palette;
    Grid::new(("ops-facts", id))
        .num_columns(2)
        .spacing([12.0, 4.0])
        .min_col_width(118.0)
        .show(ui, |ui| {
            for (label, value) in rows {
                ui.label(RichText::new(*label).color(p.ink_3));
                ui.add(egui::Label::new(RichText::new(value).color(p.ink)).wrap());
                ui.end_row();
            }
        });
}

/// How a soft notice box is coloured.
#[derive(Debug, Clone, Copy)]
pub(super) enum Tone {
    Info,
    Warn,
    Bad,
}

/// `.notice`: a soft box with a title and lines.
pub(super) fn notice(ui: &mut Ui, theme: &Theme, tone: Tone, title: &str, lines: &[String]) {
    let p = theme.palette;
    let (ink, soft) = match tone {
        Tone::Info => (p.info, p.info_soft),
        Tone::Warn => (p.warn, p.warn_soft),
        Tone::Bad => (p.bad, p.bad_soft),
    };
    let icon = match tone {
        Tone::Info => egui_phosphor::regular::INFO,
        Tone::Warn | Tone::Bad => theme::icons::WARNING,
    };
    Frame::new()
        .fill(soft)
        .stroke(Stroke::new(1.0, ink.gamma_multiply(0.25)))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.label(RichText::new(icon).size(16.0).color(ink));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if !title.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(title)
                                    .font(theme::semibold_font(13.0))
                                    .color(p.ink),
                            )
                            .wrap(),
                        );
                    }
                    for line in lines {
                        ui.add(egui::Label::new(RichText::new(line).color(p.ink_2)).wrap());
                    }
                });
            });
        });
    ui.add_space(10.0);
}

/// `.panel`: a bordered card with a heading row (icon, title, a pill on the right).
pub(super) fn panel(
    ui: &mut Ui,
    theme: &Theme,
    (icon, title): (&str, &str),
    chip: Option<(PillTone, &str)>,
    body: impl FnOnce(&mut Ui),
) {
    let p = theme.palette;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if !icon.is_empty() {
                    ui.label(RichText::new(icon).size(16.0).color(p.ink_2));
                }
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold_font(14.0))
                        .color(p.ink),
                );
                if let Some((tone, text)) = chip {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        pill(ui, &p, tone, text);
                    });
                }
            });
            ui.add_space(6.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            body(ui);
        });
}

/// A wrapped muted line.
pub(super) fn muted(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(theme.palette.ink_3)).wrap());
}

/// A wrapped line in the body colour.
pub(super) fn line(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(theme.palette.ink_2)).wrap());
}

/// A [`Reported`] value in words: the value, "Unsupported: <reason>", or `absent`.
pub(super) fn reported<T>(
    value: &Reported<T>,
    show: impl Fn(&T) -> String,
    absent: &str,
) -> String {
    match value {
        Reported::Value(v) => show(v),
        Reported::Unsupported { reason } => format!("Unsupported: {reason}"),
        Reported::Absent => absent.to_owned(),
    }
}

/// The snapshot note of a snapshot screen (the freshness line above has the Refresh button).
pub(super) fn snapshot_bar(ui: &mut Ui, theme: &Theme, what: &str) {
    muted(
        ui,
        theme,
        &format!(
            "{what} is a snapshot: read again every {} seconds and with F5.",
            super::SNAPSHOT_EVERY.as_secs()
        ),
    );
    ui.add_space(10.0);
}

/// `.subtabs`: a row of tabs; `tab` is the open one's index.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn tabs(ui: &mut Ui, theme: &Theme, labels: &[&str], tab: &mut usize) {
    let p = theme.palette;
    let rect = Frame::new()
        .inner_margin(Margin::symmetric(16, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                for (i, label) in labels.iter().enumerate() {
                    let on = *tab == i;
                    let text = RichText::new(*label).color(if on { p.ink } else { p.ink_3 });
                    let response = ui.add(
                        egui::Label::new(if on {
                            text.font(theme::semibold_font(13.0))
                        } else {
                            text
                        })
                        .sense(Sense::click()),
                    );
                    if on {
                        let r = response.rect;
                        ui.painter().hline(
                            r.x_range(),
                            r.bottom() + 6.0,
                            Stroke::new(2.0, p.accent),
                        );
                    }
                    if response.clicked() {
                        *tab = i;
                    }
                }
            });
            ui.add_space(8.0);
        })
        .response
        .rect;
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
}

/// "4m ago", or `none` when there is no time.
pub(super) fn ago(
    at: Option<std::time::SystemTime>,
    now: std::time::SystemTime,
    none: &str,
) -> String {
    at.map_or_else(
        || none.to_owned(),
        |at| format!("{} ago", lensai_core::age_since(at, now)),
    )
}

/// When the presence read says `family` is not here, draws that state (the mock's
/// `notInstalled`, or the refusal or the unsupported version) and returns `true`; the screen then
/// draws nothing else. Before the presence answers, the screen's own read decides.
pub(super) fn gate(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &super::OpsFeed<'_>,
    (family, name): (lensai_core::OperatorFamily, &str),
    out: &mut Vec<Out>,
) -> bool {
    use crate::screens::states::{self, Tone as Card};
    use lensai_core::{OperatorPresence, QueryResult};
    let Some(QueryResult::Value(snapshot)) = feed.presence else {
        return false;
    };
    let Some(status) = snapshot.value.iter().find(|s| s.family == family) else {
        return false;
    };
    let theme = ctx.theme;
    let (tone, title, lines) = match &status.presence {
        OperatorPresence::Installed { .. } => return false,
        OperatorPresence::NotInstalled { crd } => (
            Card::Info,
            format!("{name} is not installed on this cluster"),
            vec![format!(
                "lensAI looked for the CustomResourceDefinition {crd} when this context opened \
                 and the cluster does not have it. Nothing is wrong with your access: {name} is \
                 not installed here, or it runs under a group lensAI does not read."
            )],
        ),
        OperatorPresence::NotReadable { reason } => (
            Card::Warn,
            format!("{name} cannot be listed"),
            vec![format!(
                "{reason}. This is a refusal, not an empty cluster, so nothing is shown."
            )],
        ),
        OperatorPresence::UnsupportedVersion { served, known } => (
            Card::Warn,
            format!("{name} is served at a version lensAI does not read"),
            vec![format!(
                "{} is served as {}; lensAI reads {}. Nothing is read rather than guessed.",
                family.crd_name(),
                served.join(", "),
                known.join(", ")
            )],
        ),
    };
    states::card_with(
        ui,
        &theme,
        tone,
        egui_phosphor::regular::INFO,
        &title,
        &lines,
        |ui| {
            if button(ui, &theme, ("", "Look again"), false) {
                out.push(Out::Ops(super::OpsRequest::Refresh));
            }
        },
    );
    true
}

/// The value of a scaling tool's read, or that tool's state drawn as itself (not installed, not
/// readable, unsupported version) and `None`.
pub(super) fn tool_read<'a, T>(
    ui: &mut Ui,
    theme: &Theme,
    read: &'a lensai_core::ToolRead<T>,
    name: &str,
    out: &mut Vec<Out>,
) -> Option<&'a T> {
    use crate::screens::states::{self, Tone as Card};
    use lensai_core::ToolRead;
    let (tone, title, line) = match read {
        ToolRead::Read(value) => return Some(value),
        ToolRead::NotInstalled { crd } => (
            Card::Info,
            format!("{name} is not installed on this cluster"),
            format!(
                "lensAI looked for the CustomResourceDefinition {crd} and the cluster does not \
                 serve it. Nothing is wrong with your access."
            ),
        ),
        ToolRead::NotReadable { reason } => (
            Card::Warn,
            format!("{name} cannot be listed"),
            format!("{reason}. This is a refusal, not an empty cluster, so nothing is shown."),
        ),
        ToolRead::UnsupportedVersion { served, known } => (
            Card::Warn,
            format!("{name} is served at a version lensAI does not read"),
            format!(
                "Served as {}; lensAI reads {}. Nothing is read rather than guessed.",
                served.join(", "),
                known.join(", ")
            ),
        ),
    };
    states::card_with(
        ui,
        theme,
        tone,
        egui_phosphor::regular::INFO,
        &title,
        &[line],
        |ui| {
            if button(ui, theme, ("", "Look again"), false) {
                out.push(Out::Ops(super::OpsRequest::Refresh));
            }
        },
    );
    None
}

/// The scaling snapshot's value, or its state drawn (connecting, failed, unsupported) and `None`.
pub(super) fn scaling_inputs<'a>(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    feed: &super::OpsFeed<'a>,
    (what, columns): (&str, &[crate::screens::table::Column]),
) -> Option<&'a lensai_core::ScalingInputs> {
    use crate::screens::states;
    use lensai_core::QueryResult;
    let snap = feed.scaling.as_ref();
    let result = snap.and_then(|s| s.result);
    ctx.set_reading_again(snap.and_then(|s| s.reading_again));
    ctx.freshness_line(ui, result, what, snap.and_then(|s| s.started));
    ui.add_space(6.0);
    snapshot_bar(ui, &ctx.theme, "Scaling");
    let theme = ctx.theme;
    let name = ctx
        .context()
        .map_or("this context", |c| c.name.as_str())
        .to_owned();
    match result {
        None => {
            states::loading(
                ui,
                &theme,
                (what, &name),
                columns,
                snap.and_then(|s| s.started),
            );
            None
        }
        Some(QueryResult::Unsupported { reason }) => {
            states::unsupported(ui, &theme, what, reason);
            None
        }
        Some(QueryResult::Error(error)) => {
            states::failed(ui, &theme, what, &name, error);
            None
        }
        Some(QueryResult::Value(snapshot)) => Some(&snapshot.value),
    }
}

/// A pane's detail read: its value, or its state drawn (reading, unsupported, failed) and `None`.
pub(super) fn detail_value<'a, T>(
    ui: &mut Ui,
    theme: &Theme,
    detail: Option<&'a lensai_core::QueryResult<T>>,
    what: &str,
) -> Option<&'a T> {
    use lensai_core::QueryResult;
    let (tone, title, line) = match detail {
        Some(QueryResult::Value(snapshot)) => return Some(&snapshot.value),
        None => {
            section(ui, theme, |ui| {
                muted(ui, theme, &format!("Reading the {what}'s status..."));
            });
            return None;
        }
        Some(QueryResult::Unsupported { reason }) => {
            (Tone::Warn, "Details are not supported here", reason.clone())
        }
        Some(QueryResult::Error(error)) => (
            Tone::Bad,
            "The details could not be read",
            error.message.clone(),
        ),
    };
    section(ui, theme, |ui| notice(ui, theme, tone, title, &[line]));
    None
}
