//! The parts of the `GitOps` applications list (Wave 29, `w29ListApps` and its neighbours in
//! `design/mock/index.html`): the mode switch, the summary tiles, the health bar, the facet
//! column, the card view, the `ApplicationSet` pane, and the Sources and Projects modes. Every
//! figure comes from `kubecortex_core` (rule C5); this module only draws it.

use super::ListMode;
use super::common::{self, Cell, Row};
use super::issue_line::{self, ListIssue};
use crate::screens::logs::widgets::segment;
use crate::screens::pill::{PillTone, pill};
use crate::screens::table::Column;
use crate::shell::ContentCtx;
use crate::theme::Palette;
use crate::tick::tick_named;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui,
    WidgetInfo, WidgetType, vec2,
};
use kubecortex_core::{
    ArgoAppSetRow, ArgoHealth, ArgoSync, FacetGroup, FacetPicks, FluxState, GitOpsCell,
    GitOpsEvent, GitOpsItem, GitOpsKind, GitOpsSummary, HealthSegment, Lifecycle, ProjectSummary,
    SourceSummary, SummaryTile, Urgency, facet_counts,
};

/// The Applications, Sources and Projects switch (the mock's `w29ModeSeg`, a segmented control).
/// Returns the mode picked, if another one was.
pub(super) fn mode_switch(ui: &mut Ui, ctx: &ContentCtx<'_>, mode: ListMode) -> Option<ListMode> {
    let modes = [
        (ListMode::Applications, "Applications"),
        (ListMode::Sources, "Sources"),
        (ListMode::Projects, "Projects"),
    ];
    let items: Vec<(&str, bool)> = modes
        .iter()
        .map(|(each, label)| (*label, mode == *each))
        .collect();
    let clicked = segment(ui, &ctx.theme, &items)?;
    let (each, _) = modes.get(clicked).copied()?;
    (each != mode).then_some(each)
}

/// What a click on a summary tile asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TileClick {
    /// All: clear the tile and every facet.
    ClearAll,
    /// Filter by this tile, or clear it when it was the one picked (`None`).
    Set(Option<SummaryTile>),
}

/// The summary tiles (the mock's `w29Tiles`): five equal tiles across the width, each a count
/// over the whole list with its label under it; a click filters by it, a second click clears
/// it. All clears every filter, and says what it counts under the label. Returns the click.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn tiles(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (picked, any_facet): (Option<SummaryTile>, bool),
    summary: &GitOpsSummary,
    split: bool,
) -> Option<TileClick> {
    let p = ctx.theme.palette;
    let mut click = None;
    let gap = 10.0;
    let width = ((ui.available_width() - gap * 4.0) / 5.0).max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for tile in SummaryTile::ALL {
            let n = summary.tile(tile);
            let on = match tile {
                SummaryTile::All => picked.is_none() && !any_facet,
                SummaryTile::OutOfSync
                | SummaryTile::DegradedOrFailing
                | SummaryTile::Suspended
                | SummaryTile::Progressing => picked == Some(tile),
            };
            let tone = match tile {
                SummaryTile::All => p.ink,
                SummaryTile::OutOfSync | SummaryTile::Progressing => p.warn,
                SummaryTile::DegradedOrFailing => p.bad,
                SummaryTile::Suspended => p.ink_2,
            };
            let label = tile.label();
            // Beside an open pane the tiles are narrow: the All sub-line goes and the numbers
            // shrink (the mock's `.split .w29-tile`).
            let sub = (tile == SummaryTile::All && !split).then(|| all_words(summary));
            let number = if split { 16.0 } else { 20.0 };
            let frame = Frame::new()
                .fill(if on { p.accent_soft } else { p.sheet })
                .stroke(if on {
                    Stroke::new(2.0, p.accent)
                } else {
                    Stroke::new(1.0, p.line)
                })
                .corner_radius(CornerRadius::same(8))
                .inner_margin(if split {
                    Margin::symmetric(8, 6)
                } else {
                    Margin::symmetric(12, 8)
                })
                .show(ui, |ui| {
                    // The margins and the stroke (2 points when pressed) come out of the width.
                    ui.set_width(width - if split { 20.0 } else { 28.0 });
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            RichText::new(n.to_string())
                                .font(crate::theme::semibold_font(number))
                                .color(tone),
                        );
                        ui.label(RichText::new(label).size(12.5).color(p.ink));
                        if let Some(sub) = &sub {
                            ui.label(RichText::new(sub).size(11.0).color(p.ink_3));
                        }
                    });
                });
            let response = ui.interact(
                frame.response.rect,
                ui.id().with(("gitops-tile", label)),
                Sense::click(),
            );
            let name = format!("{n}\n{label}");
            response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, &name));
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if response.clicked() {
                click = Some(match tile {
                    SummaryTile::All => TileClick::ClearAll,
                    SummaryTile::OutOfSync
                    | SummaryTile::DegradedOrFailing
                    | SummaryTile::Suspended
                    | SummaryTile::Progressing => TileClick::Set((!on).then_some(tile)),
                });
            }
        }
    });
    ui.add_space(8.0);
    click
}

