//! Secret sync (`SCREENS.esync`, `esTrace` and `PANE_DETAIL.externalsecret` in
//! `design/mock/index.html`), all from `Api::esync`'s [`EsyncState`]: not installed, not readable
//! and an unknown version are drawn as themselves; installed shows what needs attention, the
//! `ExternalSecrets`, and a pane with the engine's trace (`EsyncView::trace`), each link with the
//! field it came from or why it is not established. Force refresh is an [`OpsAsk::ForceRefresh`]
//! that the app prepares through `Api::force_sync_of`.
//!
//! The header filter (Wave 17) narrows the stores table and the `ExternalSecrets`, each on its
//! own; Needs attention stays whole. The namespace is matched only while the scope is every
//! namespace (Wave 14 rule), as this read follows the scope.
//!
//! Left out (listed in the report): New from template and Edit, the `ClusterExternalSecrets`
//! list, a store's pane (the trace shows the store), and the "17 more" folding (every row is
//! listed).

use super::a11;
use super::common::{self, Cell, ListPane, Row, Tone};
use super::filter::{self, Field};
use super::{OpsAsk, OpsFeed, OpsRequest, Out, Sub, more, words};
use crate::screens::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use kubecortex_api::ChangeKind;
use kubecortex_core::esync::{
    Attention, EsRow, EsyncState, EsyncView, KeyNames, Link, Listed, Ownership, ProviderName,
    SecretExists, SecretNode, Severity, StoreRef, StoreRow, Trace, Why,
};
use kubecortex_core::{OperatorFamily, QueryResult, ToolRead};
use std::fmt::Write as _;

