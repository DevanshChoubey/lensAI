//! The parts of a section: values in two columns, tables, requests and containers.

use super::{Look, fold, pill_tone, pods};
use crate::menu::{self, Ask, Pressed};
use crate::screens::events::{Target, link_for_object};
use crate::screens::link_cell;
use crate::screens::pill::pill;
use crate::shell::{NavItem, format_date_time};
use crate::theme;
use egui::{
    CornerRadius, FontId, Frame, Id, Label, Margin, RichText, Sense, TextEdit, TextStyle,
    TextWrapMode, Ui, WidgetText, vec2,
};
use kubecortex_core::{
    ContainerSpec, DetailsFact, DetailsPart, DetailsValue, ObjectRef, ResourceKind, ResourceShare,
    ShareUnit, age_since,
};
use std::time::SystemTime;

/// The room a label has beside its value.
const KEY_ROOM: f32 = 240.0;
/// More pairs than this start cut to [`FEW`], with a button for the rest.
const MANY: usize = 8;
const FEW: usize = 6;
/// More text than this starts folded, with its size and a button for the whole.
const LONG: usize = 240;

pub(super) fn show(ui: &mut Ui, look: Look<'_>, parts: &[DetailsPart]) {
    let p = look.theme.palette;
    for (index, part) in parts.iter().enumerate() {
        ui.push_id(index, |ui| match part {
            DetailsPart::Facts(facts) => two_columns(
                ui,
                Look {
                    code: false,
                    ..look
                },
                facts,
            ),
            DetailsPart::Pairs(pairs) => some_pairs(ui, look, pairs),
            DetailsPart::Share(share) => bar(ui, look, share),
            DetailsPart::Table { columns, rows } => table(ui, look, columns, rows),
            DetailsPart::Pods(table) => pods::show(ui, look, table),
            DetailsPart::Container(container) => {
                if index > 0 {
                    ui.separator();
                }
                one_container(ui, look, container);
            }
            DetailsPart::Missing(text) => {
                Frame::new()
                    .fill(p.warn_soft)
                    .corner_radius(CornerRadius::same(look.theme.radii.m))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let icon = RichText::new(theme::icons::WARNING);
                            ui.label(icon.size(15.0).color(p.warn));
                            ui.add(Label::new(RichText::new(text).color(p.ink)).wrap());
                        });
                    });
                ui.add_space(8.0);
            }
            DetailsPart::Note(text) => {
                ui.add(Label::new(RichText::new(text).size(12.0).color(p.ink_3)).wrap());
            }
            DetailsPart::Section(section) => fold(ui, look, 0, section, true),
        });
    }
}

/// The room a label has, so the values of a pane line up.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(in crate::screens) fn key_width(ui: &Ui) -> f32 {
    KEY_ROOM.min(ui.available_width() * 0.42)
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn two_columns(ui: &mut Ui, look: Look<'_>, facts: &[DetailsFact]) {
    let p = look.theme.palette;
    let room = ui.available_width();
    let key = key_width(ui);
    for (index, fact) in facts.iter().enumerate() {
        ui.push_id(index, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(14.0, 2.0);
                ui.vertical(|ui| {
                    ui.set_width(key);
                    let label = RichText::new(&fact.label).color(p.ink_3);
                    let label = if look.code {
                        label.monospace().size(12.0)
                    } else {
                        label
                    };
                    ui.add(Label::new(label).wrap());
                });
                ui.vertical(|ui| {
                    ui.set_width((room - key - 14.0).max(40.0));
                    for (n, line) in fact.lines.iter().enumerate() {
                        ui.push_id(n, |ui| value(ui, look, line, true));
                    }
                });
            });
        });
        ui.add_space(7.0);
    }
}

/// A long list of pairs starts cut; all of it comes with a filter.
fn some_pairs(ui: &mut Ui, look: Look<'_>, pairs: &[DetailsFact]) {
    if pairs.len() <= MANY {
        return two_columns(ui, look, pairs);
    }
    let id = ui.id().with("all");
    let mut filter: Option<String> = ui.data(|d| d.get_temp(id));
    if let Some(words) = &mut filter {
        let hint = format!("Filter {}", pairs.len());
        ui.add(
            TextEdit::singleline(words)
                .hint_text(hint)
                .desired_width(KEY_ROOM),
        );
        ui.add_space(8.0);
        let wanted = words.trim().to_lowercase();
        let found: Vec<DetailsFact> = pairs
            .iter()
            .filter(|pair| {
                let text = |line: &DetailsValue| {
                    matches!(line, DetailsValue::Text(t) if t.to_lowercase().contains(&wanted))
                };
                pair.label.to_lowercase().contains(&wanted) || pair.lines.iter().any(text)
            })
            .cloned()
            .collect();
        if found.is_empty() {
            ui.label(RichText::new("None match the filter.").color(look.theme.palette.ink_3));
        }
        two_columns(ui, look, &found);
        if more(ui, look, "Show fewer") {
            ui.data_mut(|d| d.remove::<String>(id));
        } else {
            ui.data_mut(|d| d.insert_temp(id, words.clone()));
        }
        return;
    }
    two_columns(ui, look, pairs.get(..FEW).unwrap_or(pairs));
    if more(ui, look, &format!("Show all {}", pairs.len())) {
        ui.data_mut(|d| d.insert_temp(id, String::new()));
    }
}