/// The All tile's sub-line: applications, `ApplicationSets` and Flux objects, counted by the
/// engine (`by_kind`).
fn all_words(summary: &GitOpsSummary) -> String {
    let of = |kind: GitOpsKind| {
        summary
            .by_kind
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or(0, |(_, n)| *n)
    };
    let flux: u32 = summary
        .by_kind
        .iter()
        .filter(|(k, _)| k.tool() == kubecortex_core::GitOpsTool::Flux)
        .map(|(_, n)| *n)
        .sum();
    format!(
        "{} applications, {} ApplicationSets, {flux} Flux",
        of(GitOpsKind::Application),
        of(GitOpsKind::ApplicationSet)
    )
}

/// A segment's colour: known values in their tone, unknown and no value neutral and apart.
fn segment_colour(p: &Palette, segment: &HealthSegment) -> Color32 {
    match segment {
        HealthSegment::Healthy => p.ok,
        HealthSegment::FluxReady => p.ok.gamma_multiply(0.6),
        HealthSegment::Progressing => p.warn,
        HealthSegment::FluxReconciling => p.warn.gamma_multiply(0.6),
        HealthSegment::Degraded => p.bad,
        HealthSegment::FluxFailing => p.bad.gamma_multiply(0.65),
        HealthSegment::Missing => p.warn.gamma_multiply(0.4),
        HealthSegment::Suspended | HealthSegment::FluxSuspended => p.ink_3,
        HealthSegment::Terminating => p.ink_2,
        HealthSegment::Unknown => p.line_2,
        HealthSegment::NoValue => p.sheet_3,
        HealthSegment::Unsupported(_) => p.line,
    }
}

/// The health bar and its legend (the mock's `w29Bar`): one segment per value with its count;
/// an unknown, unsupported or missing value is its own segment, never part of Healthy. The
/// legend is one line of words with the counts in bold; an unsupported value is shortened to
/// the value (its full words are the hover text).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
#[expect(
    clippy::cast_precision_loss,
    reason = "counts of objects in one list, far below 2^24"
)]
pub(super) fn health_bar(ui: &mut Ui, ctx: &ContentCtx<'_>, summary: &GitOpsSummary) {
    let p = ctx.theme.palette;
    let total: u32 = summary.segments.iter().map(|(_, n)| n).sum();
    if total == 0 {
        return;
    }
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let mut x = rect.left();
    for (segment, n) in &summary.segments {
        let w = rect.width() * (*n as f32) / (total as f32);
        let part = egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2(w, rect.height()));
        ui.painter()
            .rect_filled(part, CornerRadius::ZERO, segment_colour(&p, segment));
        x += w;
    }
    ui.add_space(6.0);
    // One wrapped row: a nested horizontal would take the whole width and push the list wider
    // than its column.
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(14.0, 3.0);
        for (segment, n) in &summary.segments {
            let mut words = LayoutJob::default();
            let plain = TextFormat {
                font_id: FontId::proportional(12.0),
                color: p.ink_2,
                ..TextFormat::default()
            };
            let count = TextFormat {
                font_id: crate::theme::semibold_font(12.0),
                color: p.ink,
                ..TextFormat::default()
            };
            words.append(
                "\u{25a0} ",
                0.0,
                TextFormat {
                    color: segment_colour(&p, segment),
                    ..plain.clone()
                },
            );
            words.append(&legend_words(segment), 0.0, plain);
            words.append(&format!(" {n}"), 0.0, count);
            ui.label(words).on_hover_text(segment.label());
        }
    });
    ui.add_space(10.0);
}

/// The legend's words for a segment: an unsupported value shortened to the value itself
/// ("Unsupported: Hibernating"); every other segment says what [`HealthSegment::label`] says.
fn legend_words(segment: &HealthSegment) -> String {
    if let HealthSegment::Unsupported(reason) = segment
        && let Some(value) = quoted_value(reason)
    {
        return format!("Unsupported: {value}");
    }
    segment.label()
}

/// The value the server reported, quoted at the end of an unsupported reason ("unknown argo cd
/// health 'Hibernating'" gives `Hibernating`); `None` when the reason quotes nothing.
pub(super) fn quoted_value(reason: &str) -> Option<&str> {
    let start = reason.find('\'')?;
    let end = reason.rfind('\'')?;
    reason
        .get(start.checked_add(1)?..end)
        .filter(|v| !v.is_empty())
}

