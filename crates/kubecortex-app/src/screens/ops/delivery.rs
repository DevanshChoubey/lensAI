//! Delivery home (`SCREENS.delivery`, "Delivery home (Wave 29)" in `design/mock/index.html`): one
//! card per tool with its health bar and clickable counts, then Needs attention beside Recent
//! activity, then the Flux sources.
//!
//! Every figure is the engine's (rule C5): the list is `gitops_items`, the counts are
//! `argo_card`, `flux_card` and `rollouts_card`, the bars are `GitOpsSummary`, and the lines are
//! `attention_lines`. This module only draws them.
//!
//! Left out, not faked: a count the engine cannot give exactly. "Sources failing" appears only
//! when every source kind was read. "Sync failed" has no summary tile of its own, so its count
//! opens the list on Tool and Kind only (the list then shows every Application, not only the
//! failed ones). A tool that cannot be read shows its one line and "Check again", never a zero.
//! The tool's title opens its list (or Rollouts); its (i) icon says what was read.

use super::delivery_lists::{self, Gap, Reading};
use super::{HomePick, OpsFeed, OpsRequest, Out, common};
use crate::shell::{ContentCtx, OpsScreen};
use crate::theme;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Button, Color32, CornerRadius, CursorIcon, FontId, Frame, Label, Margin, Rect, RichText, Sense,
    Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use kubecortex_core::{
    ArgoAppRow, ArgoAppSetRow, FacetGroup, FacetPicks, FluxResourceKind, FluxRow, GitOpsItem,
    GitOpsSummary, GitOpsTool, HealthSegment, OperatorFamily, OperatorPresence, QueryErrorKind,
    QueryResult, RolloutPick, RolloutRow, SummaryTile, argo_card, attention_lines, flux_card,
    gitops_items, rollouts_card,
};

/// The three tools, which card each one is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    /// Argo CD.
    Argo,
    /// Flux.
    Flux,
    /// Argo Rollouts.
    Rollouts,
}

/// One card: its tool, its engine family, its name and its icon.
#[derive(Debug, Clone, Copy)]
struct CardSpec {
    tool: Tool,
    family: OperatorFamily,
    name: &'static str,
    icon: &'static str,
}

/// Gap between the cards, and their widths in the mock's proportions (`w29dcs`: 4fr 4fr 3fr).
const CARD_GAP: f32 = 12.0;
const CARDS: [(f32, CardSpec); 3] = [
    (
        4.0,
        CardSpec {
            tool: Tool::Argo,
            family: OperatorFamily::ArgoCd,
            name: "Argo CD",
            icon: egui_phosphor::regular::GIT_BRANCH,
        },
    ),
    (
        4.0,
        CardSpec {
            tool: Tool::Flux,
            family: OperatorFamily::Flux,
            name: "Flux",
            icon: egui_phosphor::regular::ARROWS_CLOCKWISE,
        },
    ),
    (
        3.0,
        CardSpec {
            tool: Tool::Rollouts,
            family: OperatorFamily::ArgoRollouts,
            name: "Rollouts",
            icon: egui_phosphor::regular::STAIRS,
        },
    ),
];

/// How a count is coloured when it is not zero (the mock's `.w29dn` tones).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    /// Plain ink.
    Plain,
    /// Waiting or going away.
    Warn,
    /// Failing.
    Bad,
    /// Suspended or idle.
    Idle,
}

/// One count on a card. `pick` is `None` when the count is shown but cannot be opened.
struct Count {
    /// The number.
    n: u32,
    /// The words under it.
    label: &'static str,
    /// The colour when it is not zero.
    tone: Tone,
    /// Where a click goes.
    pick: Option<HomePick>,
}

/// What the cards count, read once per frame from the feed.
struct Board<'a> {
    /// The Argo CD applications, or why they are not read.
    apps: Reading<'a, ArgoAppRow>,
    /// The Flux Kustomizations and `HelmReleases` (one list), or why they are not read.
    flux: Result<Vec<FluxRow>, Gap>,
    /// The rollouts, or why they are not read.
    rollouts: Reading<'a, RolloutRow>,
    /// Each Flux source kind's listing.
    sources: Vec<(FluxResourceKind, Reading<'a, FluxRow>)>,
    /// Every `GitOps` item that could be read (an unread tool contributes none).
    items: Vec<GitOpsItem>,
    /// The Argo CD items of `items`.
    argo_items: Vec<GitOpsItem>,
    /// The Flux items of `items`.
    flux_items: Vec<GitOpsItem>,
    /// Every source row, when every source kind was read (the only time its count is exact).
    sources_all: Option<Vec<FluxRow>>,
}