/// A button that reads as a link.
pub(super) fn more(ui: &mut Ui, look: Look<'_>, words: &str) -> bool {
    ui.link(RichText::new(words).color(look.theme.palette.info))
        .clicked()
}

/// One line of a value. `exact` shows a time with its date, else how long ago it was.
pub(super) fn value(ui: &mut Ui, look: Look<'_>, line: &DetailsValue, exact: bool) {
    let p = look.theme.palette;
    let quiet = |text: String| RichText::new(text).color(p.ink_3);
    match line {
        DetailsValue::Text(text) => long_text(ui, look, text),
        DetailsValue::Status { tone, label } => {
            pill(ui, &p, pill_tone(*tone), label);
        }
        DetailsValue::Time(at) => time(ui, look, *at, exact),
        DetailsValue::Ref {
            before,
            name,
            target,
            after,
        } => {
            // As high as a line of text, so it stands level with its label.
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if !before.is_empty() {
                    ui.label(RichText::new(before).color(p.ink));
                }
                match target {
                    Some(target) => link(ui, look, name, target),
                    None => {
                        ui.label(RichText::new(name).color(p.ink));
                    }
                }
                if !after.is_empty() {
                    ui.label(RichText::new(after).color(p.ink));
                }
            });
        }
        DetailsValue::Withheld { bytes, reason } => {
            let size = ShareUnit::Bytes.text(*bytes);
            ui.add(Label::new(quiet(format!("{size}, not shown: {reason}"))).wrap());
        }
        DetailsValue::Unset(words) => {
            ui.label(quiet(words.clone()));
        }
        DetailsValue::Unknown { reason } => {
            ui.add(Label::new(quiet(format!("unknown: {reason}"))).wrap());
        }
    }
}

fn time(ui: &mut Ui, look: Look<'_>, at: SystemTime, exact: bool) {
    let p = look.theme.palette;
    let date = format_date_time(at, look.zone);
    let age = age_since(at, look.now);
    if exact {
        ui.label(RichText::new(format!("{date}, {age} ago")).color(p.ink));
    } else {
        ui.label(RichText::new(age).color(p.ink_3))
            .on_hover_text(date);
    }
}

/// A value as it is; a very long one starts folded and says how long it is.
fn long_text(ui: &mut Ui, look: Look<'_>, text: &str) {
    let p = look.theme.palette;
    let whole = |ui: &mut Ui, text: &str| {
        ui.add(Label::new(RichText::new(text).color(p.ink)).wrap());
    };
    let cut = text
        .char_indices()
        .nth(LONG)
        .map_or(text.len(), |(at, _)| at);
    let few_lines: usize = text.split_inclusive('\n').take(3).map(str::len).sum();
    let cut = cut.min(few_lines);
    if cut >= text.len() {
        return whole(ui, text);
    }
    let id = ui.id().with("whole");
    let open = ui.data(|d| d.get_temp(id)).unwrap_or(false);
    if open {
        whole(ui, text);
    } else {
        whole(
            ui,
            &format!("{}\u{2026}", text.get(..cut).unwrap_or_default().trim_end()),
        );
    }
    let size = ShareUnit::Bytes.text(u64::try_from(text.len()).unwrap_or(u64::MAX));
    let words = if open {
        "Show less".to_owned()
    } else {
        format!("Show all ({size})")
    };
    if more(ui, look, &words) {
        ui.data_mut(|d| d.insert_temp(id, !open));
    }
}

/// The screen that shows this kind of object.
fn screen_of(target: &ObjectRef) -> Option<NavItem> {
    if target.kind == ResourceKind::Pod {
        return Some(NavItem::Pods);
    }
    match link_for_object(target) {
        Some(Target::Screen(item)) => Some(item),
        Some(Target::Pod { .. }) | None => None,
    }
}

/// An object's name. A click opens a pod here, and another object in a tab of its own, so the one
/// being looked at stays.
fn link(ui: &mut Ui, look: Look<'_>, name: &str, target: &ObjectRef) {
    let Some(item) = screen_of(target) else {
        ui.label(RichText::new(name).color(look.theme.palette.ink));
        return;
    };
    let response = link_cell(ui, look.theme, name);
    let open = match menu::object(&response, item, target) {
        Pressed::Nothing => response.clicked().then(|| target.clone()),
        Pressed::Open(wanted) => Some(wanted),
        Pressed::NewTab => None,
    };
    if let Some(object) = open {
        go(ui, item, object);
    }
}

/// Opens `object`.
pub(super) fn go(ui: &Ui, item: NavItem, object: ObjectRef) {
    let ask = if object.kind == ResourceKind::Pod {
        Ask::Open(object)
    } else {
        Ask::ObjectTab {
            item,
            object,
            logs: false,
        }
    };
    menu::ask(ui.ctx(), ask);
}