/// The facet column (the mock's `w29Facets`): every value with its count over what the tile and
/// the other groups let through; ticking values filters (AND across groups, OR within).
pub(super) fn facets(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (items, tile): (&[GitOpsItem], Option<SummaryTile>),
    picks: &mut FacetPicks,
    absent: &[String],
) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Filters").strong().color(p.ink_2));
        if picks.values().any(|v| !v.is_empty()) && ui.small_button("Clear").clicked() {
            picks.clear();
        }
    });
    for facet in facet_counts(items, tile, picks) {
        ui.add_space(6.0);
        ui.label(RichText::new(facet.group.label()).size(11.0).color(p.ink_3));
        for (value, n) in facet.values {
            let on = picks.get(&facet.group).is_some_and(|s| s.contains(&value));
            // The count sits in its own right-aligned column; the box is named "value (count)".
            let name = format!("{value} ({n})");
            let clicked = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let clicked = tick_named(ui, &p, on, &value, &name);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(n.to_string()).size(11.5).color(p.ink_3));
                    });
                    clicked
                })
                .inner;
            if clicked {
                let set = picks.entry(facet.group).or_default();
                if on {
                    set.remove(&value);
                } else {
                    set.insert(value);
                }
            }
        }
        if facet.group == FacetGroup::Tool {
            for note in absent {
                ui.label(RichText::new(note).size(12.0).color(p.ink_3));
            }
        }
    }
}

/// The kind line without the tool: the kind, and where it is ("Application · in storefront").
pub(super) fn kind_words(item: &GitOpsItem) -> String {
    match item.kind {
        GitOpsKind::Application => match &item.parent {
            Some(parent) => format!("Application · in {parent}"),
            None => "Application".to_owned(),
        },
        GitOpsKind::ApplicationSet => "ApplicationSet".to_owned(),
        GitOpsKind::Kustomization | GitOpsKind::HelmRelease => format!(
            "{} · {}",
            item.kind.label(),
            item.namespace.as_deref().unwrap_or("")
        ),
    }
}

/// The Sync cell: Argo CD's sync, or Flux readiness, or why there is none.
pub(super) fn sync_pill(item: &GitOpsItem) -> (PillTone, String) {
    if item.lifecycle == Lifecycle::Terminating {
        return (PillTone::Idle, "Hidden while being deleted".to_owned());
    }
    match item.kind {
        GitOpsKind::Kustomization | GitOpsKind::HelmRelease => flux_pill(&item.flux),
        GitOpsKind::ApplicationSet => (PillTone::Idle, "No sync of its own".to_owned()),
        GitOpsKind::Application => match &item.sync {
            GitOpsCell::Value(s) => (
                match s {
                    ArgoSync::Synced => PillTone::Ok,
                    ArgoSync::OutOfSync => PillTone::Warn,
                    ArgoSync::Unknown => PillTone::Idle,
                },
                s.as_str().to_owned(),
            ),
            other @ (GitOpsCell::Unsupported(_)
            | GitOpsCell::NotRecorded
            | GitOpsCell::NotApplicable) => cell_words(other),
        },
    }
}

/// The Health cell: Argo CD's health as the controller reported it, or why there is none.
pub(super) fn health_pill(item: &GitOpsItem) -> (PillTone, String) {
    if item.lifecycle == Lifecycle::Terminating {
        return (PillTone::Idle, "Hidden while being deleted".to_owned());
    }
    match item.kind {
        GitOpsKind::Kustomization | GitOpsKind::HelmRelease => {
            (PillTone::Idle, "Flux reports readiness".to_owned())
        }
        GitOpsKind::ApplicationSet => (PillTone::Idle, "No health of its own".to_owned()),
        GitOpsKind::Application => match &item.health {
            GitOpsCell::Value(h) => (
                match h {
                    ArgoHealth::Healthy => PillTone::Ok,
                    ArgoHealth::Progressing | ArgoHealth::Missing => PillTone::Warn,
                    ArgoHealth::Degraded => PillTone::Bad,
                    ArgoHealth::Suspended | ArgoHealth::Unknown => PillTone::Idle,
                },
                h.as_str().to_owned(),
            ),
            other @ (GitOpsCell::Unsupported(_)
            | GitOpsCell::NotRecorded
            | GitOpsCell::NotApplicable) => cell_words(other),
        },
    }
}

fn flux_pill(cell: &GitOpsCell<FluxState>) -> (PillTone, String) {
    match cell {
        GitOpsCell::Value(state) => (
            match state {
                FluxState::Ready => PillTone::Ok,
                FluxState::Failing => PillTone::Bad,
                FluxState::Reconciling => PillTone::Warn,
                FluxState::Suspended | FluxState::NoCondition => PillTone::Idle,
            },
            state.label().to_owned(),
        ),
        other @ (GitOpsCell::Unsupported(_)
        | GitOpsCell::NotRecorded
        | GitOpsCell::NotApplicable) => cell_words(other),
    }
}

