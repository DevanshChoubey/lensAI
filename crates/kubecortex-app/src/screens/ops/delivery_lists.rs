//! The lower half of the Delivery home (Wave 29, "Delivery home (Wave 29)" in
//! `design/mock/index.html`): Needs attention, Recent activity and the Flux sources strip.
//!
//! The lines and events are the engine's (`attention_lines`, `recent_events`, `source_failing`);
//! the only state kept here is whether the attention list is expanded, in egui's memory (rule C5
//! allows the view its own memory, never a figure).

use super::issue_line::{self, ListIssue};
use super::{HomePick, common};
use crate::screens::pill::{self, PillTone};
use crate::shell::{ContentCtx, OpsScreen};
use egui::{
    Align, Button, Color32, CornerRadius, CursorIcon, Frame, Label, Layout, Margin, Rect, RichText,
    Sense, Shape, Stroke, Ui, vec2,
};
use kubecortex_core::{
    AttentionLine, FacetPicks, FluxResourceKind, FluxRow, GitOpsEvent, GitOpsItem, IssueLevel,
    RolloutActivity, RolloutRow, age_since, recent_events, rollout_activity, source_failing,
};
use std::time::SystemTime;

/// The reading of one listing: its rows, or why there are none to count yet.
pub(super) type Reading<'a, T> = Result<&'a [T], Gap>;

/// Why a listing has no rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Gap {
    /// It has not answered yet.
    Waiting,
    /// It said why it could not be read (an unsupported value, a refusal, an error).
    Unread(String),
}

/// How many Needs attention lines show before "+N more issues".
pub(super) const ATTENTION_CAP: usize = 5;

/// How many Recent activity rows show.
const ACTIVITY_ROWS: usize = 6;

/// How many attention lines are drawn: the first [`ATTENTION_CAP`], or all of them when expanded.
pub(super) fn visible(total: usize, expanded: bool) -> usize {
    if expanded {
        total
    } else {
        total.min(ATTENTION_CAP)
    }
}

/// Lays out one row of cells side by side in `parts`' proportions (`fr` units), `gap` points
/// apart, and draws each with `add`. Returns what each cell returned, in order.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn fr_row<T: Copy, R>(
    ui: &mut Ui,
    gap: f32,
    parts: &[(f32, T)],
    mut add: impl FnMut(&mut Ui, T) -> R,
) -> Vec<R> {
    let total: f32 = parts.iter().map(|(share, _)| *share).sum();
    let gaps: f32 = parts.iter().skip(1).map(|_| gap).sum();
    let usable = (ui.available_width() - gaps).max(0.0);
    let mut out = Vec::with_capacity(parts.len());
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (share, item) in parts {
            let width = usable * share / total;
            let cell =
                ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    add(ui, *item)
                });
            out.push(cell.inner);
        }
    });
    out
}

