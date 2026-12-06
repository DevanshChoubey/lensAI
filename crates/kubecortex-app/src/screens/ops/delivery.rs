//! Delivery home (`SCREENS.delivery`, `toolPanel` in `design/mock/index.html`): one panel per
//! tool from `Api::operator_presence`, then what needs attention.
//!
//! Left out, not faked (rule C5): the panels' health counts ("3 out of sync, 1 degraded"). The
//! engine gives no such count; `docs/interface-requests.md` asks for it. The attention list is
//! the rows the engine itself flagged: an application whose `Attention` is `Needs`, a Flux
//! resource whose Ready condition is `False` and is not suspended, and a rollout whose phase is
//! `Degraded` or whose analysis reports `Failed` or `Error`.

use super::common::{self, Cell, Row};
use super::{HomePick, OpsFeed, OpsRequest, Out, words};
use crate::screens::pill::PillTone;
use crate::shell::{ContentCtx, NavItem, OpsScreen};
use egui::Ui;
use kubecortex_core::{
    AnalysisPhase, AnalysisState, Attention, AttentionReason, OperatorFamily, OperatorPresence,
    QueryResult, Reported, RolloutPhase,
};

/// The three tools in the mock's order, with the mock's names, icons and screens.
const TOOLS: [(OperatorFamily, &str, &str, NavItem); 3] = [
    (
        OperatorFamily::ArgoCd,
        "Argo CD",
        egui_phosphor::regular::GIT_BRANCH,
        NavItem::ArgoApps,
    ),
    (
        OperatorFamily::Flux,
        "Flux",
        egui_phosphor::regular::ARROWS_CLOCKWISE,
        NavItem::FluxResources,
    ),
    (
        OperatorFamily::ArgoRollouts,
        "Rollouts",
        egui_phosphor::regular::STAIRS,
        NavItem::Rollouts,
    ),
];

/// Draws the home. Returns the row to open when an attention row was clicked.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) -> Option<HomePick> {
    let theme = ctx.theme;
    common::muted(
        ui,
        &theme,
        "Argo CD, Flux and Rollouts, found from the CRDs this context served when it opened.",
    );
    ui.add_space(6.0);
    ctx.freshness_line(ui, feed.presence, "operators", None);
    ui.add_space(12.0);
    let statuses = match feed.presence {
        None => {
            crate::screens::states::connecting(ui, &theme, "operators", context(ctx));
            return None;
        }
        Some(QueryResult::Unsupported { reason }) => {
            crate::screens::states::unsupported(ui, &theme, "operators", reason);
            return None;
        }
        Some(QueryResult::Error(error)) => {
            crate::screens::states::failed(ui, &theme, "operators", context(ctx), error);
            return None;
        }
        Some(QueryResult::Value(snapshot)) => &snapshot.value,
    };
    ui.columns(3, |cols| {
        for (col, (family, name, icon, go)) in cols.iter_mut().zip(TOOLS) {
            let presence = statuses
                .iter()
                .find(|s| s.family == family)
                .map(|s| &s.presence);
            tool_panel(col, ctx, (family, name, icon, go), presence, out);
        }
    });
    ui.add_space(14.0);
    attention(ui, ctx, feed).map(|(screen, key)| HomePick::Open(screen, key))
}

fn context<'a>(ctx: &'a ContentCtx<'_>) -> &'a str {
    ctx.context().map_or("this context", |c| c.name.as_str())
}

/// One `toolPanel`.
fn tool_panel(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (family, name, icon, go): (OperatorFamily, &str, &str, NavItem),
    presence: Option<&OperatorPresence>,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let Some(presence) = presence else {
        common::panel(ui, &theme, (icon, name), None, |ui| {
            common::muted(ui, &theme, "The presence read did not report this tool.");
        });
        return;
    };
    let chip = words::presence(presence);
    common::panel(ui, &theme, (icon, name), Some(chip), |ui| match presence {
        OperatorPresence::Installed { served_versions } => {
            common::muted(
                ui,
                &theme,
                &format!(
                    "Found {}, served as {}.",
                    family.crd_name(),
                    served_versions.join(", ")
                ),
            );
            if common::button(ui, &theme, ("", &format!("Open {name}")), false) {
                out.push(Out::Go(go));
            }
        }
        OperatorPresence::NotInstalled { crd } => {
            common::line(
                ui,
                &theme,
                &format!(
                    "KubeCortex AI looked for the CustomResourceDefinition {crd} when this context \
                     opened and the cluster does not have it. Nothing is wrong with your \
                     access: {name} is not installed here, or it runs under a group KubeCortex AI \
                     does not read."
                ),
            );
            look_again(ui, ctx, out);
        }
        OperatorPresence::NotReadable { reason } => {
            common::line(
                ui,
                &theme,
                &format!("{reason}. This is a refusal, not an empty cluster, so nothing is shown."),
            );
            look_again(ui, ctx, out);
        }
        OperatorPresence::UnsupportedVersion { served, known } => {
            common::line(
                ui,
                &theme,
                &format!(
                    "{} is served as {}; KubeCortex AI reads {}. Nothing is read rather than guessed.",
                    family.crd_name(),
                    served.join(", "),
                    known.join(", ")
                ),
            );
            look_again(ui, ctx, out);
        }
    });
}

