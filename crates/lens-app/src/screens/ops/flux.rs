//! Flux resources (`SCREENS.flux`, `fluxBody` and `PANE_DETAIL.flux` in
//! `design/mock/index.html`): Kustomizations and HelmReleases from `Api::watch_flux`, one watch
//! per kind, in one list. Reconcile is an [`OpsAsk::FluxReconcile`]; a suspended resource cannot
//! be reconciled and the pane says why (the mock's `fluxSuspendedWarn`).
//!
//! Left out (listed in the report): the "N failing, M suspended" banner (no engine count,
//! `docs/interface-requests.md`), Suspend and Resume.

use super::common::{self, Cell, ListPane, Row, Tone};
use super::{DetailKey, OpsAsk, OpsFeed, OpsRequest, Out, Sub, words};
use crate::screens::pill::pill;
use crate::screens::states;
use crate::shell::ContentCtx;
use egui::Ui;
use lens_core::{FluxDetail, FluxReady, FluxRow, OperatorFamily, QueryResult, Reported};

const ICON: &str = egui_phosphor::regular::ARROWS_CLOCKWISE;

/// Draws the screen.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    if common::gate(ui, ctx, feed, (OperatorFamily::Flux, "Flux"), out) {
        return;
    }
    let theme = ctx.theme;
    let name = ctx
        .context()
        .map_or("this context", |c| c.name.as_str())
        .to_owned();
    let mut items: Vec<&FluxRow> = Vec::new();
    let mut refusals = Vec::new();
    let mut waiting = feed.flux.is_empty();
    for (kind, listing) in &feed.flux {
        match states::classify(listing.result) {
            states::Body::Connecting => waiting = true,
            states::Body::Rows { rows, .. } => items.extend(rows.iter()),
            states::Body::Forbidden(error) | states::Body::Failed(error) => {
                refusals.push(format!("{}: {}", kind.kind_name(), error.message));
            }
            states::Body::Unsupported(reason) => {
                refusals.push(format!("{}: {reason}", kind.kind_name()));
            }
        }
    }
    let started = feed.flux.iter().find_map(|(_, l)| l.started);
    let first = feed.flux.first().and_then(|(_, l)| l.result);
    ctx.list_freshness_line(ui, first, ("Flux resource", "Flux resources"), started);
    ui.add_space(12.0);
    if items.is_empty() {
        if waiting {
            return states::connecting(ui, &theme, "Flux resources", &name);
        }
        if !refusals.is_empty() {
            common::notice(
                ui,
                &theme,
                Tone::Bad,
                "Flux resources could not be listed",
                &refusals,
            );
            return;
        }
        states::empty(ui, &theme, "Flux resources", "this scope", true);
        return;
    }
    let rows: Vec<Row> = items.iter().map(|r| row(r)).collect();
    let list = ListPane {
        id: "flux",
        columns: vec![
            common::column("Name", None, false),
            common::column("Kind", Some(120.0), false),
            common::column("State", Some(120.0), false),
            common::column("Revision", Some(150.0), true),
            common::column("Source", Some(170.0), true),
            common::column("Interval", Some(80.0), false),
        ],
        rows: &rows,
        labels: ("Flux resource", "Close details"),
    };
    common::list_with_pane(
        ui,
        ctx,
        sub,
        list,
        |ui, ctx| {
            if !refusals.is_empty() {
                common::notice(
                    ui,
                    &ctx.theme,
                    Tone::Warn,
                    "Some Flux kinds could not be listed",
                    &refusals,
                );
            }
        },
        |ui, ctx, key, expanded, _tab| {
            let Some(item) = items.iter().find(|r| key_of(r) == key) else {
                return;
            };
            out.push(Out::Ops(OpsRequest::Read(detail_key(item))));
            let detail = feed
                .flux_detail
                .as_ref()
                .filter(|d| *d.key == detail_key(item))
                .and_then(|d| d.result);
            pane(ui, ctx, (item, detail), expanded, out);
        },
    );
    common::muted(
        ui,
        &theme,
        "Ready comes from each resource's Ready condition, written by the Flux controllers. \
         lens-oss shows it as reported.",
    );
}

/// The list key of a Flux resource: kind, namespace and name.
pub(super) fn key_of(row: &FluxRow) -> String {
    format!(
        "{}/{}/{}",
        row.kind.kind_name(),
        row.namespace.as_deref().unwrap_or(""),
        row.name
    )
}

fn detail_key(row: &FluxRow) -> DetailKey {
    DetailKey::Flux {
        kind: row.kind,
        namespace: row.namespace.clone().unwrap_or_default(),
        name: row.name.clone(),
        version: row.resource_version.clone(),
    }
}

fn revision(row: &FluxRow) -> String {
    common::reported(&row.revision, Clone::clone, "not reported")
}

