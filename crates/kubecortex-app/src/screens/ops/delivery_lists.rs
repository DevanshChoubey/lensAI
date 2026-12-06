//! The lower half of the Delivery home (Wave 29, "Delivery home (Wave 29)" in
//! `design/mock/index.html`): Needs attention, Recent activity and the Flux sources strip.
//!
//! The lines and events are the engine's (`attention_lines`, `recent_events`, `source_failing`);
//! the only state kept here is whether the attention list is expanded, in egui's memory (rule C5
//! allows the view its own memory, never a figure).

use super::{HomePick, common};
use crate::screens::pill::{self, PillTone};
use crate::shell::{ContentCtx, OpsScreen};
use egui::{Align, Button, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui};
use kubecortex_core::{
    AttentionLine, FluxResourceKind, FluxRow, GitOpsItem, IssueLevel, RolloutActivity, RolloutRow,
    recent_events, rollout_activity, source_failing,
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

/// The Needs attention panel. Returns the row whose object was clicked.
pub(super) fn attention(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    lines: &[AttentionLine],
) -> Option<HomePick> {
    let theme = ctx.theme;
    let expand_id = ui.make_persistent_id("delivery-attention-expanded");
    let expanded = ui.data(|d| d.get_temp::<bool>(expand_id)).unwrap_or(false);
    let total = lines.len();
    let count = total.to_string();
    let tone = if lines.iter().any(|l| l.level != IssueLevel::Warning) {
        PillTone::Bad
    } else {
        PillTone::Warn
    };
    let mut picked = None;
    common::panel(
        ui,
        &theme,
        ("", "Needs attention"),
        Some((tone, count.as_str())),
        |ui| {
            if lines.is_empty() {
                common::muted(ui, &theme, "Nothing the tools report needs attention.");
            }
            for (index, line) in lines.iter().take(visible(total, expanded)).enumerate() {
                if let Some(pick) = attention_row(ui, ctx, index, line)
                    && picked.is_none()
                {
                    picked = Some(pick);
                }
            }
            if total > ATTENTION_CAP {
                let more = total - ATTENTION_CAP;
                let words = if expanded {
                    "Show fewer".to_owned()
                } else if more == 1 {
                    "+1 more issue".to_owned()
                } else {
                    format!("+{more} more issues")
                };
                if common::button(ui, &theme, ("", &words), false) {
                    ui.data_mut(|d| d.insert_temp(expand_id, !expanded));
                }
            }
            common::muted(
                ui,
                &theme,
                "A tool that is not installed or cannot be listed contributes nothing here, and is \
                 never counted as healthy.",
            );
        },
    );
    picked
}

/// One attention line: its level word, title, the object as a link, and a chevron. The whole row
/// opens the object too.
fn attention_row(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    index: usize,
    line: &AttentionLine,
) -> Option<HomePick> {
    let p = ctx.theme.palette;
    let level_color = match line.level {
        IssueLevel::Failed | IssueLevel::Failing => p.bad,
        IssueLevel::Warning => p.warn,
    };
    let mut picked = None;
    let row = ui.horizontal(|ui| {
        ui.label(
            RichText::new(line.level.label())
                .color(level_color)
                .strong(),
        );
        ui.label(RichText::new(&line.title).color(p.ink));
        let object_link =
            ui.add(Button::new(RichText::new(&line.object).color(p.accent)).frame(false));
        if object_link.clicked() {
            picked = Some(open_pick(line));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(egui_phosphor::regular::CARET_RIGHT).color(p.ink_3));
        });
    });
    let whole = ui.interact(
        row.response.rect,
        ui.id().with(("attention-row", index)),
        Sense::click(),
    );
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
/// first). Each row: its age, its tool, its object (a link) and the event's words, in the
/// failure colour when it failed.
pub(super) fn activity(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (items, rollouts): (&[GitOpsItem], &[RolloutRow]),
) -> Option<HomePick> {
    let theme = ctx.theme;
    let p = theme.palette;
    let now = ctx.view.now;
    let mut picked = None;
    common::panel(ui, &theme, ("", "Recent activity"), None, |ui| {
        let mut events: Vec<Recent<'_>> = recent_events(items, ACTIVITY_ROWS)
            .into_iter()
            .map(Recent::GitOps)
            .chain(rollout_activity(rollouts).into_iter().map(Recent::Rollout))
            .collect();
        events.sort_by_key(|e| std::cmp::Reverse(e.at()));
        events.truncate(ACTIVITY_ROWS);
        if events.is_empty() {
            common::muted(
                ui,
                &theme,
                "No object records when its last event happened.",
            );
        }
        for event in &events {
            let (tool, object, words, failed, pick) = match event {
                Recent::GitOps(item) => (
                    item.tool().label(),
                    format!("{} {}", item.kind.label(), item.name),
                    item.activity.kind.words(),
                    item.activity.kind.is_failure(),
                    HomePick::Open(OpsScreen::ArgoApps, item.key()),
                ),
                Recent::Rollout(line) => (
                    "Rollouts",
                    format!("Rollout {}", line.name),
                    line.words.clone(),
                    false,
                    HomePick::Open(
                        OpsScreen::Rollouts,
                        format!("{}/{}", line.namespace.as_deref().unwrap_or(""), line.name),
                    ),
                ),
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(common::ago(event.at(), now, "")).color(p.ink_3));
                ui.label(RichText::new(tool).color(p.ink_2).small());
                if ui
                    .add(Button::new(RichText::new(object).color(p.accent)).frame(false))
                    .clicked()
                    && picked.is_none()
                {
                    picked = Some(pick);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let color = if failed { p.bad } else { p.ink_2 };
                    ui.label(RichText::new(words).color(color));
                });
            });
        }
    });
    picked
}