/// Words for a cell with no value of its own.
fn cell_words<T>(cell: &GitOpsCell<T>) -> (PillTone, String) {
    match cell {
        GitOpsCell::Value(_) => (PillTone::Idle, String::new()),
        GitOpsCell::Unsupported(reason) => (PillTone::Idle, super::words::unsupported(reason)),
        GitOpsCell::NotRecorded => (PillTone::Idle, "not recorded".to_owned()),
        GitOpsCell::NotApplicable => (PillTone::Idle, "—".to_owned()),
    }
}

/// The Activity cell's words (the mock's `w29ActText`), with the time the event happened.
pub(super) fn activity_words(item: &GitOpsItem, now: std::time::SystemTime) -> String {
    let words = item.activity.kind.words();
    match item.activity.at {
        Some(at) => format!("{words} · {}", common::ago(Some(at), now, "")),
        None => words,
    }
}

/// The badges after the name: "Sync failed" on an Argo CD row whose last operation failed,
/// whatever its sync says, and "Terminating".
pub(super) fn badges(item: &GitOpsItem) -> Vec<(PillTone, String)> {
    let mut out = Vec::new();
    if item.sync_failed && item.kind == GitOpsKind::Application {
        out.push((PillTone::Bad, "Sync failed".to_owned()));
    }
    if item.lifecycle == Lifecycle::Terminating {
        out.push((PillTone::Warn, "Terminating".to_owned()));
    }
    out
}

/// Whether an object has no Argo CD sync of its own to show: being deleted (hidden, the last
/// value may be stale) or an `ApplicationSet` (see the applications it generates).
fn no_sync(item: &GitOpsItem) -> bool {
    item.lifecycle == Lifecycle::Terminating || item.kind == GitOpsKind::ApplicationSet
}

/// Whether an object has no health of its own: `no_sync`, or a Flux object, whose state is
/// in Sync (the mock's `w29HealthCell` says Flux reports readiness, not health).
fn no_health(item: &GitOpsItem) -> bool {
    no_sync(item) || item.tool() == kubecortex_core::GitOpsTool::Flux
}

/// The Sync cell: Argo CD's sync or Flux readiness, or a dash.
pub(super) fn sync_cell(item: &GitOpsItem) -> Cell {
    if no_sync(item) {
        return Cell::Muted("—".to_owned());
    }
    let (tone, text) = sync_pill(item);
    Cell::Pill(tone, text)
}

/// The Health cell: Argo CD's health, or a dash.
pub(super) fn health_cell(item: &GitOpsItem) -> Cell {
    if no_health(item) {
        return Cell::Muted("—".to_owned());
    }
    let (tone, text) = health_pill(item);
    Cell::Pill(tone, text)
}

/// The status cells of a row: Sync, then Health (the badges are in the name cell).
pub(super) fn status_cells(item: &GitOpsItem) -> [Cell; 2] {
    [sync_cell(item), health_cell(item)]
}

/// The Name cell of a row: the name with its badges, then the tool and the kind.
pub(super) fn name_cell(item: &GitOpsItem) -> Cell {
    Cell::Stacked {
        name: item.name.clone(),
        badges: badges(item),
        tool: item.tool().label().to_owned(),
        sub: kind_words(item),
    }
}