/// Draws the home. Returns the pick of a clicked count, title, attention line or activity row.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) -> Option<HomePick> {
    let statuses = match feed.presence {
        None => {
            crate::screens::states::connecting(ui, &ctx.theme, "operators", context(ctx));
            return None;
        }
        Some(QueryResult::Unsupported { reason }) => {
            crate::screens::states::unsupported(ui, &ctx.theme, "operators", reason);
            return None;
        }
        Some(QueryResult::Error(error)) => {
            crate::screens::states::failed(ui, &ctx.theme, "operators", context(ctx), error);
            return None;
        }
        Some(QueryResult::Value(snapshot)) => &snapshot.value,
    };
    let data = read_board(feed);
    let rollout_rows: &[RolloutRow] = match &data.rollouts {
        Ok(rows) => rows,
        Err(_) => &[],
    };
    let lines = attention_lines(&data.items, rollout_rows);
    let cards = delivery_lists::fr_row(ui, CARD_GAP, &CARDS, |ui, spec| {
        let presence = statuses
            .iter()
            .find(|s| s.family == spec.family)
            .map(|s| &s.presence);
        // Every watch of the tool answered 404: the API server routes no such resource, so the
        // tool is not installed whatever the presence read saw when the context opened.
        let not_installed = OperatorPresence::NotInstalled {
            crd: crd_of(spec.tool),
        };
        let presence = if unrouted(feed, spec.tool) {
            Some(&not_installed)
        } else {
            presence
        };
        card(ui, ctx, spec, presence, &data, out)
    });
    ui.add_space(CARD_GAP);
    // The mock's `w29dgrid`: Needs attention (3fr) beside Recent activity (2fr).
    let lower = delivery_lists::fr_row(
        ui,
        CARD_GAP,
        &[(3.0, true), (2.0, false)],
        |ui, is_attention| {
            if is_attention {
                delivery_lists::attention(ui, ctx, &lines)
            } else {
                delivery_lists::activity(ui, ctx, (&data.items, rollout_rows))
            }
        },
    );
    ui.add_space(CARD_GAP);
    // Without Flux the strip is not drawn at all (the mock's `w29FluxOk`).
    let flux_installed = statuses.iter().any(|s| {
        s.family == OperatorFamily::Flux && matches!(s.presence, OperatorPresence::Installed { .. })
    });
    if flux_installed && !unrouted(feed, Tool::Flux) {
        delivery_lists::sources(ui, ctx, &data.sources);
    }
    cards
        .into_iter()
        .chain(lower)
        .find_map(std::convert::identity)
}

/// Whether every watch of `tool` answered `NotServed` (a 404: no such resource is routed).
fn unrouted(feed: &OpsFeed<'_>, tool: Tool) -> bool {
    fn not_served<T>(result: Option<&QueryResult<T>>) -> bool {
        matches!(result, Some(QueryResult::Error(e)) if e.kind == QueryErrorKind::NotServed)
    }
    match tool {
        Tool::Argo => feed.argo.as_ref().is_some_and(|l| not_served(l.result)),
        Tool::Flux => !feed.flux.is_empty() && feed.flux.iter().all(|(_, l)| not_served(l.result)),
        Tool::Rollouts => feed.rollouts.as_ref().is_some_and(|l| not_served(l.result)),
    }
}

fn context<'a>(ctx: &'a ContentCtx<'_>) -> &'a str {
    ctx.context().map_or("this context", |c| c.name.as_str())
}

/// Reads a listing's rows, or says why there are none yet.
fn reading<T>(result: Option<&QueryResult<Vec<T>>>) -> Reading<'_, T> {
    match result {
        None => Err(Gap::Waiting),
        Some(QueryResult::Value(snapshot)) => Ok(snapshot.value.as_slice()),
        Some(QueryResult::Unsupported { reason }) => Err(Gap::Unread(reason.clone())),
        Some(QueryResult::Error(error)) => Err(Gap::Unread(error.message.clone())),
    }
}