/// The `ExternalSecrets` list's columns.
fn columns() -> Vec<crate::screens::table::Column> {
    vec![
        common::column("ExternalSecret", None, false),
        common::column("Store", Some(160.0), true),
        common::column("Refresh", Some(80.0), true),
        common::column("Last refresh", Some(110.0), false),
        common::column("State", Some(150.0), false),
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
    let Some(view) = read_view(ui, ctx, feed, out) else {
        return;
    };
    let empty = Vec::new();
    let (secrets, unavailable) = match &view.external_secrets {
        Listed::Items(items) => (items, None),
        Listed::Unavailable { reason } => (&empty, Some(reason.as_str())),
    };
    let (stores, refusals) = stores_of(view);
    let by_namespace = ctx.view.scope.spans_namespaces();
    let filter = ctx.filter().to_owned();
    let shown: Vec<&EsRow> = secrets
        .iter()
        .filter(|r| filter::external_secret(r, &filter, by_namespace))
        .collect();
    let shown_stores: Vec<&StoreRow> = stores
        .iter()
        .copied()
        .filter(|s| filter::store(s, &filter, by_namespace))
        .collect();
    let total = secrets.len() + stores.len();
    let count = shown.len() + shown_stores.len();
    let field = Field {
        noun: "Secret sync objects",
        hint: if by_namespace {
            "Filter by name, namespace, store or Secret"
        } else {
            "Filter by name, store or Secret"
        },
        by_namespace,
    };
    filter::field(ui, ctx, sub, &field, (count, total));
    let all: Vec<Row> = secrets.iter().map(|r| es_row(r, ctx)).collect();
    let rows: Vec<Row> = shown.iter().map(|r| es_row(r, ctx)).collect();
    let list = ListPane {
        id: "esync-list",
        columns: columns(),
        rows: &rows,
        labels: ("ExternalSecret", "Close details"),
    };
    let mut asks = Vec::new();
    common::filtered_list_with_pane(
        ui,
        ctx,
        sub,
        (&list, &all),
        |ui, ctx| {
            above(ui, ctx, view, unavailable);
            if total > 0 && count == 0 {
                let nouns = ("ExternalSecret or store", "ExternalSecrets or stores");
                common::no_match(ui, ctx, nouns, total);
                return;
            }
            stores_table(ui, ctx, (&shown_stores, stores.len()), &refusals);
            common::heading(ui, &ctx.theme, "ExternalSecrets");
            if rows.is_empty() && !all.is_empty() {
                filter::none_line(ui, ctx, "ExternalSecrets");
            }
        },
        |ui, ctx, key, _expanded, _tab| {
            if let Some(r) = secrets.iter().find(|r| es_key(r) == key) {
                pane(ui, ctx, (view, r), feed, &mut asks);
            }
        },
    );
    out.extend(asks);
}

/// The freshness line and snapshot bar, then the view when the tool was read; otherwise the
/// state that says why not, and `None`.
fn read_view<'f>(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    feed: &'f OpsFeed<'_>,
    out: &mut Vec<Out>,
) -> Option<&'f EsyncView> {
    let theme = ctx.theme;
    let snap = feed.esync.as_ref();
    let result = snap.and_then(|s| s.result);
    ctx.set_reading_again(snap.and_then(|s| s.reading_again));
    ctx.freshness_line(ui, result, "External Secrets", snap.and_then(|s| s.started));
    ui.add_space(6.0);
    common::snapshot_bar(ui, &theme, "External Secrets");
    let name = ctx
        .context()
        .map_or("this context", |c| c.name.as_str())
        .to_owned();
    let state = match result {
        None => {
            crate::screens::states::loading(
                ui,
                &theme,
                ("External Secrets", &name),
                &columns(),
                snap.and_then(|s| s.started),
            );
            return None;
        }
        Some(QueryResult::Unsupported { reason }) => {
            crate::screens::states::unsupported(ui, &theme, "External Secrets", reason);
            return None;
        }
        Some(QueryResult::Error(error)) => {
            crate::screens::states::failed(ui, &theme, "External Secrets", &name, error);
            return None;
        }
        Some(QueryResult::Value(snapshot)) => &snapshot.value,
    };
    let read = match state {
        EsyncState::Installed(view) => ToolRead::Read(view.as_ref()),
        EsyncState::NotInstalled { crd } => ToolRead::NotInstalled { crd: crd.clone() },
        EsyncState::NotReadable { reason } => ToolRead::NotReadable {
            reason: reason.clone(),
        },
        EsyncState::UnsupportedVersion { served, known } => ToolRead::UnsupportedVersion {
            served: served.clone(),
            known: known.clone(),
        },
    };
    common::tool_read(ui, &theme, &read, "External Secrets", out).copied()
}

fn es_key(r: &EsRow) -> String {
    format!("{}/{}", r.namespace, r.name)
}

fn store(s: &StoreRef) -> String {
    match s {
        StoreRef::Store { name, .. } => name.clone(),
        StoreRef::Unsupported { reason } => words::unsupported(reason),
    }
}

fn state(r: &EsRow) -> (PillTone, String) {
    // Ready but past its interval reads as the engine's Stale (the mock's state column).
    let stale = matches!(r.ready, kubecortex_core::esync::Ready::Ready { .. })
        && matches!(
            r.refresh,
            kubecortex_core::esync::RefreshState::Stale { .. }
        );
    if stale {
        words::refresh(&r.refresh)
    } else {
        words::ready(&r.ready)
    }
}

fn es_row(r: &EsRow, ctx: &ContentCtx<'_>) -> Row {
    let (tone, label) = state(r);
    Row {
        key: es_key(r),
        cells: vec![
            filter::name_sub(
                &r.name,
                format!("{}, target Secret {}", r.namespace, r.target.name),
            ),
            Cell::Text(store(&r.store)),
            Cell::Text(
                r.refresh_interval
                    .clone()
                    .unwrap_or_else(|| "not set".to_owned()),
            ),
            Cell::Muted(common::ago(r.last_refresh, ctx.view.now, "never")),
            Cell::Pill(tone, label),
        ],
    }
}