/// The Source cell (the mock's `w29Src`): the repository, then the revision and path.
pub(super) fn source_cell(item: &GitOpsItem) -> Cell {
    let s = &item.source;
    let mut top = s
        .repo
        .as_deref()
        .unwrap_or("not set")
        .replace("https://", "");
    if let Some(more) = s.more {
        top = format!("{top} (+{more} more)");
    }
    let rest: Vec<&str> = [s.revision.as_deref(), s.path.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    Cell::Mono(top, rest.join(" · "))
}

/// The Activity text and its colour (the mock's `w29ActText`): a failure in the failure colour, a
/// running attempt or a pending deletion in the warning colour, a sync that never ran muted.
pub(super) fn activity_line(
    item: &GitOpsItem,
    now: std::time::SystemTime,
    p: &Palette,
) -> (String, Color32) {
    let text = activity_words(item, now);
    let event = &item.activity.kind;
    let tone = if event.is_failure() {
        p.bad
    } else {
        match event {
            GitOpsEvent::SyncRunning | GitOpsEvent::PendingDeletion => p.warn,
            GitOpsEvent::NeverSynced => p.ink_3,
            GitOpsEvent::SyncFailed { .. }
            | GitOpsEvent::ApplyFailed
            | GitOpsEvent::Deployed
            | GitOpsEvent::SyncTerminating
            | GitOpsEvent::OperationUnsupported(_)
            | GitOpsEvent::Applied(_)
            | GitOpsEvent::StatusChanged(_)
            | GitOpsEvent::Generated(_) => p.ink,
        }
    };
    (text, tone)
}

/// The Activity cell: [`activity_line`], wrapped.
pub(super) fn activity_cell(item: &GitOpsItem, now: std::time::SystemTime, p: &Palette) -> Cell {
    let (text, tone) = activity_line(item, now, p);
    Cell::Toned(tone, text)
}

/// The colour of a row's left edge, by urgency (the mock's `w29EdgeOf`); an `ApplicationSet` has
/// none.
pub(super) fn edge_colour(item: &GitOpsItem, p: &Palette) -> Color32 {
    if item.kind == GitOpsKind::ApplicationSet {
        return p.line_2;
    }
    match item.urgency {
        Urgency::Failed | Urgency::Degraded => p.bad,
        Urgency::Missing | Urgency::OutOfSync | Urgency::Progressing => p.warn,
        Urgency::Terminating | Urgency::Suspended => p.ink_3,
        Urgency::Unknown => p.line_2,
        Urgency::Settled => p.ok,
    }
}

/// One status cell drawn as a chip: a pill, or the dash of a cell with no value.
fn chip(ui: &mut Ui, p: &Palette, cell: &Cell) {
    match cell {
        Cell::Pill(tone, text) => {
            pill(ui, p, *tone, text);
        }
        Cell::Muted(text) => {
            ui.label(RichText::new(text).color(p.ink_3));
        }
        Cell::Name(_)
        | Cell::Text(_)
        | Cell::NameSub(..)
        | Cell::Pills(_)
        | Cell::Tick(..)
        | Cell::Act(_)
        | Cell::Edged(..)
        | Cell::Toned(..)
        | Cell::Mono(..)
        | Cell::Stacked { .. } => {}
    }
}

/// The card view (the mock's `aview=grid`): a grid of cards, each about 270 points wide or wider;
/// one card per object, and a click opens its pane. Returns the key clicked.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
#[expect(
    clippy::cast_precision_loss,
    reason = "a count of columns, far below 2^24"
)]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the column count is floored and at least one"
)]
pub(super) fn cards(ui: &mut Ui, ctx: &ContentCtx<'_>, items: &[&GitOpsItem]) -> Option<String> {
    const GAP: f32 = 10.0;
    const MIN: f32 = 270.0;
    let mut clicked = None;
    let avail = ui.available_width();
    let columns = ((avail + GAP) / (MIN + GAP)).floor().max(1.0) as usize;
    let width = (avail - GAP * (columns as f32 - 1.0)) / columns as f32;
    for row in items.chunks(columns) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for item in row {
                if card(ui, ctx, item, width) {
                    clicked = Some(item.key());
                }
            }
        });
        ui.add_space(GAP);
    }
    clicked
}

/// One card of [`cards`]: true when it was clicked.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn card(ui: &mut Ui, ctx: &ContentCtx<'_>, item: &GitOpsItem, width: f32) -> bool {
    let p = ctx.theme.palette;
    let response = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            // A frame takes the layout of the row it sits in: the card's lines go down.
            ui.set_width(width - 24.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(RichText::new(&item.name).strong().size(13.0).color(p.ink));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    Frame::new()
                        .fill(p.sheet_3)
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::symmetric(4, 0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(item.tool().label()).size(10.0).color(p.ink_2));
                        });
                    ui.label(RichText::new(kind_words(item)).size(12.0).color(p.ink_3));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for cell in [sync_cell(item), health_cell(item)] {
                        chip(ui, &p, &cell);
                    }
                    for (tone, words) in badges(item) {
                        pill(ui, &p, tone, &words);
                    }
                });
                let project = item.project.as_deref().unwrap_or("—");
                egui::Grid::new(("gitops-card", item.key()))
                    .num_columns(2)
                    .spacing(vec2(10.0, 3.0))
                    .show(ui, |ui| {
                        detail(ui, &p, "Project", |ui| {
                            ui.label(RichText::new(project).size(12.0).color(p.ink));
                        });
                        let source = source_cell(item);
                        detail(ui, &p, "Source", |ui| {
                            if let Cell::Mono(top, _) = &source {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(top).monospace().size(11.5).color(p.ink),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                        detail(ui, &p, "Path", |ui| {
                            if let Cell::Mono(_, rest) = &source {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(rest).monospace().size(11.0).color(p.ink_3),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                        let (activity, tone) = activity_line(item, ctx.view.now, &p);
                        detail(ui, &p, "Activity", |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(activity).size(12.0).color(tone))
                                    .wrap(),
                            );
                        });
                        ui.end_row();
                    });
            });
        })
        .response;
    // The card's edge by urgency, as the rows have it (the mock's `.w29card` border).
    let edge = Rect::from_min_size(response.rect.left_top(), vec2(3.0, response.rect.height()));
    ui.painter().rect_filled(edge, 0.0, edge_colour(item, &p));
    ui.interact(response.rect, ui.id().with(item.key()), Sense::click())
        .clicked()
}

