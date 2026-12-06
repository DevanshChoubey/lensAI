//! The Argo CD application page (`#screen=argo-app` in `design/mock/index.html`): the side pane
//! of a row on the GitOps applications list, and the same pane expanded. Facts, the controller's
//! notes, Resources and History (Wave 10), redrawn for Wave 29.

use super::a11;
use super::argo::destination;
use super::common::{self, Cell, Row, Tone};
use super::{OpsAsk, OpsFeed, OpsRequest, Out, PageState, more, words};
use crate::screens::pill::pill;
use crate::shell::ContentCtx;
use egui::Ui;
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    ArgoAppDetail, ArgoAppRow, AutoSync, Initiator, OperatorFamily, QueryResult, Reported,
};

const ICON: &str = egui_phosphor::regular::GIT_BRANCH;

/// Draws the pane of `app`, or the page when `expanded`.
pub(super) fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (app, detail): (&ArgoAppRow, Option<&QueryResult<ArgoAppDetail>>),
    (expanded, tab, _page): (bool, &mut usize, &mut PageState),
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let ns = app.namespace.as_deref().unwrap_or("");
    common::head(
        ui,
        ctx,
        (ICON, &format!("Application in {ns}"), &app.name),
        |ui| {
            let (t, l) = words::health(&app.health);
            pill(ui, &p, t, &l);
            let (t, l) = words::sync(&app.sync);
            pill(ui, &p, t, &l);
            common::muted(ui, &theme, "as reported by the Argo CD controller");
        },
        |ui| {
            let icon = egui_phosphor::regular::ARROWS_CLOCKWISE;
            let sync = a11::Action {
                kind: ChangeKind::ArgoSync,
                target: (Some(ns), "Application", &app.name),
                button: (icon, "Sync"),
                primary: expanded,
            };
            if a11::action(ui, ctx, feed, &sync) {
                out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::ArgoSync {
                    namespace: ns.to_owned(),
                    name: app.name.clone(),
                })));
            }
        },
    );
    let facts = facts(ctx, app);
    common::section(ui, &theme, |ui| {
        if expanded {
            let (left, right) = facts.split_at(4);
            ui.columns(2, |cols| {
                if let [a, b] = cols {
                    common::facts(a, &theme, "argo-l", left);
                    common::facts(b, &theme, "argo-r", right);
                }
            });
        } else {
            common::facts(ui, &theme, "argo", &facts);
        }
    });
    if let Some(detail) = common::detail_value(ui, &theme, detail, "application") {
        notes(ui, ctx, detail);
        common::tabs(ui, &theme, &["Resources", "History"], tab);
        if *tab == 1 {
            history(ui, ctx, detail, expanded);
        } else {
            resources(ui, ctx, detail, expanded);
        }
    }
    let what = (OperatorFamily::ArgoCd.group(), "Application");
    more::custom(
        ui,
        ctx,
        feed,
        what,
        (app.namespace.as_deref(), &app.name),
        &[],
    );
}

fn facts(ctx: &ContentCtx<'_>, a: &ArgoAppRow) -> Vec<(&'static str, String)> {
    let not_set = || "not set".to_owned();
    let source = a.source.as_ref().map_or_else(not_set, |s| {
        let at = s.path.as_ref().or(s.chart.as_ref());
        match at {
            Some(path) => format!("{}, path {path}", s.repo_url),
            None => s.repo_url.clone(),
        }
    });
    let policy = match a.policy {
        AutoSync::Manual => "Manual".to_owned(),
        AutoSync::Automated { prune, self_heal } => format!(
            "Automated{}{}",
            if prune { ", prune" } else { "" },
            if self_heal { ", self heal" } else { "" }
        ),
    };
    vec![
        ("Project", a.project.clone().unwrap_or_else(not_set)),
        ("Source", source),
        (
            "Git revision",
            a.git_revision.clone().unwrap_or_else(not_set),
        ),
        (
            "Live revision",
            a.live_revision.clone().unwrap_or_else(not_set),
        ),
        ("Destination", destination(a)),
        ("Sync policy", policy),
        ("Last sync", common::ago(a.last_sync, ctx.view.now, "never")),
    ]
}