fn attention_row(a: &Attention) -> Row {
    let (tone, word) = match a.severity {
        Severity::Failing => (PillTone::Bad, "Failing"),
        Severity::Unverified => (PillTone::Warn, "Unverified"),
        Severity::Stale => (PillTone::Warn, "Stale"),
    };
    let why = match &a.why {
        Why::NotReady { ready, users } => {
            let mut text = format!("Not ready: {}", words::ready(ready).1);
            if *users > 0 {
                let _ = write!(text, ". {users} ExternalSecrets use it");
            }
            text
        }
        Why::Stale { age, interval } => format!(
            "Stale: last refreshed {} ago, refresh interval {}",
            kubecortex_core::human_age(*age),
            kubecortex_core::human_age(*interval)
        ),
    };
    Row {
        key: format!(
            "{}/{}/{}",
            a.kind.kind_name(),
            a.namespace.as_deref().unwrap_or(""),
            a.name
        ),
        cells: vec![
            Cell::Pill(tone, word.to_owned()),
            Cell::Name(format!("{} {}", a.kind.kind_name(), a.name)),
            Cell::Text(why),
        ],
    }
}

fn above(ui: &mut Ui, ctx: &mut ContentCtx<'_>, view: &EsyncView, unavailable: Option<&str>) {
    let theme = ctx.theme;
    common::muted(
        ui,
        &theme,
        &format!(
            "Read through external-secrets.io/{} (served: {}). {}.",
            view.version.name(),
            view.served_versions.join(", "),
            view.push_secrets
        ),
    );
    ui.add_space(8.0);
    common::panel(ui, &theme, ("", "Needs attention"), None, |ui| {
        if view.attention.is_empty() {
            common::muted(
                ui,
                &theme,
                "Nothing External Secrets reports needs attention.",
            );
            return;
        }
        let rows: Vec<Row> = view.attention.iter().map(attention_row).collect();
        let columns = vec![
            common::column("State", Some(100.0), false),
            common::column("Object", Some(280.0), false),
            common::column("Why", None, false),
        ];
        common::table_fit(ui, ctx, ("esync-attention", &columns), &rows, None);
    });
    ui.add_space(12.0);
    if let Some(reason) = unavailable {
        common::notice(
            ui,
            &theme,
            Tone::Bad,
            "ExternalSecrets cannot be listed",
            &[format!("{reason}. This is a refusal, not an empty list.")],
        );
    }
}

/// Every store, `SecretStores` then `ClusterSecretStores` (each sorted by the engine), and the
/// kinds that could not be listed.
fn stores_of(view: &EsyncView) -> (Vec<&StoreRow>, Vec<String>) {
    let mut rows = Vec::new();
    let mut refusals = Vec::new();
    for (list, kind) in [
        (&view.stores, "SecretStores"),
        (&view.cluster_stores, "ClusterSecretStores"),
    ] {
        match list {
            Listed::Items(items) => rows.extend(items.iter()),
            Listed::Unavailable { reason } => refusals.push(format!("{kind}: {reason}")),
        }
    }
    (rows, refusals)
}

/// The stores the filter lets through (the mock's Stores table; here over the `ExternalSecrets`,
/// as the list fills the space left). A store opens no pane: the trace shows it.
fn stores_table(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (shown, total): (&[&StoreRow], usize),
    refusals: &[String],
) {
    let theme = ctx.theme;
    if !refusals.is_empty() {
        common::notice(
            ui,
            &theme,
            Tone::Bad,
            "Some stores cannot be listed",
            refusals,
        );
        ui.add_space(8.0);
    }
    let rows: Vec<Row> = shown.iter().map(|s| store_row(s)).collect();
    let columns = vec![
        common::column("Store", None, false),
        common::column("Kind", Some(160.0), false),
        common::column("Provider", Some(120.0), false),
        common::column("State", Some(200.0), false),
    ];
    filter::sub_table(
        ui,
        ctx,
        ("Stores", "stores"),
        ("esync-stores", &columns),
        (&rows, total),
    );
}

