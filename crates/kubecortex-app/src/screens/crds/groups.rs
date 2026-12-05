//! The kinds, by API group: a grid of panels, one per group, each kind a row (`CRD_GROUPS` in the
//! mock). A forbidden kind carries the `forbidden` badge. The filter matches a kind or a group
//! by name. Nothing here counts instances: discovery does not, and the mock's counts are samples.
//!
//! What discovery answered, when it is not a list of groups, is said in words (rule A1): not
//! answered yet, refused, failed, unsupported, empty, and partial naming what could not be read.

use super::Nav;
use crate::screens::states::{self, Body, Tone};
use crate::screens::{search_box, text_cell};
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{
    Align, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, WidgetInfo,
    WidgetType, vec2,
};
use kubecortex_core::{Access, ApiGroupKinds, CrdKind, QueryResult};

/// Narrowest a group's panel gets (`minmax(min(100%,230px),1fr)`).
const MIN_CARD: f32 = 230.0;
/// The gap between panels (`.grid{gap:14px}`).
const GAP: f32 = 14.0;
/// The width the filter and the count need on one line.
const FILTER_LINE: f32 = 480.0;
/// Height of one kind's row.
const KIND_ROW: f32 = 24.0;
/// Height of a group's heading and the space under it.
const HEADING: f32 = 30.0;
/// What a discovery that is not a list of groups calls the things it looks for.
const KINDS: &str = "custom resource kinds";

/// Draws the freshness line, the filter and the groups, or the state discovery is in. Returns
/// the kind the user clicked. `open` is the kind whose panel is open, highlighted.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (filter, cursor): (&mut String, &mut Option<CrdKind>),
    result: Option<&QueryResult<Vec<ApiGroupKinds>>>,
    open: Option<&CrdKind>,
    nav: &mut Nav,
) -> Option<CrdKind> {
    ctx.named_list_freshness_line(ui, result, KINDS, None);
    ui.add_space(12.0);
    let context = ctx.context().map_or("this context", |c| c.name.as_str());
    body(
        ui,
        &ctx.theme,
        (result, context),
        (filter, cursor),
        open,
        nav,
    )
}

/// "12 kinds in 6 API groups", counted from what discovery returned.
fn count_words(groups: &[ApiGroupKinds]) -> String {
    let kinds: usize = groups.iter().map(|g| g.kinds.len()).sum();
    let kind = if kinds == 1 { "kind" } else { "kinds" };
    let group = if groups.len() == 1 {
        "API group"
    } else {
        "API groups"
    };
    format!("{kinds} {kind} in {} {group}", groups.len())
}

/// The body for a discovery result. Separate from [`show`] so it needs only a theme.
pub(super) fn body(
    ui: &mut Ui,
    theme: &Theme,
    (result, context): (Option<&QueryResult<Vec<ApiGroupKinds>>>, &str),
    (filter, cursor): (&mut String, &mut Option<CrdKind>),
    open: Option<&CrdKind>,
    nav: &mut Nav,
) -> Option<CrdKind> {
    match states::classify(result) {
        Body::Connecting => {
            states::card(
                ui,
                theme,
                Tone::Info,
                theme::icons::PLUGS_CONNECTED,
                &format!("Discovering custom resources on {context}"),
                &[
                    "The kinds are found once, when the context opens. None is shown until that \
                     answers, which is not the same as having none."
                        .to_owned(),
                ],
            );
            None
        }
        Body::Forbidden(error) => {
            states::forbidden(
                ui,
                theme,
                "custom resource definitions",
                context,
                "this cluster",
                error,
            );
            None
        }
        Body::Failed(error) => {
            states::failed(ui, theme, KINDS, context, error);
            None
        }
        Body::Unsupported(reason) => {
            states::unsupported(ui, theme, KINDS, reason);
            None
        }
        Body::Rows { rows, missing, .. } => {
            if let Some(missing) = missing {
                partial(ui, theme, &missing.missing().unwrap_or_default());
            }
            if rows.is_empty() {
                empty(ui, theme, missing.is_some());
                return None;
            }
            groups(ui, theme, rows, (filter, cursor), (open, nav))
        }
    }
}