/// Reads every listing the cards need and derives the items once.
fn read_board<'a>(feed: &'a OpsFeed<'a>) -> Board<'a> {
    let apps = feed
        .argo
        .as_ref()
        .map_or(Err(Gap::Waiting), |l| reading(l.result));
    let sets: &[ArgoAppSetRow] = feed
        .argo_sets
        .as_ref()
        .and_then(|l| reading(l.result).ok())
        .unwrap_or(&[]);
    let flux: Result<Vec<FluxRow>, Gap> = if feed.flux.is_empty() {
        Err(Gap::Waiting)
    } else {
        let mut rows = Vec::new();
        let mut gap = None;
        for (_, listing) in &feed.flux {
            match reading(listing.result) {
                Ok(part) => rows.extend_from_slice(part),
                Err(missing) => gap = gap.or(Some(missing)),
            }
        }
        gap.map_or(Ok(rows), Err)
    };
    let rollouts = feed
        .rollouts
        .as_ref()
        .map_or(Err(Gap::Waiting), |l| reading(l.result));
    let sources: Vec<(FluxResourceKind, Reading<'_, FluxRow>)> = super::FLUX_SOURCE_KINDS
        .iter()
        .map(|kind| {
            let listing = feed
                .flux_sources
                .iter()
                .find(|(k, _)| k == kind)
                .map_or(Err(Gap::Waiting), |(_, l)| reading(l.result));
            (*kind, listing)
        })
        .collect();
    let apps_rows: &[ArgoAppRow] = match &apps {
        Ok(rows) => rows,
        Err(_) => &[],
    };
    let flux_rows: &[FluxRow] = match &flux {
        Ok(rows) => rows,
        Err(_) => &[],
    };
    let items = gitops_items(apps_rows, sets, flux_rows);
    let (argo_items, flux_items): (Vec<GitOpsItem>, Vec<GitOpsItem>) = items
        .iter()
        .cloned()
        .partition(|item| item.tool() == GitOpsTool::ArgoCd);
    let sources_all: Option<Vec<FluxRow>> = sources
        .iter()
        .map(|(_, listing)| listing.as_ref().ok().copied())
        .collect::<Option<Vec<&[FluxRow]>>>()
        .map(|parts| parts.into_iter().flatten().cloned().collect());
    Board {
        apps,
        flux,
        rollouts,
        sources,
        items,
        argo_items,
        flux_items,
        sources_all,
    }
}

/// One tool's card: its panel, with the body for its state. Returns the pick it made.
fn card(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    spec: CardSpec,
    presence: Option<&OperatorPresence>,
    data: &Board<'_>,
    out: &mut Vec<Out>,
) -> Option<HomePick> {
    let theme = ctx.theme;
    let mut pick = None;
    Frame::new()
        .fill(theme.palette.sheet)
        .stroke(Stroke::new(1.0, theme.palette.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            let Some(presence) = presence else {
                common::muted(ui, &theme, "The presence read did not report this tool.");
                return;
            };
            pick = card_body(ui, ctx, spec, presence, data, out);
        });
    pick
}

/// The card's head, then the body for the tool's state.
fn card_body(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    spec: CardSpec,
    presence: &OperatorPresence,
    data: &Board<'_>,
    out: &mut Vec<Out>,
) -> Option<HomePick> {
    let title_clicked = head(ui, ctx, spec, presence);
    match presence {
        OperatorPresence::Installed { .. } => {
            let picked = match spec.tool {
                Tool::Argo => argo_body(ui, ctx, data),
                Tool::Flux => flux_body(ui, ctx, data),
                Tool::Rollouts => rollouts_body(ui, ctx, data),
            };
            if title_clicked {
                Some(title_pick(spec.tool))
            } else {
                picked
            }
        }
        OperatorPresence::NotInstalled { .. } => {
            quiet_line(
                ui,
                ctx,
                egui_phosphor::regular::MINUS_CIRCLE,
                &format!("Not installed in {}", context(ctx)),
                false,
            );
            check_again(ui, ctx, out);
            None
        }
        OperatorPresence::NotReadable { .. } => {
            quiet_line(
                ui,
                ctx,
                egui_phosphor::regular::LOCK_SIMPLE,
                &format!("No permission to list {}, so no count is shown", spec.name),
                true,
            );
            check_again(ui, ctx, out);
            None
        }
        OperatorPresence::UnsupportedVersion { served, known } => {
            common::line(
                ui,
                &ctx.theme,
                &format!(
                    "{} is served as {}; KubeCortex AI reads {}. Nothing is read rather than \
                     guessed.",
                    crd_of(spec.tool),
                    served.join(", "),
                    known.join(", ")
                ),
            );
            check_again(ui, ctx, out);
            None
        }
    }
}

/// The card's title (a link to its list when the tool is installed) and its (i) icon.
/// Returns whether the title was clicked.
fn head(ui: &mut Ui, ctx: &ContentCtx<'_>, spec: CardSpec, presence: &OperatorPresence) -> bool {
    let p = ctx.theme.palette;
    let installed = matches!(presence, OperatorPresence::Installed { .. });
    let info = info_text(spec.tool, presence);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        ui.label(RichText::new(spec.icon).size(16.0).color(p.ink_3));
        let title = ui.add_enabled(
            installed,
            Button::new(
                RichText::new(spec.name)
                    .font(theme::semibold_font(13.5))
                    .color(p.ink),
            )
            .frame(false),
        );
        // The accessible name says what the title does: its visible name is also the name of
        // the screen's tab, so it cannot be the only label.
        let name = format!("{}, open its list", spec.name);
        title.widget_info(|| WidgetInfo::labeled(WidgetType::Button, installed, name.as_str()));
        let icon = ui
            .label(
                RichText::new(egui_phosphor::regular::INFO)
                    .size(14.0)
                    .color(p.ink_3),
            )
            .on_hover_text(info.as_str());
        icon.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, info.as_str()));
        title.clicked()
    })
    .inner
}

