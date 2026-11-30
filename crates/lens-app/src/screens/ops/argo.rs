//! Argo CD applications (`SCREENS["argo-apps"]`, `argoBody` and `PANE_DETAIL["argo-apps"]` in
//! `design/mock/index.html`): the list from `Api::watch_argo_apps`, the side pane, and the full
//! details (two fact columns, Resources and History) when it is expanded. Sync is an
//! [`OpsAsk::ArgoSync`]; the dialog shows the engine's dry run and warnings.
//!
//! Left out (listed in the report): the bulk tick column and "Sync N applications", Refresh and
//! Hard refresh (the mock draws none of them on this screen's rows).

use super::common::{self, Cell, ListPane, Row, Tone};
use super::{DetailKey, OpsAsk, OpsFeed, OpsRequest, Out, Sub, words};
use crate::screens::pill::pill;
use crate::screens::states;
use crate::shell::ContentCtx;
use egui::Ui;
use lens_core::{
    ArgoAppDetail, ArgoAppRow, AutoSync, Initiator, OperatorFamily, QueryResult, Reported,
};

const ICON: &str = egui_phosphor::regular::GIT_BRANCH;

/// Draws the screen.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    if common::gate(ui, ctx, feed, (OperatorFamily::ArgoCd, "Argo CD"), out) {
        return;
    }
    let listing = feed.argo.as_ref();
    let result = listing.and_then(|l| l.result);
    ctx.list_freshness_line(
        ui,
        result,
        ("application", "applications"),
        listing.and_then(|l| l.started),
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let name = ctx
        .context()
        .map_or("this context", |c| c.name.as_str())
        .to_owned();
    let apps = match states::classify(result) {
        states::Body::Connecting => {
            return states::connecting(ui, &theme, "Argo CD applications", &name);
        }
        states::Body::Forbidden(error) | states::Body::Failed(error) => {
            return states::failed(ui, &theme, "Argo CD applications", &name, error);
        }
        states::Body::Unsupported(reason) => {
            return states::unsupported(ui, &theme, "Argo CD applications", reason);
        }
        states::Body::Rows { rows, .. } => rows,
    };
    if apps.is_empty() {
        states::empty(ui, &theme, "Argo CD applications", "this scope", true);
        return;
    }
    let rows: Vec<Row> = apps.iter().map(|a| row(ctx, a)).collect();
    let list = ListPane {
        id: "argo-apps",
        columns: vec![
            common::column("Application", None, false),
            common::column("Health", Some(150.0), false),
            common::column("Sync", Some(120.0), false),
            common::column("Destination", Some(170.0), true),
            common::column("Git revision", Some(120.0), true),
            common::column("Last sync", Some(90.0), false),
        ],
        rows: &rows,
        labels: ("Application", "Close details"),
    };
    common::list_with_pane(
        ui,
        ctx,
        sub,
        list,
        |ui, ctx| unknown_banner(ui, ctx, apps),
        |ui, ctx, key, expanded, tab| {
            let Some(app) = apps.iter().find(|a| key_of(a) == key) else {
                return;
            };
            out.push(Out::Ops(OpsRequest::Read(detail_key(app))));
            let detail = feed
                .argo_detail
                .as_ref()
                .filter(|d| *d.key == detail_key(app))
                .and_then(|d| d.result);
            pane(ui, ctx, (app, detail), (expanded, tab), out);
        },
    );
    common::muted(
        ui,
        &theme,
        "Health and sync come from each Application's status, written by the Argo CD \
         controller. lens-oss shows them as reported. Click a row for its details; double click \
         for the full page.",
    );
}

/// The list key of an application.
pub(super) fn key_of(app: &ArgoAppRow) -> String {
    format!("{}/{}", app.namespace.as_deref().unwrap_or(""), app.name)
}

fn detail_key(app: &ArgoAppRow) -> DetailKey {
    DetailKey::Argo {
        namespace: app.namespace.clone().unwrap_or_default(),
        name: app.name.clone(),
        version: app.resource_version.clone(),
    }
}

fn row(ctx: &ContentCtx<'_>, a: &ArgoAppRow) -> Row {
    let (ht, hl) = words::health(&a.health);
    let (st, sl) = words::sync(&a.sync);
    Row {
        key: key_of(a),
        cells: vec![
            Cell::Name(a.name.clone()),
            Cell::Pill(ht, hl),
            Cell::Pill(st, sl),
            Cell::Text(destination(a)),
            Cell::Text(
                a.git_revision
                    .clone()
                    .unwrap_or_else(|| "not set".to_owned()),
            ),
            Cell::Muted(common::ago(a.last_sync, ctx.view.now, "never")),
        ],
    }
}

fn destination(a: &ArgoAppRow) -> String {
    let d = &a.destination;
    let cluster = d
        .name
        .clone()
        .or_else(|| d.server.clone())
        .unwrap_or_else(|| "not set".to_owned());
    match &d.namespace {
        Some(ns) => format!("{cluster}, {ns}"),
        None => cluster,
    }
}

/// The notice for values the app does not know: each one named, never counted as healthy.
fn unknown_banner(ui: &mut Ui, ctx: &ContentCtx<'_>, apps: &[ArgoAppRow]) {
    let mut lines = Vec::new();
    for a in apps {
        if let Reported::Unsupported { reason } = &a.health {
            lines.push(format!("{} reports health: {reason}.", a.name));
        }
        if let Reported::Unsupported { reason } = &a.sync {
            lines.push(format!("{} reports sync: {reason}.", a.name));
        }
    }
    if lines.is_empty() {
        return;
    }
    lines.push(
        "It is shown as reported and never mapped to a colour or counted as healthy.".to_owned(),
    );
    common::notice(
        ui,
        &ctx.theme,
        Tone::Warn,
        "An application reports a value this version does not know",
        &lines,
    );
}

fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (app, detail): (&ArgoAppRow, Option<&QueryResult<ArgoAppDetail>>),
    (expanded, tab): (bool, &mut usize),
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
            if common::button(ui, &theme, (icon, "Sync"), expanded) {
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
    let detail = match detail {
        None => {
            common::section(ui, &theme, |ui| {
                common::muted(ui, &theme, "Reading the application's status...");
            });
            return;
        }
        Some(QueryResult::Unsupported { reason }) => {
            common::section(ui, &theme, |ui| {
                common::notice(
                    ui,
                    &theme,
                    Tone::Warn,
                    "Details are not supported here",
                    &[reason.clone()],
                );
            });
            return;
        }
        Some(QueryResult::Error(error)) => {
            common::section(ui, &theme, |ui| {
                common::notice(
                    ui,
                    &theme,
                    Tone::Bad,
                    "The details could not be read",
                    &[error.message.clone()],
                );
            });
            return;
        }
        Some(QueryResult::Value(snapshot)) => &snapshot.value,
    };
    notes(ui, ctx, detail);
    common::tabs(ui, &theme, &["Resources", "History"], tab);
    if *tab == 1 {
        history(ui, ctx, detail, expanded);
    } else {
        resources(ui, ctx, detail, expanded);
    }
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
                other => {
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
        common::column("Sync", Some(100.0), false),
        common::column("Health", Some(110.0), false),
    ];
    common::table_fit(ui, ctx, ("argo-resources", &columns), &rows, None);
    common::section(ui, &ctx.theme, |ui| {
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
    common::table_fit(ui, ctx, ("argo-history", &columns), &rows, None);
    common::section(ui, &theme, |ui| {
        common::muted(
            ui,
            &theme,
            "Argo CD keeps a limited number of syncs. Older ones are gone.",
        );
    });
}