/// The Flux sources strip: one card per source that was read, failing ones first, and a muted
/// line naming the kinds that were not read.
pub(super) fn sources(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    sources: &[(FluxResourceKind, Reading<'_, FluxRow>)],
) {
    let theme = ctx.theme;
    let mut rows: Vec<&FluxRow> = sources
        .iter()
        .filter_map(|(_, listing)| listing.as_ref().ok())
        .flat_map(|rows| rows.iter())
        .collect();
    // Stable: failing sources first, the listing's order within each group.
    rows.sort_by_key(|row| !source_failing(row));
    let unread: Vec<&str> = sources
        .iter()
        .filter(|(_, listing)| listing.is_err())
        .map(|(kind, _)| kind.kind_name())
        .collect();
    common::heading(ui, &theme, "Flux sources");
    if rows.is_empty() {
        let words = if unread.is_empty() {
            "No Flux source is listed for this context.".to_owned()
        } else {
            format!(
                "Flux sources were not read for this context: {}.",
                unread.join(", ")
            )
        };
        common::muted(ui, &theme, &words);
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for row in rows {
            source_card(ui, ctx, row);
        }
    });
    if !unread.is_empty() {
        common::muted(
            ui,
            &theme,
            &format!("Not read for this context: {}.", unread.join(", ")),
        );
    }
}

/// One source: its fetch state, its name, and its kind, revision and last change.
fn source_card(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &FluxRow) {
    let theme = ctx.theme;
    let p = theme.palette;
    let failing = source_failing(row);
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(230.0);
            ui.vertical(|ui| {
                if failing {
                    pill::pill(ui, &p, PillTone::Bad, "Fetch failing");
                } else {
                    pill::pill(ui, &p, PillTone::Ok, "Fetched");
                }
                ui.label(RichText::new(&row.name).color(p.ink).strong());
                let revision = row
                    .revision
                    .value()
                    .map_or("no revision recorded", String::as_str);
                let when = common::ago(row.ready_since, ctx.view.now, "no time recorded");
                common::muted(
                    ui,
                    &theme,
                    &format!("{} \u{b7} {revision} \u{b7} {when}", row.kind.kind_name()),
                );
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