/// The (i) text: what the card read, and which versions, from the presence read.
fn info_text(tool: Tool, presence: &OperatorPresence) -> String {
    let crd = crd_of(tool);
    match presence {
        OperatorPresence::Installed { served_versions } => format!(
            "Read from {crd}, served as {}, when this context opened.",
            served_versions.join(", ")
        ),
        OperatorPresence::NotInstalled { .. } => {
            format!("{crd} was not found when this context opened, so nothing is read from it.")
        }
        OperatorPresence::NotReadable { reason } => format!("{crd} cannot be listed: {reason}"),
        OperatorPresence::UnsupportedVersion { served, known } => format!(
            "{crd} is served as {}; KubeCortex AI reads {}.",
            served.join(", "),
            known.join(", ")
        ),
    }
}

/// The pick of a title click: the tool's list, with no filter (Rollouts: the whole screen).
fn title_pick(tool: Tool) -> HomePick {
    match tool {
        Tool::Rollouts => HomePick::Rollouts(None),
        Tool::Argo => HomePick::Filter(
            OpsScreen::ArgoApps,
            None,
            picks(&[(FacetGroup::Tool, "Argo CD")]),
        ),
        Tool::Flux => HomePick::Filter(
            OpsScreen::ArgoApps,
            None,
            picks(&[(FacetGroup::Tool, "Flux")]),
        ),
    }
}

/// A one-line state of a tool that cannot be counted: a small icon and the words.
fn quiet_line(ui: &mut Ui, ctx: &ContentCtx<'_>, icon: &str, words: &str, warn: bool) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new(icon)
                .size(14.0)
                .color(if warn { p.warn } else { p.ink_3 }),
        );
        ui.label(RichText::new(words).color(p.ink_2));
    });
}

/// The CRD a card's tool is served under, for the version line.
fn crd_of(tool: Tool) -> String {
    match tool {
        Tool::Argo => OperatorFamily::ArgoCd.crd_name().to_owned(),
        Tool::Flux => OperatorFamily::Flux.crd_name().to_owned(),
        Tool::Rollouts => OperatorFamily::ArgoRollouts.crd_name().to_owned(),
    }
}

fn check_again(ui: &mut Ui, ctx: &ContentCtx<'_>, out: &mut Vec<Out>) {
    if common::button(ui, &ctx.theme, ("", "Check again"), false) {
        out.push(Out::Ops(OpsRequest::Refresh));
    }
}

/// A listing that cannot be counted yet: waiting for its first answer, or refused with why.
fn gap_line(ui: &mut Ui, ctx: &ContentCtx<'_>, name: &str, gap: &Gap) {
    let theme = ctx.theme;
    match gap {
        Gap::Waiting => common::muted(ui, &theme, &format!("Reading {name} for this context.")),
        Gap::Unread(reason) => super::issue_line::lines_inline(
            ui,
            ctx,
            name,
            &[super::issue_line::ListIssue::with(
                format!("{name} could not be read; nothing is counted"),
                reason.clone(),
            )],
        ),
    }
}