/// A bordered section of the home: the mock's `.w29ds` (its own padding inside).
fn section_frame(ui: &mut Ui, ctx: &ContentCtx<'_>, add: impl FnOnce(&mut Ui)) {
    let theme = ctx.theme;
    Frame::new()
        .fill(theme.palette.sheet)
        .stroke(Stroke::new(1.0, theme.palette.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin {
            left: 0,
            right: 0,
            top: 10,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// Content indented by `px` on both sides inside a section.
fn indented(ui: &mut Ui, px: i8, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(px, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// A section's heading: its title, an optional muted count, and an optional link on the right.
/// Returns whether the link was clicked.
fn heading_line(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    title: &str,
    count: Option<String>,
    link: Option<&str>,
) -> bool {
    let p = ctx.theme.palette;
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(
            RichText::new(title)
                .font(crate::theme::semibold_font(13.0))
                .color(p.ink),
        );
        if let Some(count) = count {
            ui.label(RichText::new(count).color(p.ink_3));
        }
        if let Some(link) = link {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                let response = ui.add(Button::new(RichText::new(link).color(p.ink_2)).frame(false));
                clicked = response.on_hover_cursor(CursorIcon::PointingHand).clicked();
            });
        }
    });
    clicked
}

/// The Needs attention panel. Returns the row whose object was clicked.
pub(super) fn attention(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    lines: &[AttentionLine],
) -> Option<HomePick> {
    let p = ctx.theme.palette;
    let expand_id = ui.make_persistent_id("delivery-attention-expanded");
    let expanded = ui.data(|d| d.get_temp::<bool>(expand_id)).unwrap_or(false);
    let total = lines.len();
    let mut picked = None;
    section_frame(ui, ctx, |ui| {
        heading_line(ui, ctx, "Needs attention", Some(total.to_string()), None);
        ui.add_space(4.0);
        indented(ui, 10, |ui| {
            if lines.is_empty() {
                common::muted(ui, &ctx.theme, "Nothing the tools report needs attention.");
            }
            for (index, line) in lines.iter().take(visible(total, expanded)).enumerate() {
                if let Some(pick) = attention_row(ui, ctx, index, line)
                    && picked.is_none()
                {
                    picked = Some(pick);
                }
            }
        });
        if total > ATTENTION_CAP {
            let more = total - ATTENTION_CAP;
            let words = if expanded {
                "Show fewer".to_owned()
            } else if more == 1 {
                "+1 more issue".to_owned()
            } else {
                format!("+{more} more issues")
            };
            indented(ui, 14, |ui| {
                let response =
                    ui.add(Button::new(RichText::new(words).color(p.ink_2)).frame(false));
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    ui.data_mut(|d| d.insert_temp(expand_id, !expanded));
                }
            });
        }
    });
    picked
}

/// One attention line (the mock's `.w29il`): a coloured edge, an icon, the level word in its
/// colour, the title, the object as a link and a chevron. The whole row opens the object too.
fn attention_row(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    index: usize,
    line: &AttentionLine,
) -> Option<HomePick> {
    let p = ctx.theme.palette;
    let (color, icon) = match line.level {
        IssueLevel::Failed | IssueLevel::Failing => (p.bad, egui_phosphor::regular::WARNING_CIRCLE),
        IssueLevel::Warning => (p.warn, egui_phosphor::regular::WARNING),
    };
    let background = ui.painter().add(Shape::Noop);
    let mut picked = None;
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(10.0);
        ui.label(RichText::new(icon).size(15.0).color(color));
        ui.label(RichText::new(line.level.label()).color(color).strong());
        ui.label(RichText::new(&line.title).color(p.ink));
        let object_link = ui
            .add(Button::new(RichText::new(&line.object).color(p.ink_2).underline()).frame(false));
        if object_link
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
        {
            picked = Some(open_pick(line));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(10.0);
            ui.label(RichText::new(egui_phosphor::regular::CARET_RIGHT).color(p.ink_3));
        });
    });
    let rect = row.response.rect.expand2(vec2(0.0, 4.0));
    let whole = ui.interact(rect, ui.id().with(("attention-row", index)), Sense::click());
    let fill = if whole.hovered() {
        p.sheet_2
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().set(
        background,
        Shape::rect_filled(rect, CornerRadius::same(ctx.theme.radii.s), fill),
    );
    ui.painter().rect_filled(
        Rect::from_min_size(rect.left_top(), vec2(2.0, rect.height())),
        CornerRadius::ZERO,
        color,
    );
    ui.add_space(8.0);
    if whole.clicked() && picked.is_none() {
        picked = Some(open_pick(line));
    }
    picked
}

/// What a line opens: its object's row on the screen of its tool.
fn open_pick(line: &AttentionLine) -> HomePick {
    let screen = if line.tool == "Rollouts" {
        OpsScreen::Rollouts
    } else {
        OpsScreen::ArgoApps
    };
    HomePick::Open(screen, line.key.clone())
}

/// One line of Recent activity: an Argo CD or Flux object's last event, or a rollout's pause.
enum Recent<'a> {
    GitOps(&'a GitOpsItem),
    Rollout(RolloutActivity),
}