/// The conditions, or the differences the engine found between Git and the cluster.
fn notes(ui: &mut Ui, ctx: &ContentCtx<'_>, d: &ArgoAppDetail) {
    let theme = ctx.theme;
    let summary = &d.summary;
    if d.conditions.is_empty() && summary.out_of_sync == 0 {
        return;
    }
    common::section(ui, &theme, |ui| {
        for c in &d.conditions {
            let lines: Vec<String> = c.message.iter().cloned().collect();
            common::notice(ui, &theme, Tone::Warn, &c.kind, &lines);
        }
        if summary.out_of_sync > 0 {
            let title = match summary.out_of_sync {
                1 => "1 difference between Git and the cluster".to_owned(),
                n => format!("{n} differences between Git and the cluster"),
            };
            let mut lines: Vec<String> = summary
                .out_of_sync_resources
                .iter()
                .map(|r| match &r.namespace {
                    Some(ns) => format!("{} {ns}/{}", r.kind, r.name),
                    None => format!("{} {}", r.kind, r.name),
                })
                .collect();
            if !summary.field_diff_unsupported.is_empty() {
                lines.push(summary.field_diff_unsupported.clone());
            }
            common::notice(ui, &theme, Tone::Info, &title, &lines);
        }
    });
}

fn resources(ui: &mut Ui, ctx: &ContentCtx<'_>, d: &ArgoAppDetail, wide: bool) {
    let rows: Vec<Row> = d
        .resources
        .iter()
        .map(|r| {
            let (st, sl) = words::sync(&r.sync);
            let health = match &r.health {
                Reported::Absent => Cell::Muted("none reported".to_owned()),
                other @ (Reported::Value(_) | Reported::Unsupported { .. }) => {
                    let (t, l) = words::health(other);
                    Cell::Pill(t, l)
                }
            };
            Row {
                key: format!("{}/{}", r.kind, r.name),
                cells: vec![
                    Cell::Text(r.kind.clone()),
                    Cell::Name(r.name.clone()),
                    Cell::Text(r.namespace.clone().unwrap_or_default()),
                    Cell::Pill(st, sl),
                    health,
                ],
            }
        })
        .collect();
    let columns = vec![
        common::column("Kind", Some(110.0), false),
        common::column("Name", None, false),
        crate::screens::table::Column {
            enabled: wide,
            ..common::column("Namespace", Some(110.0), false)
        },
        common::column("Sync", Some(116.0), false),
        common::column("Health", Some(126.0), false),
    ];
    common::section(ui, &ctx.theme, |ui| {
        common::table_fit(ui, ctx, ("argo-resources", &columns), &rows, None);
        common::muted(
            ui,
            &ctx.theme,
            "Resources come from the Application's status.",
        );
    });
}

fn history(ui: &mut Ui, ctx: &ContentCtx<'_>, d: &ArgoAppDetail, wide: bool) {
    let theme = ctx.theme;
    if d.history.is_empty() {
        common::section(ui, &theme, |ui| {
            common::muted(ui, &theme, "No sync has run yet, so there is no history.");
        });
        return;
    }
    let rows: Vec<Row> = d
        .history
        .iter()
        .map(|h| Row {
            key: h.id.to_string(),
            cells: vec![
                Cell::Text(h.id.to_string()),
                Cell::Text(
                    h.revision
                        .clone()
                        .unwrap_or_else(|| "not recorded".to_owned()),
                ),
                Cell::Muted(common::ago(h.deployed_at, ctx.view.now, "not recorded")),
                Cell::Text(h.source_path.clone().unwrap_or_default()),
                Cell::Text(match &h.initiator {
                    Initiator::User { username } => username.clone(),
                    Initiator::Automated => "automated sync".to_owned(),
                    Initiator::Unknown => "not recorded".to_owned(),
                }),
            ],
        })
        .collect();
    let columns = vec![
        common::column("Id", Some(50.0), false),
        common::column("Revision", None, false),
        common::column("Deployed", Some(100.0), false),
        crate::screens::table::Column {
            enabled: wide,
            ..common::column("Source path", Some(140.0), false)
        },
        common::column("Started by", Some(130.0), false),
    ];
    common::section(ui, &theme, |ui| {
        common::table_fit(ui, ctx, ("argo-history", &columns), &rows, None);
        common::muted(
            ui,
            &theme,
            "Argo CD keeps a limited number of syncs. Older ones are gone.",
        );
    });
}