/// The banner of a partial discovery: what could not be checked is missing from the grid, not
/// listed as forbidden or as allowed.
fn partial(ui: &mut Ui, theme: &Theme, missing: &[String]) {
    let p = theme.palette;
    let title = if missing.is_empty() {
        "Partial list: part of what was asked is missing".to_owned()
    } else {
        format!(
            "Partial list: {} could not be checked and {} not listed",
            missing.len(),
            if missing.len() == 1 { "is" } else { "are" }
        )
    };
    states::warn_banner(ui, theme, &title, |ui| {
        for line in missing {
            ui.label(RichText::new(line).monospace().size(12.0).color(p.ink));
        }
        ui.label(
            RichText::new("A kind that is missing here is not the same as one that is forbidden.")
                .color(p.ink),
        );
    });
}

/// Discovery found no kinds.
fn empty(ui: &mut Ui, theme: &Theme, partial: bool) {
    let (title, line) = if partial {
        (
            "No kinds could be listed",
            "The ones that could not be checked are named above; they are not shown as empty.",
        )
    } else {
        (
            "No custom resource kinds in this cluster",
            "Discovery ran when the context opened and found none. That is a result, not a failure.",
        )
    };
    states::card(
        ui,
        theme,
        Tone::Quiet,
        theme::icons::BRACKETS_CURLY,
        title,
        &[line.to_owned()],
    );
}

/// The filter and the grid of groups.
fn groups(
    ui: &mut Ui,
    theme: &Theme,
    all: &[ApiGroupKinds],
    (filter, cursor): (&mut String, &mut Option<CrdKind>),
    (open, nav): (Option<&CrdKind>, &mut Nav),
) -> Option<CrdKind> {
    // Beside a pane the count stands under the filter: it would widen the list into the pane.
    let narrow = ui.available_width() < FILTER_LINE;
    ui.horizontal(|ui| {
        let search = search_box(ui, theme, filter, "Filter by kind or API group");
        if std::mem::take(&mut nav.focus_filter) {
            search.request_focus();
        }
        if !narrow {
            ui.label(RichText::new(count_words(all)).color(theme.palette.ink_3));
        }
    });
    if narrow {
        ui.label(RichText::new(count_words(all)).color(theme.palette.ink_3));
    }
    ui.add_space(12.0);
    let shown = visible(all, filter);
    if shown.is_empty() {
        states::no_match(ui, theme, "kinds", filter.trim());
        return None;
    }
    // The cursor moves over the kinds as shown, group after group; `Open` picks its kind.
    let flat: Vec<&CrdKind> = shown.iter().flat_map(|g| g.kinds.iter()).collect();
    let at = cursor
        .as_ref()
        .and_then(|c| flat.iter().position(|k| *k == c));
    let step = std::mem::take(&mut nav.step);
    if step != 0 {
        *cursor = super::step_index(at, step, flat.len())
            .and_then(|target| flat.get(target))
            .map(|k| (*k).clone());
    }
    let mut picked = None;
    if std::mem::take(&mut nav.open) {
        picked = cursor.clone().filter(|c| flat.contains(&c));
    }
    egui::ScrollArea::vertical()
        .id_salt("crds-groups")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            grid(ui, theme, &shown, (open, cursor.as_ref()), &mut picked);
        });
    picked
}

/// The groups that match `filter`, with the kinds that match: a group whose own name matches keeps
/// all its kinds. Matching ignores case. An empty filter keeps everything, in the engine's order.
pub(super) fn visible(all: &[ApiGroupKinds], filter: &str) -> Vec<ApiGroupKinds> {
    let needle = filter.trim().to_lowercase();
    all.iter()
        .filter_map(|group| {
            if needle.is_empty() || group.group.to_lowercase().contains(&needle) {
                return Some(group.clone());
            }
            let kinds: Vec<CrdKind> = group
                .kinds
                .iter()
                .filter(|k| {
                    k.kind.to_lowercase().contains(&needle)
                        || k.plural.to_lowercase().contains(&needle)
                })
                .cloned()
                .collect();
            (!kinds.is_empty()).then(|| ApiGroupKinds {
                group: group.group.clone(),
                kinds,
            })
        })
        .collect()
}

/// How many panels fit side by side in `width`, at least one.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn columns_in(width: f32, most: usize) -> usize {
    let mut columns: u16 = 1;
    while usize::from(columns) < most
        && f32::from(columns + 1) * MIN_CARD + f32::from(columns) * GAP <= width
    {
        columns += 1;
    }
    usize::from(columns)
}