impl Recent<'_> {
    fn at(&self) -> Option<SystemTime> {
        match self {
            Self::GitOps(item) => item.activity.at,
            Self::Rollout(line) => Some(line.at),
        }
    }
}

/// The Recent activity panel: the newest events across the tools, newest first (the engine's
/// `recent_events` and `rollout_activity`, merged by time; on a tie Argo CD and Flux come
/// first). Each row: its age, its tool, its object and the event's words, in the failure colour
/// when it failed. "View all" opens the list unfiltered.
pub(super) fn activity(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (items, rollouts): (&[GitOpsItem], &[RolloutRow]),
) -> Option<HomePick> {
    let mut picked = None;
    let mut events: Vec<Recent<'_>> = recent_events(items, ACTIVITY_ROWS)
        .into_iter()
        .map(Recent::GitOps)
        .chain(rollout_activity(rollouts).into_iter().map(Recent::Rollout))
        .collect();
    events.sort_by_key(|e| std::cmp::Reverse(e.at()));
    events.truncate(ACTIVITY_ROWS);
    section_frame(ui, ctx, |ui| {
        if heading_line(ui, ctx, "Recent activity", None, Some("View all")) {
            picked = Some(HomePick::Filter(
                OpsScreen::ArgoApps,
                None,
                FacetPicks::new(),
            ));
        }
        ui.add_space(4.0);
        indented(ui, 6, |ui| {
            if events.is_empty() {
                common::muted(
                    ui,
                    &ctx.theme,
                    "No object records when its last event happened.",
                );
            }
            for (index, event) in events.iter().enumerate() {
                if let Some(pick) = activity_row(ui, ctx, index, event)
                    && picked.is_none()
                {
                    picked = Some(pick);
                }
            }
        });
    });
    picked
}

/// One activity row (the mock's `.w29da`): the age, the tool badge, the object and the outcome
/// on the right. The whole row opens the object.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn activity_row(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    index: usize,
    event: &Recent<'_>,
) -> Option<HomePick> {
    let p = ctx.theme.palette;
    let age = event
        .at()
        .map_or_else(String::new, |at| age_since(at, ctx.view.now));
    let (tool, object, words, color, pick) = match event {
        Recent::GitOps(item) => {
            let color = if item.activity.kind.is_failure() {
                p.bad
            } else if matches!(item.activity.kind, GitOpsEvent::SyncRunning) {
                p.warn
            } else {
                p.ink_2
            };
            (
                item.tool().label(),
                format!("{} {}", item.kind.label(), item.name),
                item.activity.kind.words(),
                color,
                HomePick::Open(OpsScreen::ArgoApps, item.key()),
            )
        }
        Recent::Rollout(line) => (
            "Rollouts",
            format!("Rollout {}", line.name),
            line.words.clone(),
            p.warn,
            HomePick::Open(
                OpsScreen::Rollouts,
                format!("{}/{}", line.namespace.as_deref().unwrap_or(""), line.name),
            ),
        ),
    };
    let background = ui.painter().add(Shape::Noop);
    // The outcome is measured first, so the object takes exactly the room it leaves.
    let outcome =
        ui.painter()
            .layout_no_wrap(words.clone(), egui::FontId::proportional(13.0), color);
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(8.0);
        ui.add_sized(
            [34.0, 18.0],
            Label::new(RichText::new(age).color(p.ink_3).size(12.5)),
        );
        Frame::new()
            .fill(p.sheet_2)
            .stroke(Stroke::new(1.0, p.line))
            .corner_radius(CornerRadius::same(ctx.theme.radii.s))
            .inner_margin(Margin::symmetric(6, 1))
            .show(ui, |ui| {
                ui.label(RichText::new(tool).size(11.0).color(p.ink_2));
            });
        let room = ui.available_width() - outcome.size().x - 8.0;
        ui.allocate_ui_with_layout(
            vec2(room.max(0.0), 18.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(Label::new(RichText::new(object).color(p.ink).size(12.5)).truncate());
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(words).size(13.0).color(color));
        });
    });
    let rect = row.response.rect.expand2(vec2(0.0, 3.0));
    let whole = ui.interact(rect, ui.id().with(("activity-row", index)), Sense::click());
    let fill = if whole.hovered() {
        p.sheet_2
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().set(
        background,
        Shape::rect_filled(rect, CornerRadius::same(ctx.theme.radii.s), fill),
    );
    whole.clicked().then_some(pick)
}