/// One label and its value in a card's detail grid.
fn detail(ui: &mut Ui, p: &Palette, label: &str, value: impl FnOnce(&mut Ui)) {
    ui.label(RichText::new(label).size(12.0).color(p.ink_3));
    value(ui);
    ui.end_row();
}

/// The pane of an `ApplicationSet`: what generates it and how many applications it made. It has
/// no health or sync of its own.
pub(super) fn set_pane(ui: &mut Ui, ctx: &ContentCtx<'_>, set: &ArgoAppSetRow) {
    let theme = ctx.theme;
    let ns = set.namespace.as_deref().unwrap_or("");
    common::head(
        ui,
        ctx,
        (
            egui_phosphor::regular::STACK,
            &format!("ApplicationSet in {ns}"),
            &set.name,
        ),
        |ui| {
            common::muted(
                ui,
                &theme,
                "An ApplicationSet has no health or sync of its own; see the applications it \
                 generates.",
            );
        },
        |_| {},
    );
    let generated = set
        .applications
        .map_or_else(|| "not reported".to_owned(), |n| n.to_string());
    let mut facts = vec![
        (
            "Generators",
            if set.generators.is_empty() {
                "none".to_owned()
            } else {
                set.generators.join(", ")
            },
        ),
        (
            "Template project",
            set.template_project
                .clone()
                .unwrap_or_else(|| "not set".to_owned()),
        ),
        ("Applications", generated),
    ];
    if let Some(error) = &set.error {
        facts.push(("Error", error.clone()));
    }
    common::section(ui, &theme, |ui| common::facts(ui, &theme, "appset", &facts));
    if !set.conditions.is_empty() {
        common::section(ui, &theme, |ui| {
            common::heading(ui, &theme, "Conditions");
            for c in &set.conditions {
                let status = c.status.as_deref().unwrap_or("");
                let message = c.message.as_deref().unwrap_or("");
                common::line(ui, &theme, &format!("{} {status}: {message}", c.kind));
            }
        });
    }
}

/// The Sources mode (the mock's `w29ListSources`): the Flux sources with their fetch state, each
/// with its left edge by state.
pub(super) fn sources(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    rows: &[SourceSummary],
    gaps: &[ListIssue],
) {
    let theme = ctx.theme;
    let p = theme.palette;
    issue_line::lines_inline(ui, ctx, "sources", gaps);
    common::muted(
        ui,
        &theme,
        "Argo CD repositories are not listed: Argo CD keeps repository state in its API server, \
         not in a resource KubeCortex AI reads.",
    );
    ui.add_space(8.0);
    if rows.is_empty() {
        common::muted(ui, &theme, "No Flux source was read in this scope.");
        return;
    }
    let table: Vec<Row> = rows
        .iter()
        .map(|s| {
            let (tone, state, edge) = match &s.state {
                GitOpsCell::Value(FluxState::Ready) => (PillTone::Ok, "Fetched".to_owned(), p.ok),
                GitOpsCell::Value(FluxState::Failing) => {
                    (PillTone::Bad, "Failing".to_owned(), p.bad)
                }
                GitOpsCell::Value(other) => (PillTone::Idle, other.label().to_owned(), p.line_2),
                other @ (GitOpsCell::Unsupported(_)
                | GitOpsCell::NotRecorded
                | GitOpsCell::NotApplicable) => {
                    let (tone, words) = cell_words(other);
                    (tone, words, p.line_2)
                }
            };
            let name = Cell::Stacked {
                name: s.name.clone(),
                badges: Vec::new(),
                tool: "Flux".to_owned(),
                sub: format!(
                    "{} · {}",
                    s.kind.kind_name(),
                    s.namespace.as_deref().unwrap_or("")
                ),
            };
            let every = s
                .interval
                .as_deref()
                .map_or_else(String::new, |i| format!("every {i}"));
            Row {
                key: format!("{}/{}", s.kind.kind_name(), s.name),
                cells: vec![
                    Cell::Edged(edge, Box::new(name)),
                    Cell::Mono(s.url.clone().unwrap_or_else(|| "not set".to_owned()), every),
                    Cell::Pill(tone, state),
                    Cell::Mono(
                        s.revision
                            .clone()
                            .unwrap_or_else(|| "not reported".to_owned()),
                        String::new(),
                    ),
                    Cell::Muted(common::ago(s.fetched_since, ctx.view.now, "not reported")),
                    Cell::Text(if s.used_by.is_empty() {
                        "none read".to_owned()
                    } else {
                        s.used_by.join(", ")
                    }),
                ],
            }
        })
        .collect();
    let columns = vec![
        common::column("Source", None, false),
        common::column("URL", Some(260.0), false),
        common::column("Fetch", Some(110.0), false),
        common::column("Last fetched revision", Some(240.0), false),
        common::column("Fetched", Some(100.0), true),
        common::column("Used by", Some(220.0), true),
    ];
    common::table(ui, ctx, ("gitops-sources", &columns), &table, None);
}