/// The panels, `columns_in` to a row, each row as tall as its tallest panel (a CSS grid
/// stretches its items).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn grid(
    ui: &mut Ui,
    theme: &Theme,
    groups: &[ApiGroupKinds],
    marks: (Option<&CrdKind>, Option<&CrdKind>),
    picked: &mut Option<CrdKind>,
) {
    let width = ui.available_width();
    let columns = columns_in(width, groups.len());
    let card = (width - GAP * f32::from(u16::try_from(columns - 1).unwrap_or(0)))
        / f32::from(u16::try_from(columns).unwrap_or(1));
    for row in groups.chunks(columns) {
        let most = row.iter().map(|g| g.kinds.len()).max().unwrap_or(0);
        let height = HEADING + KIND_ROW * f32::from(u16::try_from(most).unwrap_or(u16::MAX));
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for group in row {
                if let Some(crd) = group_panel(ui, theme, group, (card, height), marks) {
                    *picked = Some(crd);
                }
            }
        });
        ui.add_space(GAP);
    }
}

/// One group's panel (`.panel`): the group's name, then a row per kind. `size` is the outer width
/// and the height of the content.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn group_panel(
    ui: &mut Ui,
    theme: &Theme,
    group: &ApiGroupKinds,
    (width, height): (f32, f32),
    (open, cursor): (Option<&CrdKind>, Option<&CrdKind>),
) -> Option<CrdKind> {
    let p = theme.palette;
    let mut picked = None;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            // The grid row is `horizontal_top`; the panel's own content runs top down.
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.set_width(width - 34.0);
                ui.set_min_height(height);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(
                    egui::Label::new(
                        RichText::new(&group.group)
                            .font(theme::semibold_font(14.0))
                            .color(p.ink),
                    )
                    .truncate(),
                );
                ui.add_space(20.0);
                for kind in &group.kinds {
                    if kind_row(ui, theme, kind, (open == Some(kind), cursor == Some(kind))) {
                        picked = Some(kind.clone());
                    }
                }
            });
        });
    picked
}

/// One kind's row: its name, and on the right where its instances live, or the `forbidden`
/// badge. True when clicked.
fn kind_row(ui: &mut Ui, theme: &Theme, kind: &CrdKind, (open, cursor): (bool, bool)) -> bool {
    let p = theme.palette;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), KIND_ROW), Sense::click());
    let label = match kind.access {
        Access::Listable => kind.kind.clone(),
        Access::Forbidden => format!("{} (forbidden)", kind.kind),
    };
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    let response = response.on_hover_text(match kind.access {
        Access::Listable => format!("{}/{}", kind.group, kind.version),
        Access::Forbidden => {
            "Your credentials are not allowed to list this kind. Opening it says why.".to_owned()
        }
    });
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if cursor {
        // The key cursor: the row `Open` would open.
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme.radii.s), p.sheet_2);
    }
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let name = RichText::new(&kind.kind);
    row.add(
        egui::Label::new(if open {
            name.font(theme::semibold_font(13.0)).color(p.accent)
        } else {
            name.color(p.ink)
        })
        .selectable(false),
    );
    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        match kind.access {
            Access::Listable => text_cell(
                ui,
                RichText::new(if kind.namespaced {
                    "namespaced"
                } else {
                    "cluster"
                })
                .size(12.0)
                .color(p.ink_3),
            ),
            Access::Forbidden => badge_warn(ui, theme, "forbidden"),
        }
    });
    if response.double_clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(expand_id(), true));
    }
    response.clicked()
}

/// Where a double click on a kind leaves its mark for [`take_expand`].
fn expand_id() -> egui::Id {
    egui::Id::new("crds-kind-double-clicked")
}

/// Whether a kind was double clicked since the last call.
pub(super) fn take_expand(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(expand_id()))
        .unwrap_or(false)
}

/// `.badge.warn`.
fn badge_warn(ui: &mut Ui, theme: &Theme, text: &str) {
    let p = theme.palette;
    Frame::new()
        .fill(p.warn_soft)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 0))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(text).size(11.0).color(p.warn)).selectable(false),
            );
        });
}