/// What is requested of what there is; no bar when the share is not known.
#[expect(
    clippy::float_arithmetic,
    clippy::cast_precision_loss,
    reason = "layout in points (rule A8)"
)]
fn bar(ui: &mut Ui, look: Look<'_>, share: &ResourceShare) {
    let p = look.theme.palette;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&share.label)
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(share.text()).size(12.0).color(p.ink_2));
        });
    });
    if let Some(percent) = share.percent() {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
        let round = CornerRadius::same(3);
        ui.painter().rect_filled(rect, round, p.sheet_3);
        let mut full = rect;
        full.set_width(rect.width() * percent.min(100) as f32 / 100.0);
        ui.painter().rect_filled(full, round, p.ink_2);
    }
    ui.add_space(10.0);
}

fn one_container(ui: &mut Ui, look: Look<'_>, container: &ContainerSpec) {
    let p = look.theme.palette;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&container.name)
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
        if let Some((tone, label)) = &container.state {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                pill(ui, &p, pill_tone(*tone), label);
            });
        }
    });
    if !container.image.is_empty() {
        let image = RichText::new(&container.image)
            .monospace()
            .size(12.0)
            .color(p.ink_3);
        ui.add(Label::new(image).wrap());
    }
    ui.add_space(6.0);
    show(ui, Look { code: true, ..look }, &container.parts);
    ui.add_space(6.0);
}

/// How wide a cell would be on one line.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn natural(ui: &Ui, text: &str, pill: bool) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    let galley =
        WidgetText::from(text).into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, font);
    galley.size().x + if pill { 28.0 } else { 0.0 }
}

/// Column widths: each as wide as its longest cell, the widest ones narrowed until all fit.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn fit_widths(mut widths: Vec<f32>, gap: f32, room: f32) -> Vec<f32> {
    let gaps = gap * widths.iter().skip(1).map(|_| 1.0).sum::<f32>();
    let room = (room - gaps).max(40.0);
    while widths.iter().sum::<f32>() > room + 0.5 {
        let most = widths.iter().copied().fold(0.0, f32::max);
        let next = widths
            .iter()
            .copied()
            .filter(|w| *w < most)
            .fold(0.0, f32::max);
        let count: f32 = widths.iter().filter(|w| **w >= most).map(|_| 1.0).sum();
        let over = widths.iter().sum::<f32>() - room;
        let to = (most - over / count).max(next);
        for width in widths.iter_mut().filter(|w| **w >= most) {
            *width = to;
        }
    }
    widths
}

fn table(ui: &mut Ui, look: Look<'_>, columns: &[String], rows: &[Vec<DetailsValue>]) {
    const GAP: f32 = 18.0;
    let p = look.theme.palette;
    let small = |text: &String| {
        RichText::new(text)
            .font(FontId::proportional(12.0))
            .color(p.ink_3)
    };
    let mut widths: Vec<f32> = columns.iter().map(|c| natural(ui, c, false)).collect();
    for row in rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            let own = match cell {
                DetailsValue::Text(t) | DetailsValue::Unset(t) => natural(ui, t, false),
                DetailsValue::Status { label, .. } => natural(ui, label, true),
                DetailsValue::Ref {
                    before,
                    name,
                    after,
                    ..
                } => natural(ui, &format!("{before}{name}{after}"), false),
                DetailsValue::Time(_) => 60.0,
                DetailsValue::Withheld { .. } | DetailsValue::Unknown { .. } => 200.0,
            };
            *width = width.max(own);
        }
    }
    let widths = fit_widths(widths, GAP, ui.available_width());
    let total = ui.available_width();
    let line = |ui: &mut Ui, cell: &mut dyn FnMut(&mut Ui, usize)| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (index, width) in widths.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(*width);
                    ui.push_id(index, |ui| cell(ui, index));
                });
            }
        });
        ui.add_space(6.0);
        let (rect, _) = ui.allocate_exact_size(vec2(total, 1.0), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, p.line);
        ui.add_space(6.0);
    };
    line(ui, &mut |ui, i| {
        if let Some(title) = columns.get(i) {
            ui.label(small(title));
        }
    });
    let all = ui.id().with("rows");
    let open = rows.len() <= pods::FIRST || ui.data(|d| d.get_temp(all)).unwrap_or(false);
    let shown = if open { rows.len() } else { pods::FIRST };
    for (n, row) in rows.iter().take(shown).enumerate() {
        ui.push_id(n, |ui| {
            line(ui, &mut |ui, i| {
                if let Some(cell) = row.get(i) {
                    value(ui, look, cell, false);
                }
            });
        });
    }
    if !open && more(ui, look, &format!("Show all {}", rows.len())) {
        ui.data_mut(|d| d.insert_temp(all, true));
    }
}

/// The id a list's "Show all" is remembered under.
pub(super) fn all_id(ui: &Ui) -> Id {
    ui.id().with("all-pods")
}