fn store_row(s: &StoreRow) -> Row {
    let (tone, label) = words::ready(&s.ready);
    let provider = match &s.provider {
        ProviderName::Named(name) => name.clone(),
        ProviderName::Unsupported { reason } => words::unsupported(reason),
    };
    Row {
        key: format!(
            "{}/{}/{}",
            s.kind.kind_name(),
            s.namespace.as_deref().unwrap_or(""),
            s.name
        ),
        cells: vec![
            filter::name_sub(&s.name, filter::store_place(s).to_owned()),
            Cell::Text(s.kind.kind_name().to_owned()),
            Cell::Text(provider),
            Cell::Pill(tone, label),
        ],
    }
}

fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (view, es): (&EsyncView, &EsRow),
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let crumb = format!("ExternalSecret in {}", es.namespace);
    common::head(
        ui,
        ctx,
        (egui_phosphor::regular::KEY, &crumb, &es.name),
        |ui| {
            let (t, l) = state(es);
            pill(ui, &p, t, &l);
            let every = es
                .refresh_interval
                .clone()
                .unwrap_or_else(|| "not set".to_owned());
            let last = common::ago(es.last_refresh, ctx.view.now, "never");
            ui.label(RichText::new(format!("refresh {every}, last {last}")).color(p.ink_3));
        },
        |ui| {
            let icon = egui_phosphor::regular::ARROWS_CLOCKWISE;
            let action = a11::Action {
                kind: ChangeKind::ExternalSecretForceSync,
                target: (Some(&es.namespace), "ExternalSecret", &es.name),
                button: (icon, "Force refresh"),
                primary: true,
            };
            if a11::action(ui, ctx, feed, &action) {
                out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::ForceRefresh {
                    namespace: es.namespace.clone(),
                    name: es.name.clone(),
                })));
            }
        },
    );
    trace_view(ui, ctx, view, es);
    let what = (OperatorFamily::ExternalSecrets.group(), "ExternalSecret");
    more::custom(ui, ctx, feed, what, (Some(&es.namespace), &es.name), &[]);
}

/// The engine's trace of `es`: store, `ExternalSecret`, Secret, pods, each link with its field.
fn trace_view(ui: &mut Ui, ctx: &ContentCtx<'_>, view: &EsyncView, es: &EsRow) {
    let theme = ctx.theme;
    let Some(trace) = view.trace(&es.namespace, &es.name) else {
        common::section(ui, &theme, |ui| {
            common::heading(ui, &theme, "Trace");
            common::muted(ui, &theme, "This ExternalSecret is no longer in the view.");
        });
        return;
    };
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "Trace");
        // The links between the cards bring their own gaps.
        ui.spacing_mut().item_spacing.y = 0.0;
        trace_chain(ui, ctx, &trace, es);
        ui.add_space(8.0);
        common::muted(ui, &theme, &trace.other_users);
    });
}