/// The Flux sources strip (the mock's `w29dsrc`): one card per source that was read, failing
/// ones first, four to a row. A kind that was not read is one compact line that says why.
pub(super) fn sources(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    sources: &[(FluxResourceKind, Reading<'_, FluxRow>)],
) {
    let mut rows: Vec<&FluxRow> = sources
        .iter()
        .filter_map(|(_, listing)| listing.as_ref().ok())
        .flat_map(|rows| rows.iter())
        .collect();
    // Stable: failing sources first, the listing's order within each group.
    rows.sort_by_key(|row| !source_failing(row));
    let issues: Vec<ListIssue> = sources
        .iter()
        .filter_map(|(kind, listing)| match listing {
            Ok(_) | Err(Gap::Waiting) => None,
            Err(Gap::Unread(reason)) => Some(ListIssue::with(
                format!(
                    "{} not read for this context; nothing is counted",
                    kind.kind_name()
                ),
                reason.clone(),
            )),
        })
        .collect();
    section_frame(ui, ctx, |ui| {
        heading_line(ui, ctx, "Flux sources", None, None);
        ui.add_space(6.0);
        indented(ui, 10, |ui| {
            if rows.is_empty() {
                common::muted(ui, &ctx.theme, "No Flux source is listed for this context.");
            }
            for chunk in rows.chunks(4) {
                let cells: Vec<(f32, &FluxRow)> = chunk.iter().map(|row| (1.0, *row)).collect();
                fr_row(ui, 6.0, &cells, |ui, row| source_card(ui, ctx, row));
                ui.add_space(6.0);
            }
            if !issues.is_empty() {
                issue_line::lines_inline(ui, ctx, "flux-sources", &issues);
            }
        });
    });
}

/// One source (the mock's `.w29dsi`): its fetch state, its name, and its kind and last change.
/// No revision text: a sha is not a thing a person reads on this screen.
fn source_card(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &FluxRow) {
    let theme = ctx.theme;
    let p = theme.palette;
    let failing = source_failing(row);
    let when = common::ago(row.ready_since, ctx.view.now, "no time recorded");
    let detail = if failing {
        format!("{} \u{b7} last fetched {when}", row.kind.kind_name())
    } else {
        format!("{} \u{b7} {when}", row.kind.kind_name())
    };
    Frame::new()
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.s))
        .inner_margin(Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                if failing {
                    pill::pill(ui, &p, PillTone::Bad, "Fetch failing");
                } else {
                    pill::pill(ui, &p, PillTone::Ok, "Fetched");
                }
                ui.label(RichText::new(&row.name).size(12.5).color(p.ink).strong());
                ui.add(Label::new(RichText::new(detail).size(12.0).color(p.ink_3)).truncate());
            });
        });
}

#[cfg(test)]
mod tests {
    //! provenance: derived from the Wave 29 mock (`design/mock/index.html`, "Delivery home (Wave 29)",
    //! owner approved 2026-12-06): "+N more issues" after five lines, and "Show fewer" after it.
    use super::*;

    #[test]
    fn the_attention_list_shows_five_then_the_rest_when_expanded() {
        // Seven lines: five shown and "+2 more issues" (7 - 5), all seven once expanded.
        assert_eq!(visible(7, false), 5);
        assert_eq!(7 - visible(7, false), 2);
        assert_eq!(visible(7, true), 7);
        // Exactly five, or fewer: nothing is hidden, so no "more" line is drawn.
        assert_eq!(visible(5, false), 5);
        assert_eq!(visible(3, false), 3);
        assert_eq!(visible(0, false), 0);
    }
}