fn source(row: &FluxRow) -> String {
    row.source_ref.as_ref().map_or_else(
        || "not set".to_owned(),
        |s| format!("{} {}", s.kind, s.name),
    )
}

fn row(r: &FluxRow) -> Row {
    let (tone, label) = words::flux_state(r);
    Row {
        key: key_of(r),
        cells: vec![
            Cell::Name(r.name.clone()),
            Cell::Text(r.kind.kind_name().to_owned()),
            Cell::Pill(tone, label),
            Cell::Text(revision(r)),
            Cell::Text(source(r)),
            Cell::Muted(r.interval.clone().unwrap_or_else(|| "not set".to_owned())),
        ],
    }
}

fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (r, detail): (&FluxRow, Option<&QueryResult<FluxDetail>>),
    expanded: bool,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let ns = r.namespace.as_deref().unwrap_or("");
    common::head(
        ui,
        ctx,
        (ICON, &format!("{} in {ns}", r.kind.kind_name()), &r.name),
        |ui| {
            let (t, l) = words::flux_state(r);
            pill(ui, &p, t, &l);
            common::muted(ui, &theme, "as reported by the Flux controllers");
        },
        |ui| {
            if r.suspended {
                ui.add_enabled_ui(false, |ui| {
                    common::button(ui, &theme, (ICON, "Reconcile now"), false);
                });
            } else if common::button(ui, &theme, (ICON, "Reconcile now"), expanded) {
                out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::FluxReconcile {
                    kind: r.kind,
                    namespace: ns.to_owned(),
                    name: r.name.clone(),
                })));
            }
        },
    );
    if r.suspended {
        common::section(ui, &theme, |ui| {
            common::notice(ui, &theme, Tone::Warn, "This resource is suspended", &[
                "Flux does not reconcile a suspended resource, so a reconcile request would do \
                 nothing. Resume it first."
                    .to_owned(),
            ]);
        });
    } else if let Some(message) = &r.message {
        let failing = matches!(r.ready, Reported::Value(FluxReady::False { .. }));
        if failing {
            common::section(ui, &theme, |ui| {
                common::notice(
                    ui,
                    &theme,
                    Tone::Bad,
                    "The last reconcile failed",
                    &[message.clone()],
                );
            });
        }
    }
    let mut facts = vec![
        ("Revision", revision(r)),
        ("Source", source(r)),
        (
            "Interval",
            r.interval.clone().unwrap_or_else(|| "not set".to_owned()),
        ),
    ];
    if let Some(t) = &r.target {
        facts.push(("Target", format!("{}: {}", t.label, t.value)));
    }
    if let Some(QueryResult::Value(snapshot)) = detail {
        let d = &snapshot.value;
        if let Some(rev) = &d.last_attempted_revision {
            facts.push(("Last attempted", rev.clone()));
        }
        if let Some(n) = d.inventory_count {
            facts.push(("Inventory", format!("{n} objects")));
        }
    }
    common::section(ui, &theme, |ui| common::facts(ui, &theme, "flux", &facts));
    match detail {
        None => common::section(ui, &theme, |ui| {
            common::muted(ui, &theme, "Reading the resource's status...");
        }),
        Some(QueryResult::Unsupported { reason }) => common::section(ui, &theme, |ui| {
            common::notice(
                ui,
                &theme,
                Tone::Warn,
                "Details are not supported here",
                &[reason.clone()],
            );
        }),
        Some(QueryResult::Error(error)) => common::section(ui, &theme, |ui| {
            common::notice(
                ui,
                &theme,
                Tone::Bad,
                "The details could not be read",
                &[error.message.clone()],
            );
        }),
        Some(QueryResult::Value(snapshot)) => conditions(ui, ctx, &snapshot.value),
    }
}

fn conditions(ui: &mut Ui, ctx: &ContentCtx<'_>, d: &FluxDetail) {
    let theme = ctx.theme;
    common::heading(ui, &theme, "Conditions");
    if d.conditions.is_empty() {
        common::section(ui, &theme, |ui| {
            common::muted(ui, &theme, "The resource reports no conditions yet.");
        });
        return;
    }
    let rows: Vec<Row> = d
        .conditions
        .iter()
        .map(|c| Row {
            key: c.kind.clone(),
            cells: vec![
                Cell::Name(c.kind.clone()),
                Cell::Text(c.status.clone()),
                Cell::Text(c.reason.clone().unwrap_or_default()),
                Cell::Muted(c.message.clone().unwrap_or_default()),
            ],
        })
        .collect();
    let columns = vec![
        common::column("Type", Some(120.0), false),
        common::column("Status", Some(70.0), false),
        common::column("Reason", Some(140.0), false),
        common::column("Message", None, false),
    ];
    common::table_fit(ui, ctx, ("flux-conditions", &columns), &rows, None);
}