/// The cards of a trace, each with the link to the next.
fn trace_chain(ui: &mut Ui, ctx: &ContentCtx<'_>, trace: &Trace, es: &EsRow) {
    match &trace.store {
        Link::Established { node, source } => {
            let provider = match &node.provider {
                ProviderName::Named(n) => format!("Provider {n}"),
                ProviderName::Unsupported { reason } => words::unsupported(reason),
            };
            let (t, l) = words::ready(&node.ready);
            trace_node(
                ui,
                ctx,
                (node.kind.kind_name(), &node.name),
                (t, &l),
                &provider,
            );
            trace_link(ui, ctx, Ok(source));
        }
        Link::NotEstablished { reason } => trace_link(ui, ctx, Err(reason)),
    }
    let (t, l) = words::ready(&es.ready);
    let es_line = format!(
        "Refresh every {}; last refreshed {} (status.refreshTime). Writes Secret {} ({}).",
        es.refresh_interval.as_deref().unwrap_or("not set"),
        common::ago(es.last_refresh, ctx.view.now, "never"),
        es.target.name,
        es.target.source.field()
    );
    trace_node(ui, ctx, ("ExternalSecret", &es.name), (t, &l), &es_line);
    match &trace.secret {
        Link::Established { node, source } => {
            trace_link(ui, ctx, Ok(source));
            let keys = match &node.keys {
                KeyNames::Known(k) => {
                    format!("Keys: {} (names only; values are never read)", k.join(", "))
                }
                KeyNames::Unsupported { reason } => words::unsupported(reason),
            };
            let (tone, word) = secret_state(node, &es.name);
            trace_node(ui, ctx, ("Secret", &node.name), (tone, &word), &keys);
        }
        Link::NotEstablished { reason } => trace_link(ui, ctx, Err(reason)),
    }
    match &trace.pods {
        Link::Established { node, source } => {
            trace_link(ui, ctx, Ok(source));
            let lines: Vec<String> = node
                .iter()
                .map(|u| {
                    let fields: Vec<&str> = u.uses.iter().map(|s| s.field.as_str()).collect();
                    format!("{} ({})", u.pod, fields.join(", "))
                })
                .collect();
            let body = if lines.is_empty() {
                "No pod uses it now.".to_owned()
            } else {
                lines.join("\n")
            };
            let count = format!("{} pods", node.len());
            trace_node(ui, ctx, ("Pods", &count), (PillTone::Idle, &count), &body);
        }
        Link::NotEstablished { reason } => trace_link(ui, ctx, Err(reason)),
    }
}

fn trace_node(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (kind, name): (&str, &str),
    (tone, word): (PillTone, &str),
    body: &str,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    egui::Frame::new()
        .fill(p.sheet_2)
        .stroke(egui::Stroke::new(1.0, p.line))
        .corner_radius(egui::CornerRadius::same(theme.radii.m))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(kind).size(12.0).color(p.ink_3));
                pill(ui, &p, tone, word);
            });
            ui.label(
                RichText::new(name)
                    .font(crate::theme::semibold_font(13.0))
                    .color(p.ink),
            );
            ui.add(egui::Label::new(RichText::new(body).color(p.ink_2)).wrap());
        });
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn trace_link(ui: &mut Ui, ctx: &ContentCtx<'_>, link: Result<&String, &String>) {
    let p = ctx.theme.palette;
    let (color, text) = match link {
        Ok(source) => (p.line_2, format!("Linked by {source}")),
        Err(reason) => (p.bad, format!("Not established: {reason}")),
    };
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 18,
            right: 0,
            top: 4,
            bottom: 4,
        })
        .show(ui, |ui| {
            let top = ui.cursor().min;
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(p.ink_2)).wrap());
            let bottom = ui.min_rect().bottom();
            ui.painter()
                .vline(top.x - 10.0, top.y..=bottom, egui::Stroke::new(2.0, color));
        });
}

/// Whether the Secret exists and who owns it, in words.
fn secret_state(node: &SecretNode, es: &str) -> (PillTone, String) {
    match &node.exists {
        SecretExists::Yes => match &node.ownership {
            Ownership::ThisExternalSecret => (PillTone::Ok, format!("synced by {es}")),
            Ownership::Other { owners } => {
                (PillTone::Warn, format!("owned by {}", owners.join(", ")))
            }
            Ownership::Unowned => (PillTone::Idle, "no owner reference".to_owned()),
            Ownership::Unknown => (PillTone::Idle, "owner unknown".to_owned()),
        },
        SecretExists::No => (PillTone::Bad, "does not exist".to_owned()),
        SecretExists::Unknown { reason } => (PillTone::Idle, format!("Unknown: {reason}")),
    }
}
