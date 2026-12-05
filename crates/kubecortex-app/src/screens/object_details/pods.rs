//! The pods of an object, drawn as the Pods screen draws them: the same table, with its hover,
//! click and right-click menu. A wide pane has every column, a narrow one those that say how the
//! pods are.

use super::{Look, parts};
use crate::screens::name_cell::{self, name_cell};
use crate::screens::pill::{PillTone, pill};
use crate::screens::table::{self, Column, HEADER_HEIGHT, Sort, TableSpec};
use crate::screens::text_cell;
use crate::shell::NavItem;
use crate::theme;
use egui::{RichText, Ui, UiBuilder, vec2};
use kubecortex_core::{DetailsPod, DetailsPods, ObjectRef, ResourceKind, ShareUnit, age_since};

/// How many rows a list starts with.
pub(super) const FIRST: usize = 10;
/// A pane this wide has room for every column.
const WIDE: f32 = 800.0;
/// More restarts than this are drawn in the failing colour, as on the Pods screen.
const MANY_RESTARTS: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Name,
    Namespace,
    Endpoint,
    Address,
    Status,
    Ready,
    Restarts,
    Cpu,
    Memory,
    Age,
}

/// Each column with its heading, width, and whether a narrow pane has it.
const CELLS: [(Cell, &str, Option<f32>, bool); 10] = [
    (Cell::Name, "Name", None, true),
    (Cell::Namespace, "Namespace", Some(120.0), false),
    (Cell::Endpoint, "Endpoint", Some(110.0), true),
    (Cell::Address, "Address", Some(110.0), false),
    (Cell::Status, "Status", Some(160.0), true),
    (Cell::Ready, "Ready", Some(66.0), false),
    (Cell::Restarts, "Restarts", Some(78.0), true),
    (Cell::Cpu, "CPU", Some(70.0), false),
    (Cell::Memory, "Memory", Some(94.0), false),
    (Cell::Age, "Age", Some(74.0), true),
];

fn shown(cell: Cell, table: &DetailsPods) -> bool {
    match cell {
        Cell::Namespace => table.by_namespace,
        Cell::Endpoint | Cell::Address => table.pods.iter().any(|p| p.endpoint.is_some()),
        Cell::Cpu | Cell::Memory => table.no_usage.is_none(),
        Cell::Name | Cell::Status | Cell::Ready | Cell::Restarts | Cell::Age => true,
    }
}

fn object(pod: &DetailsPod, context: &kubecortex_core::ContextId) -> ObjectRef {
    ObjectRef {
        context: context.clone(),
        namespace: Some(pod.row.namespace.clone()),
        kind: ResourceKind::Pod,
        name: pod.row.name.clone(),
    }
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show(ui: &mut Ui, look: Look<'_>, pods: &DetailsPods) {
    let p = look.theme.palette;
    let wide = ui.available_width() >= WIDE;
    let columns = CELLS.map(|(cell, title, width, narrow)| Column {
        title,
        width,
        min_width: 120.0,
        right: matches!(
            cell,
            Cell::Ready | Cell::Restarts | Cell::Cpu | Cell::Memory | Cell::Age
        ),
        enabled: shown(cell, pods) && (wide || narrow),
        optional: !matches!(cell, Cell::Name | Cell::Status | Cell::Endpoint),
    });
    let all = parts::all_id(ui);
    let open = pods.pods.len() <= FIRST || ui.data(|d| d.get_temp(all)).unwrap_or(false);
    let count = if open { pods.pods.len() } else { FIRST };
    // The table scrolls inside a box of its own: one as tall as its rows leaves the wheel to the
    // pane.
    let rows = f32::from(u16::try_from(count).unwrap_or(u16::MAX));
    let height = HEADER_HEIGHT + rows * table::row_height(ui.ctx());
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    let mut inside = ui.new_child(UiBuilder::new().max_rect(rect));
    inside.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let spec = TableSpec {
        id: "details-pods",
        columns: &columns,
        sort: Sort {
            column: usize::MAX,
            descending: false,
        },
        row_count: count,
    };
    let mut events = table::show(
        &mut inside,
        look.theme,
        &spec,
        &|_| false,
        &mut |ui, row, col| {
            if let (Some(pod), Some((cell, ..))) = (pods.pods.get(row), CELLS.get(col)) {
                draw(ui, look, *cell, pod);
            }
        },
    );
    let of = |row: usize| pods.pods.get(row).map(|pod| object(pod, look.context));
    events.menus(NavItem::Pods, &of, count);
    if let Some(pod) = events.row_clicked.and_then(of) {
        parts::go(ui, NavItem::Pods, pod);
    }
    if !open && parts::more(ui, look, &format!("Show all {}", pods.pods.len())) {
        ui.data_mut(|d| d.insert_temp(all, true));
    }
    if let Some(why) = &pods.no_usage {
        ui.add_space(6.0);
        let words = format!("CPU and memory are not shown: {why}.");
        ui.label(RichText::new(words).size(12.0).color(p.ink_3));
    }
}

fn draw(ui: &mut Ui, look: Look<'_>, cell: Cell, pod: &DetailsPod) {
    let p = look.theme.palette;
    let row = &pod.row;
    let plain = |ui: &mut Ui, text: String| text_cell(ui, RichText::new(text).color(p.ink));
    match cell {
        Cell::Name => {
            let font = name_cell::body(ui);
            name_cell(ui, &row.name, font, p.ink);
        }
        Cell::Namespace => {
            let font = name_cell::body(ui);
            name_cell(ui, &row.namespace, font, p.ink_3);
        }
        Cell::Endpoint => match &pod.endpoint {
            Some((true, _)) => {
                pill(ui, &p, PillTone::Ok, "Ready");
            }
            Some((false, _)) => {
                pill(ui, &p, PillTone::Bad, "Not ready");
            }
            None => {}
        },
        Cell::Address => {
            let address = pod.endpoint.as_ref().map(|(_, address)| address.clone());
            plain(ui, address.unwrap_or_default());
        }
        Cell::Status => {
            pill(ui, &p, super::pill_tone(pod.tone), &row.status);
        }
        Cell::Ready => plain(ui, format!("{}/{}", row.ready.ready, row.ready.total)),
        Cell::Restarts => {
            let text = RichText::new(row.restarts.to_string());
            text_cell(
                ui,
                if row.restarts > MANY_RESTARTS {
                    text.font(theme::semibold_font(13.0)).color(p.bad)
                } else {
                    text.color(p.ink_3)
                },
            );
        }
        Cell::Cpu => usage(ui, look, pod.usage.map(|(cpu, _)| format!("{cpu}m"))),
        Cell::Memory => {
            usage(
                ui,
                look,
                pod.usage.map(|(_, bytes)| ShareUnit::Bytes.text(bytes)),
            );
        }
        Cell::Age => {
            let age = row
                .created
                .map_or_else(|| "unknown".to_owned(), |at| age_since(at, look.now));
            text_cell(ui, RichText::new(age).color(p.ink_3));
        }
    }
}

/// No sample is not zero (rule A1).
fn usage(ui: &mut Ui, look: Look<'_>, figure: Option<String>) {
    let p = look.theme.palette;
    match figure {
        Some(figure) => text_cell(ui, RichText::new(figure).color(p.ink)),
        None => {
            ui.label(RichText::new("\u{2013}").color(p.ink_3))
                .on_hover_text("Not reported");
        }
    }
}