/// The facet picks of a list filter: each `(group, value)` is one pick.
fn picks(pairs: &[(FacetGroup, &str)]) -> FacetPicks {
    let mut out = FacetPicks::new();
    for (group, value) in pairs {
        out.entry(*group).or_default().insert((*value).to_owned());
    }
    out
}

/// The segments of a bar, with their colours, from the engine's summary.
fn summary_segments(
    p: &crate::theme::Palette,
    items: &[GitOpsItem],
) -> Vec<(String, u32, Color32)> {
    GitOpsSummary::of(items)
        .segments
        .iter()
        .map(|(seg, n)| (seg.label(), *n, segment_color(p, seg)))
        .collect()
}

/// The Argo CD card's body: the bar and four counts.
fn argo_body(ui: &mut Ui, ctx: &ContentCtx<'_>, data: &Board<'_>) -> Option<HomePick> {
    if let Err(gap) = &data.apps {
        gap_line(ui, ctx, "Argo CD applications", gap);
        return None;
    }
    health_bar(
        ui,
        ctx,
        &summary_segments(&ctx.theme.palette, &data.argo_items),
    );
    let card = argo_card(&data.argo_items);
    let apps = picks(&[
        (FacetGroup::Tool, "Argo CD"),
        (FacetGroup::Kind, "Application"),
    ]);
    let argo =
        |tile: Option<SummaryTile>| HomePick::Filter(OpsScreen::ArgoApps, tile, apps.clone());
    counts(
        ui,
        ctx,
        &[
            Count {
                n: card.applications,
                label: "Applications",
                tone: Tone::Plain,
                pick: Some(argo(None)),
            },
            Count {
                n: card.out_of_sync,
                label: "Out of sync",
                tone: Tone::Warn,
                pick: Some(argo(Some(SummaryTile::OutOfSync))),
            },
            Count {
                n: card.degraded,
                label: "Degraded",
                tone: Tone::Bad,
                pick: Some(argo(Some(SummaryTile::DegradedOrFailing))),
            },
            // No tile counts a failed sync: the list opens on Tool and Kind alone (see module doc).
            Count {
                n: card.sync_failed,
                label: "Sync failed",
                tone: Tone::Bad,
                pick: Some(argo(None)),
            },
        ],
    )
}

/// The Flux card's body: the bar and the counts; the sources count only when every kind was read.
fn flux_body(ui: &mut Ui, ctx: &ContentCtx<'_>, data: &Board<'_>) -> Option<HomePick> {
    if let Err(gap) = &data.flux {
        gap_line(ui, ctx, "Flux objects", gap);
        return None;
    }
    health_bar(
        ui,
        ctx,
        &summary_segments(&ctx.theme.palette, &data.flux_items),
    );
    let card = flux_card(&data.flux_items, data.sources_all.as_deref());
    let flux = picks(&[(FacetGroup::Tool, "Flux")]);
    let open =
        |tile: Option<SummaryTile>| HomePick::Filter(OpsScreen::ArgoApps, tile, flux.clone());
    let mut row = vec![
        Count {
            n: card.objects,
            label: "Objects",
            tone: Tone::Plain,
            pick: Some(open(None)),
        },
        Count {
            n: card.failing,
            label: "Failing",
            tone: Tone::Bad,
            pick: Some(open(Some(SummaryTile::DegradedOrFailing))),
        },
        Count {
            n: card.suspended,
            label: "Suspended",
            tone: Tone::Idle,
            pick: Some(open(Some(SummaryTile::Suspended))),
        },
    ];
    if let Some(n) = card.sources_failing {
        row.push(Count {
            n,
            label: "Sources failing",
            tone: Tone::Bad,
            pick: None,
        });
    }
    counts(ui, ctx, &row)
}