/// The Projects mode (the mock's `w29ListProjects`): a table with each project, its applications
/// and `ApplicationSets`, the health of its applications as reported, and the destinations it
/// allows. A click filters the list by the project; the project named by an application but not
/// read says so.
pub(super) fn projects(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    rows: &[ProjectSummary],
    gaps: &[ListIssue],
) -> Option<String> {
    let theme = ctx.theme;
    issue_line::lines_inline(ui, ctx, "projects", gaps);
    if rows.is_empty() {
        common::muted(ui, &theme, "No AppProject was read in this scope.");
        return None;
    }
    let table: Vec<Row> = rows
        .iter()
        .map(|project| {
            let sub = match (&project.description, project.listed) {
                (Some(text), true) => text.clone(),
                (Some(text), false) => format!("{text} · named by an application; not read"),
                (None, true) => String::new(),
                (None, false) => "named by an application; not read".to_owned(),
            };
            let apps = match project.sets {
                0 => project.applications.to_string(),
                sets => format!(
                    "{} + {sets} ApplicationSet{}",
                    project.applications,
                    if sets == 1 { "" } else { "s" }
                ),
            };
            let health = project
                .health
                .iter()
                .map(|(segment, n)| (health_tone(segment), format!("{n} {}", segment.label())))
                .collect();
            Row {
                key: project.name.clone(),
                cells: vec![
                    Cell::NameSub(project.name.clone(), sub),
                    Cell::Text(apps),
                    Cell::Pills(health),
                    Cell::Text(if project.destinations.is_empty() {
                        "none".to_owned()
                    } else {
                        project.destinations.join("; ")
                    }),
                ],
            }
        })
        .collect();
    let columns = vec![
        common::column("AppProject", None, false),
        // A count, right-aligned as the mock's numbers are.
        Column {
            right: true,
            ..common::column("Applications", Some(150.0), false)
        },
        common::column("Health of its applications", Some(460.0), false),
        common::column("Destinations allowed", Some(300.0), true),
    ];
    let (clicked, _) = common::table(ui, ctx, ("gitops-projects", &columns), &table, None);
    clicked
        .and_then(|i| table.get(i))
        .map(|row| row.key.clone())
}

/// The tone of a health segment's pill in the Projects table.
fn health_tone(segment: &HealthSegment) -> PillTone {
    match segment {
        HealthSegment::Healthy => PillTone::Ok,
        HealthSegment::Degraded => PillTone::Bad,
        HealthSegment::Progressing | HealthSegment::Missing => PillTone::Warn,
        HealthSegment::FluxReady
        | HealthSegment::FluxReconciling
        | HealthSegment::FluxFailing
        | HealthSegment::Suspended
        | HealthSegment::FluxSuspended
        | HealthSegment::Terminating
        | HealthSegment::Unknown
        | HealthSegment::NoValue
        | HealthSegment::Unsupported(_) => PillTone::Idle,
    }
}

#[cfg(test)]
mod tests {
    //! provenance: derived from the Wave 29 mock (`design/mock/index.html`, `w29Badges`: "a 'Sync
    //! failed' badge even when sync says Synced", only on Argo CD rows; `w29KindLine`), owner
    //! approved 2026-12-06; and Argo CD's `status.operationState.phase` values (argo-cd
    //! `pkg/apis/application/v1alpha1/types.go`, read 2026-12-06). The objects are fictional.
    use super::*;
    use crate::screens::pill::PillTone;
    use kubecortex_core::{ArgoAppRow, CustomObject, FluxResourceKind, FluxRow, gitops_items};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    fn object(ns: &str, name: &str, fields: &Value) -> CustomObject {
        CustomObject {
            namespace: Some(ns.to_owned()),
            name: name.to_owned(),
            resource_version: "1".to_owned(),
            created: None,
            labels: BTreeMap::new(),
            annotations: BTreeMap::new(),
            fields: fields.as_object().map_or_else(BTreeMap::new, |m| {
                m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
            }),
            lifecycle: kubecortex_core::ObjectLifecycle::default(),
        }
    }

