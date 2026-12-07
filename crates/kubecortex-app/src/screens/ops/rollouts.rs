//! Rollouts (`SCREENS.rollout`, `rolloutBody` and `PANE_DETAIL.rollout` in
//! `design/mock/index.html`): the list from `Api::watch_rollouts`, the pane with the canary steps
//! and the analysis runs. Promote is an [`OpsAsk::RolloutPromote`], offered while the rollout is
//! paused.
//!
//! Left out (listed in the report): Abort, Retry and Promote full.

use super::a11;
use super::common::{self, Cell, ListPane, Row, Tone};
use super::{DetailKey, Keys, OpsAsk, OpsFeed, OpsRequest, Out, Sub, more, words};
use crate::screens::pill::pill;
use crate::screens::states;
use crate::shell::{ContentCtx, FilterSpec};
use egui::Ui;
use kubecortex_api::ChangeKind;
use kubecortex_core::{AnalysisState, OperatorFamily, QueryResult, RolloutDetail, RolloutRow};

const ICON: &str = egui_phosphor::regular::STAIRS;

/// The list's columns.
fn columns() -> Vec<crate::screens::table::Column> {
    vec![
        common::column("Rollout", None, false),
        common::column("Strategy", Some(100.0), false),
        common::column("Phase", Some(120.0), false),
        common::column("Step", Some(90.0), false),
        common::column("Weight", Some(70.0), true),
        common::column("Analysis", Some(120.0), true),
    ]
}

/// Draws the screen.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    if common::gate(
        ui,
        ctx,
        feed,
        (OperatorFamily::ArgoRollouts, "Rollouts"),
        out,
    ) {
        return;
    }
    let listing = feed.rollouts.as_ref();
    let result = listing.and_then(|l| l.result);
    ctx.set_reading_again(listing.and_then(|l| l.reading_again));
    ctx.list_freshness_line(
        ui,
        result,
        ("rollout", "rollouts"),
        listing.and_then(|l| l.started),
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let name = ctx
        .context()
        .map_or("this context", |c| c.name.as_str())
        .to_owned();
    let items = match states::classify(result) {
        states::Body::Connecting => {
            let since = listing.and_then(|l| l.started);
            return states::loading(ui, &theme, ("rollouts", &name), &columns(), since);
        }
        states::Body::Forbidden(error) if ctx.view.scope.names().len() > 1 => {
            return states::refused(ui, ctx, "rollouts", error);
        }
        states::Body::Forbidden(error) | states::Body::Failed(error) => {
            return states::failed(ui, &theme, "rollouts", &name, error);
        }
        states::Body::Unsupported(reason) => {
            return states::unsupported(ui, &theme, "rollouts", reason);
        }
        states::Body::Rows { rows, .. } => rows,
    };
    let Some(picked) = narrowed(ui, ctx, sub, items) else {
        return;
    };
    let Some(shown) = filtered(ui, ctx, (&picked, states::is_partial(result))) else {
        // No rows to move over: a key pressed now is dropped, never kept for a later list.
        sub.keys = Keys::default();
        return;
    };
    let rows: Vec<Row> = shown.iter().map(|r| row(r)).collect();
    let list = ListPane {
        id: "rollouts",
        columns: columns(),
        rows: &rows,
        labels: ("Rollout", "Close details"),
    };
    common::list_with_pane(
        ui,
        ctx,
        sub,
        &list,
        |_, _| {},
        |ui, ctx, key, expanded, _tab| {
            let Some(item) = items.iter().find(|r| key_of(r) == key) else {
                return;
            };
            out.push(Out::Ops(OpsRequest::Read(detail_key(item))));
            let detail = feed
                .rollout_detail
                .as_ref()
                .filter(|d| *d.key == detail_key(item))
                .and_then(|d| d.result);
            pane(ui, ctx, (item, detail), expanded, feed, out);
        },
    );
    common::muted(
        ui,
        &theme,
        "Phase, step and weight come from each Rollout's status, written by the rollouts \
         controller. KubeCortex AI shows them as reported.",
    );
}

/// The rollouts whose name, or namespace when the list spans namespaces, contains `filter`,
/// ignoring case (the mock's `lfMatch`).
/// Draws the filter field and filters the rollouts. `None` when no list follows: the scope has
/// none, or the filter hid them all (each says so).
fn filtered<'a>(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    (items, partial): (&[&'a RolloutRow], bool),
) -> Option<Vec<&'a RolloutRow>> {
    let theme = ctx.theme;
    let by_namespace = ctx.view.scope.spans_namespaces();
    let shown = matching(items, (ctx.filter(), by_namespace));
    ctx.filter_field(
        ui,
        &FilterSpec {
            noun: "rollouts",
            shown: shown.len(),
            total: items.len(),
            by_namespace,
            hint: None,
            to_rows: false,
        },
    );
    if items.is_empty() {
        states::empty_in_scope(ui, &theme, "rollouts", partial);
        return None;
    }
    if shown.is_empty() {
        let miss = states::Miss {
            nouns: ("rollout", "rollouts"),
            filter: ctx.filter().trim(),
            total: items.len(),
            scope: Some(ctx.view.scope),
        };
        if states::list_no_match(ui, &theme, &miss) {
            ctx.clear_filter();
        }
        return None;
    }
    Some(shown)
}