fn look_again(ui: &mut Ui, ctx: &ContentCtx<'_>, out: &mut Vec<Out>) {
    if common::button(ui, &ctx.theme, ("", "Look again"), false) {
        out.push(Out::Ops(OpsRequest::Refresh));
    }
}

/// What one attention row opens: the screen and the row's key.
type Found = Vec<(Row, (OpsScreen, String))>;

/// The Needs attention panel: the rows the engine flagged, in tool order.
fn attention(ui: &mut Ui, ctx: &ContentCtx<'_>, feed: &OpsFeed<'_>) -> Option<(OpsScreen, String)> {
    let theme = ctx.theme;
    let name = context(ctx).to_owned();
    let mut found = Found::new();
    argo_attention(feed, &name, &mut found);
    flux_attention(feed, &name, &mut found);
    rollout_attention(feed, &name, &mut found);
    let (rows, targets): (Vec<Row>, Vec<(OpsScreen, String)>) = found.into_iter().unzip();
    let mut picked = None;
    common::panel(ui, &theme, ("", "Needs attention"), None, |ui| {
        if rows.is_empty() {
            common::muted(ui, &theme, "Nothing the tools report needs attention.");
        } else {
            let columns = vec![
                common::column("State", Some(90.0), false),
                common::column("Object", Some(240.0), false),
                common::column("Why", None, false),
                common::column("Context", Some(120.0), true),
            ];
            let (clicked, _) =
                common::table_fit(ui, ctx, ("delivery-attention", &columns), &rows, None);
            picked = clicked.and_then(|i| targets.get(i)).cloned();
        }
        common::muted(
            ui,
            &theme,
            "A tool that is not installed or cannot be listed contributes nothing here, and is \
             never counted as healthy.",
        );
    });
    picked
}

fn argo_attention(feed: &OpsFeed<'_>, name: &str, found: &mut Found) {
    let Some(apps) = feed.argo.as_ref().and_then(|l| value(l.result)) else {
        return;
    };
    for app in &apps.value {
        let Attention::Needs(reason) = &app.attention else {
            continue;
        };
        let why = match reason {
            AttentionReason::NotHealthy => words::health(&app.health).1,
            AttentionReason::NotSynced => words::sync(&app.sync).1,
            AttentionReason::NotHealthyAndNotSynced => format!(
                "{}, {}",
                words::health(&app.health).1,
                words::sync(&app.sync).1
            ),
        };
        let key = format!("{}/{}", app.namespace.as_deref().unwrap_or(""), app.name);
        let what = format!("Application {}", app.name);
        found.push((
            attention_row(&key, "Failing", &what, why, name),
            (OpsScreen::ArgoApps, key.clone()),
        ));
    }
}

fn flux_attention(feed: &OpsFeed<'_>, name: &str, found: &mut Found) {
    for (_, listing) in &feed.flux {
        let Some(rows) = value(listing.result) else {
            continue;
        };
        for row in &rows.value {
            let failing = !row.suspended
                && matches!(
                    row.ready,
                    Reported::Value(kubecortex_core::FluxReady::False { .. })
                );
            if !failing {
                continue;
            }
            let key = super::flux::key_of(row);
            let why = row
                .message
                .clone()
                .unwrap_or_else(|| "Ready is False".to_owned());
            let what = format!("{} {}", row.kind.kind_name(), row.name);
            found.push((
                attention_row(&key, "Failing", &what, format!("Failing: {why}"), name),
                (OpsScreen::Flux, key.clone()),
            ));
        }
    }
}

fn rollout_attention(feed: &OpsFeed<'_>, name: &str, found: &mut Found) {
    let Some(rolls) = feed.rollouts.as_ref().and_then(|l| value(l.result)) else {
        return;
    };
    for r in &rolls.value {
        let degraded = matches!(r.phase, Reported::Value(RolloutPhase::Degraded));
        let analysis = matches!(
            r.analysis,
            AnalysisState::Phase(AnalysisPhase::Failed | AnalysisPhase::Error)
        );
        if !degraded && !analysis {
            continue;
        }
        let key = format!("{}/{}", r.namespace.as_deref().unwrap_or(""), r.name);
        let mut why = words::rollout_phase(&r.phase).1;
        if let Some(p) = &r.progress {
            why = format!("{why} at step {} of {}", p.number, p.total);
        }
        if analysis {
            why.push_str(", analysis failing");
        }
        let state = if degraded { "Failing" } else { "Stuck" };
        let what = format!("Rollout {}", r.name);
        found.push((
            attention_row(&key, state, &what, why, name),
            (OpsScreen::Rollouts, key.clone()),
        ));
    }
}

fn value<T>(result: Option<&QueryResult<T>>) -> Option<&kubecortex_core::Snapshot<T>> {
    match result {
        Some(QueryResult::Value(snapshot)) => Some(snapshot),
        Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => None,
    }
}

fn attention_row(key: &str, state: &str, what: &str, why: String, context: &str) -> Row {
    let tone = if state == "Failing" {
        PillTone::Bad
    } else {
        PillTone::Warn
    };
    Row {
        key: key.to_owned(),
        cells: vec![
            Cell::Pill(tone, state.to_owned()),
            Cell::Name(what.to_owned()),
            Cell::Text(why),
            Cell::Muted(context.to_owned()),
        ],
    }
}