    #[test]
    fn a_failed_operation_is_badged_although_sync_says_synced() {
        let app = ArgoAppRow::from_object(&object(
            "argocd",
            "payments-gateway",
            &json!({"spec": {"project": "payments"},
                    "status": {"health": {"status": "Healthy"}, "sync": {"status": "Synced"},
                               "operationState": {"phase": "Failed"}}}),
        ));
        let items = gitops_items(&[app], &[], &[]);
        let item = &items[0];
        // Wave 30 (mock `w29Badges`): the badge sits in the name cell, not the Sync cell.
        let [sync, _] = status_cells(item);
        let super::common::Cell::Pill(tone, words) = sync else {
            panic!("the sync cell holds a pill");
        };
        assert_eq!((tone, words.as_str()), (PillTone::Ok, "Synced"));
        assert_eq!(
            badges(item),
            vec![(PillTone::Bad, "Sync failed".to_owned())]
        );
        // Wave 30: the project is its own column (the mock hides it in the kind line too), so
        // the kind line is the tool and then the kind alone.
        assert_eq!(item.tool().label(), "Argo CD");
        assert_eq!(kind_words(item), "Application");
    }

    #[test]
    fn a_failing_flux_object_is_not_badged_sync_failed() {
        // The badge is an Argo CD one; Flux says Failing in its own cell.
        let row = FluxRow::from_object(
            FluxResourceKind::Kustomization,
            &object(
                "flux-system",
                "payments",
                &json!({"status": {"conditions": [{"type": "Ready", "status": "False",
                         "reason": "ReconciliationFailed"}]}}),
            ),
        );
        let items = gitops_items(&[], &[], &[row]);
        assert_eq!(badges(&items[0]).len(), 0);
        assert_eq!(sync_pill(&items[0]), (PillTone::Bad, "Failing".to_owned()));
    }
    #[test]
    fn an_unsupported_health_is_shortened_in_the_legend_and_quoted_from_its_reason() {
        // provenance: derived from the mock's legend (`w29Bar`: "Unsupported: <value>", the count
        // after it) and the reason core writes for a value it does not know, which quotes the
        // value ("unknown argo cd health 'Hibernating'"), worked by hand.
        assert_eq!(
            quoted_value("unknown argo cd health 'Hibernating'"),
            Some("Hibernating")
        );
        assert_eq!(quoted_value("no quotes here"), None);
        assert_eq!(quoted_value("unknown ''"), None);
        let quoted = HealthSegment::Unsupported("unknown argo cd health 'Hibernating'".to_owned());
        assert_eq!(legend_words(&quoted), "Unsupported: Hibernating");
        // The full words stay the hover text: the segment's own label.
        assert_eq!(
            quoted.label(),
            "Unsupported: unknown argo cd health 'Hibernating'"
        );
        let unquoted = HealthSegment::Unsupported("no quotes here".to_owned());
        assert_eq!(legend_words(&unquoted), "Unsupported: no quotes here");
    }

    #[test]
    fn a_flux_objects_health_is_a_dash_and_its_readiness_is_in_sync() {
        // provenance: derived from the mock's `w29HealthCell` (a Flux object's health reads "Flux
        // reports readiness for this object, not health", shown as a dash) and `w29SyncCell`
        // (Flux readiness in the Sync cell), worked by hand over this fixture.
        let row = FluxRow::from_object(
            FluxResourceKind::Kustomization,
            &object(
                "flux-system",
                "infra",
                &json!({"status": {"conditions": [{"type": "Ready", "status": "False",
                         "reason": "ReconciliationFailed"}]}}),
            ),
        );
        let items = gitops_items(&[], &[], &[row]);
        let item = &items[0];
        assert!(matches!(health_cell(item), Cell::Muted(ref dash) if dash == "—"));
        assert!(matches!(
            sync_cell(item),
            Cell::Pill(PillTone::Bad, ref words) if words == "Failing"
        ));
    }

    #[test]
    fn the_all_tile_says_what_it_counts() {
        // provenance: derived from the mock's `w29Tiles` sub-line ("N applications, N
        // ApplicationSets, N Flux"), counted by hand over one Application and one Kustomization.
        let app = ArgoAppRow::from_object(&object(
            "argocd",
            "catalog",
            &json!({"spec": {"project": "default"},
                    "status": {"health": {"status": "Healthy"}, "sync": {"status": "Synced"}}}),
        ));
        let row = FluxRow::from_object(
            FluxResourceKind::Kustomization,
            &object("flux-system", "infra", &json!({})),
        );
        let items = gitops_items(&[app], &[], &[row]);
        let summary = GitOpsSummary::of(&items);
        assert_eq!(
            all_words(&summary),
            "1 applications, 0 ApplicationSets, 1 Flux"
        );
    }
}