fn matching<'a>(
    items: &[&'a RolloutRow],
    (filter, by_namespace): (&str, bool),
) -> Vec<&'a RolloutRow> {
    let needle = filter.trim().to_lowercase();
    let hit = |text: &str| text.to_lowercase().contains(&needle);
    items
        .iter()
        .copied()
        .filter(|r| {
            needle.is_empty()
                || hit(&r.name)
                || (by_namespace && r.namespace.as_deref().is_some_and(hit))
        })
        .collect()
}

/// The rollouts the home number picked (all of them without one), with its chip. `None` when
/// the number counts none of the rollouts in scope: a line says so instead of a list.
fn narrowed<'a>(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    sub: &mut Sub,
    items: &'a [RolloutRow],
) -> Option<Vec<&'a RolloutRow>> {
    let picked: Vec<&RolloutRow> = items
        .iter()
        .filter(|r| sub.rollout_pick.is_none_or(|pick| pick.keeps(r)))
        .collect();
    let Some(pick) = sub.rollout_pick else {
        return Some(picked);
    };
    if pick_chip(ui, ctx, pick, (picked.len(), items.len())) {
        sub.rollout_pick = None;
        return Some(items.iter().collect());
    }
    if picked.is_empty() && !items.is_empty() {
        // Not the empty-scope state: the scope has rollouts, none is counted by this number.
        common::line(
            ui,
            &ctx.theme,
            &format!("No rollout here is counted as {} now.", pick.words()),
        );
        return None;
    }
    Some(picked)
}

/// The home number's filter: "k of n" and a chip that removes it (the mock's `w29rf`).
/// Returns whether the chip was clicked.
fn pick_chip(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    pick: kubecortex_core::RolloutPick,
    (kept, total): (usize, usize),
) -> bool {
    let theme = ctx.theme;
    let mut clear = false;
    ui.horizontal(|ui| {
        common::muted(ui, &theme, &format!("{kept} of {total}"));
        let response = ui.button(format!("{} {}", pick.words(), egui_phosphor::regular::X));
        let name = format!("Remove the {} filter", pick.words());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
        clear = response.on_hover_text("Remove this filter").clicked();
    });
    ui.add_space(6.0);
    clear
}

fn key_of(r: &RolloutRow) -> String {
    format!("{}/{}", r.namespace.as_deref().unwrap_or(""), r.name)
}

fn detail_key(r: &RolloutRow) -> DetailKey {
    DetailKey::Rollout {
        namespace: r.namespace.clone().unwrap_or_default(),
        name: r.name.clone(),
        version: r.resource_version.clone(),
    }
}

fn step(r: &RolloutRow) -> String {
    match &r.progress {
        Some(p) if p.complete => "Complete".to_owned(),
        Some(p) => format!("{} of {}", p.number, p.total),
        None => "no steps".to_owned(),
    }
}

fn analysis(r: &RolloutRow) -> Cell {
    match &r.analysis {
        AnalysisState::NotReported => Cell::Muted("none".to_owned()),
        AnalysisState::Phase(phase) => {
            let (t, l) = words::analysis_phase(&kubecortex_core::Reported::Value(*phase));
            Cell::Pill(t, l)
        }
        AnalysisState::Unsupported { reason } => Cell::Pill(
            crate::screens::pill::PillTone::Idle,
            words::unsupported(reason),
        ),
    }
}

fn row(r: &RolloutRow) -> Row {
    let (t, l) = words::rollout_phase(&r.phase);
    Row {
        key: key_of(r),
        cells: vec![
            Cell::Name(r.name.clone()),
            Cell::Text(words::strategy(&r.strategy)),
            Cell::Pill(t, l),
            Cell::Text(step(r)),
            Cell::Text(
                r.canary_weight
                    .map_or_else(|| "not reported".to_owned(), |w| format!("{w}%")),
            ),
            analysis(r),
        ],
    }
}

fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (rollout, detail): (&RolloutRow, Option<&QueryResult<RolloutDetail>>),
    expanded: bool,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let r = rollout;
    let theme = ctx.theme;
    let p = theme.palette;
    let ns = r.namespace.as_deref().unwrap_or("");
    common::head(
        ui,
        ctx,
        (ICON, &format!("Rollout in {ns}"), &r.name),
        |ui| {
            let (t, l) = words::rollout_phase(&r.phase);
            pill(ui, &p, t, &l);
            common::muted(ui, &theme, "as reported by the rollouts controller");
        },
        |ui| {
            let promote = egui_phosphor::regular::ROCKET_LAUNCH;
            let paused = r.paused
                || matches!(
                    r.phase,
                    kubecortex_core::Reported::Value(kubecortex_core::RolloutPhase::Paused)
                );
            if paused {
                let action = a11::Action {
                    kind: ChangeKind::RolloutPromote,
                    target: (Some(ns), "Rollout", &r.name),
                    button: (promote, "Promote"),
                    primary: expanded,
                };
                if a11::action(ui, ctx, feed, &action) {
                    out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::RolloutPromote {
                        namespace: ns.to_owned(),
                        name: r.name.clone(),
                    })));
                }
            } else {
                ui.add_enabled_ui(false, |ui| {
                    common::button(ui, &theme, (promote, "Promote"), false);
                });
                common::muted(
                    ui,
                    &theme,
                    "Promote is offered while the rollout is paused.",
                );
            }
        },
    );
    summary(ui, ctx, r);
    details(ui, ctx, detail);
    let what = (OperatorFamily::ArgoRollouts.group(), "Rollout");
    more::custom(ui, ctx, feed, what, (r.namespace.as_deref(), &r.name), &[]);
}

/// Why it is paused and what its spec and status say.
fn summary(ui: &mut Ui, ctx: &ContentCtx<'_>, r: &RolloutRow) {
    let theme = ctx.theme;
    if !r.pause_reasons.is_empty() {
        common::section(ui, &theme, |ui| {
            common::notice(ui, &theme, Tone::Info, "Paused", &r.pause_reasons);
        });
    }
    let images = if r.images.is_empty() {
        "not reported".to_owned()
    } else {
        r.images.join(", ")
    };
    let count = |n: Option<u32>| n.map_or_else(|| "not reported".to_owned(), |n| n.to_string());
    let facts = vec![
        ("Strategy", words::strategy(&r.strategy)),
        ("Step", step(r)),
        ("Desired", count(r.replicas.desired)),
        ("Ready", count(r.replicas.ready)),
        ("Updated", count(r.replicas.updated)),
        ("Images", images),
    ];
    common::section(ui, &theme, |ui| {
        common::facts(ui, &theme, "rollout", &facts);
    });
}

/// The detail read: steps and analysis, or why there are none.
fn details(ui: &mut Ui, ctx: &ContentCtx<'_>, detail: Option<&QueryResult<RolloutDetail>>) {
    let theme = ctx.theme;
    let Some(d) = common::detail_value(ui, &theme, detail, "rollout") else {
        return;
    };
    steps(ui, ctx, d);
    analysis_runs(ui, ctx, d);
}

fn steps(ui: &mut Ui, ctx: &ContentCtx<'_>, d: &RolloutDetail) {
    let theme = ctx.theme;
    let p = theme.palette;
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "Steps");
        if d.steps.is_empty() {
            common::muted(ui, &theme, "This rollout has no canary steps.");
        }
        for s in &d.steps {
            ui.horizontal(|ui| {
                let (t, l) = words::step_state(s.state);
                ui.label(egui::RichText::new(format!("{}.", s.number)).color(p.ink_3));
                ui.label(egui::RichText::new(&s.label).color(p.ink));
                pill(ui, &p, t, l);
            });
        }
    });
}

fn analysis_runs(ui: &mut Ui, ctx: &ContentCtx<'_>, d: &RolloutDetail) {
    let theme = ctx.theme;
    let p = theme.palette;
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "Analysis");
        if d.analysis_runs.is_empty() {
            common::muted(ui, &theme, "No analysis run is reported for this rollout.");
        }
        for run in &d.analysis_runs {
            ui.horizontal(|ui| {
                let (t, l) = words::analysis_phase(&run.phase);
                ui.label(egui::RichText::new(&run.name).color(p.ink));
                pill(ui, &p, t, &l);
            });
            if let Some(message) = &run.message {
                common::muted(ui, &theme, message);
            }
            for m in &run.metrics {
                let (t, l) = words::analysis_phase(&m.phase);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&m.name).color(p.ink_2));
                    pill(ui, &p, t, &l);
                    common::muted(
                        ui,
                        &theme,
                        &format!(
                            "{} successful, {} failed, {} errors; failure limit {}",
                            m.successful, m.failed, m.errors, m.failure_limit
                        ),
                    );
                });
            }
        }
    });
}