/// The Rollouts card's body: a bar from its counts and three counts. Each count opens the
/// Rollouts screen narrowed to the rows it counts (the mock's `rfilt`).
fn rollouts_body(ui: &mut Ui, ctx: &ContentCtx<'_>, data: &Board<'_>) -> Option<HomePick> {
    let rollouts = match &data.rollouts {
        Ok(rows) => *rows,
        Err(gap) => {
            gap_line(ui, ctx, "Rollouts", gap);
            return None;
        }
    };
    let card = rollouts_card(rollouts);
    let other = card.rollouts.saturating_sub(card.paused);
    let segments = [
        ("Paused".to_owned(), card.paused, ctx.theme.palette.warn),
        ("Other".to_owned(), other, ctx.theme.palette.line_2),
    ];
    health_bar(ui, ctx, &segments);
    counts(
        ui,
        ctx,
        &[
            Count {
                n: card.rollouts,
                label: "Rollouts",
                tone: Tone::Plain,
                pick: Some(HomePick::Rollouts(None)),
            },
            Count {
                n: card.paused,
                label: "Paused",
                tone: Tone::Warn,
                pick: Some(HomePick::Rollouts(Some(RolloutPick::Paused))),
            },
            Count {
                n: card.analysis_failing,
                label: "Analysis failing",
                tone: Tone::Bad,
                pick: Some(HomePick::Rollouts(Some(RolloutPick::AnalysisFailing))),
            },
        ],
    )
}

/// The colour of a health segment.
fn segment_color(p: &crate::theme::Palette, seg: &HealthSegment) -> Color32 {
    match seg {
        HealthSegment::Healthy | HealthSegment::FluxReady => p.ok,
        HealthSegment::Progressing | HealthSegment::FluxReconciling => p.info,
        HealthSegment::Degraded | HealthSegment::FluxFailing => p.bad,
        HealthSegment::Missing | HealthSegment::Terminating => p.warn,
        HealthSegment::Suspended | HealthSegment::FluxSuspended => p.ink_3,
        HealthSegment::Unknown | HealthSegment::NoValue | HealthSegment::Unsupported(_) => p.line_2,
    }
}

/// The health bar: a thin strip, one segment per value. Its words (the legend) are its hover
/// text and its accessible label, so the numbers stay the only text on the card.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
#[expect(
    clippy::cast_precision_loss,
    reason = "counts of objects in one context, far below 2^24"
)]
fn health_bar(ui: &mut Ui, ctx: &ContentCtx<'_>, segments: &[(String, u32, Color32)]) {
    let theme = ctx.theme;
    let total = segments
        .iter()
        .fold(0u32, |sum, (_, n, _)| sum.saturating_add(*n));
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 5.0), Sense::hover());
    let painter = ui.painter();
    if total == 0 {
        painter.rect_filled(rect, CornerRadius::same(2), theme.palette.line_2);
    } else {
        let mut x = rect.left();
        for (_, n, color) in segments.iter().filter(|(_, n, _)| *n > 0) {
            // A display ratio for the bar's pixels only: the counts shown are the engine's.
            let share = *n as f32 / total as f32;
            let w = width * share;
            let part = Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height()));
            painter.rect_filled(part, CornerRadius::ZERO, *color);
            x += w;
        }
    }
    let legend = segments
        .iter()
        .map(|(label, n, _)| format!("{label} {n}"))
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    response
        .on_hover_text(legend.as_str())
        .widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, legend.as_str()));
}

/// The counts, one per column, each its number over its words. Returns the first pick clicked.
fn counts(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &[Count]) -> Option<HomePick> {
    let mut picked = None;
    ui.columns(row.len(), |cols| {
        for (col, count) in cols.iter_mut().zip(row) {
            let job = count_words(ctx, count);
            let sense = if count.pick.is_some() {
                Sense::click()
            } else {
                Sense::hover()
            };
            let response = col.add(Label::new(job).sense(sense));
            if let Some(pick) = &count.pick
                && response.on_hover_cursor(CursorIcon::PointingHand).clicked()
                && picked.is_none()
            {
                picked = Some(pick.clone());
            }
        }
    });
    picked
}

/// A count's number over its words, coloured as its tone when it is not zero.
fn count_words(ctx: &ContentCtx<'_>, count: &Count) -> LayoutJob {
    let p = ctx.theme.palette;
    let number = if count.n == 0 {
        p.ink
    } else {
        match count.tone {
            Tone::Plain => p.ink,
            Tone::Warn => p.warn,
            Tone::Bad => p.bad,
            Tone::Idle => p.ink_2,
        }
    };
    let mut job = LayoutJob::default();
    job.append(
        &count.n.to_string(),
        0.0,
        TextFormat {
            font_id: theme::semibold_font(22.0),
            color: number,
            ..Default::default()
        },
    );
    job.append(
        &format!("\n{}", count.label),
        0.0,
        TextFormat {
            font_id: FontId::proportional(12.0),
            color: p.ink_3,
            ..Default::default()
        },
    );
    job
}
