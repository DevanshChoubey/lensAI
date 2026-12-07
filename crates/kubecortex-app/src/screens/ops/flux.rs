//! Flux resources (`SCREENS.flux`, `fluxBody` and `PANE_DETAIL.flux` in
//! `design/mock/index.html`): `Kustomizations` and `HelmReleases` from `Api::watch_flux`, one watch
//! per kind, in one list. Reconcile is an [`OpsAsk::FluxReconcile`]; a suspended resource cannot
//! be reconciled and the pane says why (the mock's `fluxSuspendedWarn`).
//!
//! Left out (listed in the report): the "N failing, M suspended" banner (no engine count,
//! `docs/interface-requests.md`), Suspend and Resume.

use super::a11;
use super::common::{self, Cell, ListPane, Row, Tone};
use super::issue_line::{self, ListIssue};
use super::{DetailKey, OpsAsk, OpsFeed, OpsRequest, Out, Sub, more, words};
use crate::screens::pill::pill;
use crate::screens::states;
use crate::shell::{ContentCtx, FilterSpec, matches_any};
use egui::Ui;
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    FluxDetail, FluxReady, FluxRow, FluxSourceRef, OperatorFamily, QueryErrorKind, QueryResult,
    Reported, RevisionChain, revision_chain,
};
use std::time::SystemTime;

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
    let (items, refusals, waiting) = merged(feed);
    // Every kind answered 404: Flux is not installed (no warning, the mock's `dv=notinst`).
    let unrouted = !feed.flux.is_empty()
        && feed.flux.iter().all(|(_, l)| {
            matches!(l.result, Some(QueryResult::Error(e)) if e.kind == QueryErrorKind::NotServed)
        });
    if unrouted && items.is_empty() {
        common::muted(ui, &theme, &format!("Flux is not installed in {name}."));
        return;
    }
    let started = feed.flux.iter().find_map(|(_, l)| l.started);
    freshness(ui, ctx, feed, (items.len(), waiting), started);
    ui.add_space(12.0);
    if items.is_empty() {
        if waiting {
            return states::loading(ui, &theme, ("Flux resources", &name), &columns(), started);
        }
        if !refusals.is_empty() {
            issue_line::lines_inline(ui, ctx, "flux-refusals", &refusals);
            return;
        }
        states::empty(ui, &theme, "Flux resources", "this scope", true);
        return;
    }
    let shown = filter_field(ui, ctx, sub, &items);
    let all: Vec<Row> = items.iter().map(|r| row(r)).collect();
    let rows: Vec<Row> = shown.iter().map(|r| row(r)).collect();
    let list = ListPane {
        id: "flux",
        columns: columns(),
        rows: &rows,
        labels: ("Flux resource", "Close details"),
    };
    common::filtered_list_with_pane(
        ui,
        ctx,
        sub,
        (&list, &all),
        |ui, ctx| {
            issue_line::lines_inline(ui, ctx, "flux-refusals", &refusals);
            if shown.is_empty() {
                common::no_match(ui, ctx, ("Flux resource", "Flux resources"), items.len());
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
            pane(ui, ctx, (item, detail), expanded, feed, out);
        },
    );
    common::muted(
        ui,
        &theme,
        "Ready comes from each resource's Ready condition, written by the Flux controllers. \
         KubeCortex AI shows it as reported.",
    );
}

/// One line for every kind: the first one read in part, when there is one, with the rows of all.
fn freshness(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (rows, waiting): (usize, bool),
    started: Option<SystemTime>,
) {
    let partly = |r: &&QueryResult<Vec<FluxRow>>| states::is_partial(Some(r));
    let mut results = feed.flux.iter().filter_map(|(_, l)| l.result);
    let first = results
        .find(partly)
        .or_else(|| feed.flux.first().and_then(|(_, l)| l.result));
    // The oldest rows kept for a refresh: the line says when the list was last read in full.
    ctx.set_reading_again(feed.flux.iter().filter_map(|(_, l)| l.reading_again).min());
    let what = match rows {
        _ if waiting || first.is_none() => "Flux resources".to_owned(),
        1 => "1 Flux resource".to_owned(),
        n => format!("{n} Flux resources"),
    };
    ctx.counted_freshness_line(ui, first, (&what, "Flux resources"), started);
}

/// The list's columns: the mock's, with Namespace after Kind (hidden first when narrow).
fn columns() -> Vec<crate::screens::table::Column> {
    vec![
        common::column("Name", None, false),
        common::column("Kind", Some(120.0), false),
        common::column("Namespace", Some(120.0), true),
        common::column("State", Some(120.0), false),
        common::column("Revision", Some(150.0), true),
        common::column("Source", Some(170.0), true),
        common::column("Interval", Some(80.0), false),
    ]
}

/// Draws the header filter and returns the rows it lets through. ↓ or Enter in the field moves
/// to the first of them.
fn filter_field<'a>(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    items: &[&'a FluxRow],
) -> Vec<&'a FluxRow> {
    let filter = ctx.filter().to_owned();
    let by_namespace = ctx.view.scope.spans_namespaces();
    let shown: Vec<&FluxRow> = items
        .iter()
        .copied()
        .filter(|r| matches(r, &filter, by_namespace))
        .collect();
    let spec = FilterSpec {
        noun: "Flux resources",
        shown: shown.len(),
        total: items.len(),
        by_namespace,
        hint: Some(if by_namespace {
            "Filter by name, kind or namespace"
        } else {
            "Filter by name or kind"
        }),
        to_rows: true,
    };
    if ctx.filter_field(ui, &spec) {
        sub.keys.step += 1;
    }
    shown
}

/// Whether the header filter lets `row` through: its name, its kind, and its namespace while the
/// list spans namespaces (the mock's `lfAny(x.n, x.k, x.ns)`, with the Wave 14 namespace rule).
pub(super) fn matches(row: &FluxRow, filter: &str, by_namespace: bool) -> bool {
    let namespace = row.namespace.as_deref().filter(|_| by_namespace);
    let fields = [
        Some(row.name.as_str()),
        Some(row.kind.kind_name()),
        namespace,
    ];
    matches_any(filter, fields.into_iter().flatten())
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

pub(super) fn detail_key(row: &FluxRow) -> DetailKey {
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
            Cell::Text(r.namespace.clone().unwrap_or_default()),
            Cell::Pill(tone, label),
            Cell::Text(revision(r)),
            Cell::Text(source(r)),
            Cell::Muted(r.interval.clone().unwrap_or_else(|| "not set".to_owned())),
        ],
    }
}

pub(super) fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (r, detail): (&FluxRow, Option<&QueryResult<FluxDetail>>),
    expanded: bool,
    feed: &OpsFeed<'_>,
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
            let action = a11::Action {
                kind: ChangeKind::FluxReconcile,
                target: (Some(ns), r.kind.kind_name(), &r.name),
                button: (ICON, "Reconcile now"),
                primary: expanded,
            };
            if r.suspended {
                ui.add_enabled_ui(false, |ui| common::button(ui, &theme, action.button, false));
            } else if a11::action(ui, ctx, feed, &action) {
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
                    std::slice::from_ref(message),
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
    if let Some(d) = common::detail_value(ui, &theme, detail, "resource") {
        chain(ui, ctx, feed, d);
        conditions(ui, ctx, d);
    }
    let what = (r.kind.group(), r.kind.kind_name());
    let named = (r.namespace.as_deref(), r.name.as_str());
    more::custom(ui, ctx, feed, what, named, more::CONDITIONS);
}

/// Wave 29: the revision chain of a Flux object (mock `w29Chain`): what its source fetched, what
/// the object applied and how many objects it manages. The source is read from the sources the
/// Delivery reads; when it is not among them, the fetch says so.
fn chain(ui: &mut Ui, ctx: &ContentCtx<'_>, feed: &OpsFeed<'_>, d: &FluxDetail) {
    let theme = ctx.theme;
    let source = source_row(feed, d.row.source_ref.as_ref(), d.row.namespace.as_deref());
    let chain = revision_chain(d, source);
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "Revision chain");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            step(ui, ctx, "Fetched", &fetched(&chain));
            arrow(ui, ctx);
            step(ui, ctx, "Applied", &applied(&chain));
            arrow(ui, ctx);
            let objects = chain
                .objects
                .map_or_else(|| "not read".to_owned(), |n| format!("{n} objects"));
            step(ui, ctx, "Manages", &objects);
        });
        if let Some(attempted) = &chain.attempted {
            common::muted(
                ui,
                &theme,
                &format!(
                    "The last attempt, {attempted}, did not apply; the applied revision is kept."
                ),
            );
        }
    });
}

/// The source row the reference names, from the Flux sources the Delivery reads.
fn source_row<'f>(
    feed: &OpsFeed<'f>,
    reference: Option<&FluxSourceRef>,
    namespace: Option<&str>,
) -> Option<&'f FluxRow> {
    let reference = reference?;
    let namespace = reference.namespace.as_deref().or(namespace);
    feed.flux_sources
        .iter()
        .filter_map(|(_, listing)| listing.result)
        .find_map(|result| match result {
            QueryResult::Value(snapshot) => snapshot.value.iter().find(|row| {
                row.kind.kind_name() == reference.kind
                    && row.name == reference.name
                    && row.namespace.as_deref() == namespace
            }),
            QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
        })
}

/// The fetch step in words: the source, the revision it fetched, and whether the fetch fails.
fn fetched(chain: &RevisionChain) -> String {
    match &chain.fetched {
        None => "source not read".to_owned(),
        Some((label, revision)) => {
            let rev = match revision {
                Reported::Value(rev) => rev.clone(),
                Reported::Unsupported { reason } => format!("Unsupported: {reason}"),
                Reported::Absent => "not reported".to_owned(),
            };
            if chain.fetch_failing {
                format!("{label} at {rev}, fetch failing")
            } else {
                format!("{label} at {rev}")
            }
        }
    }
}

/// The apply step in words.
fn applied(chain: &RevisionChain) -> String {
    match &chain.applied {
        Reported::Value(rev) => rev.clone(),
        Reported::Unsupported { reason } => format!("Unsupported: {reason}"),
        Reported::Absent => "not reported".to_owned(),
    }
}

fn step(ui: &mut Ui, ctx: &ContentCtx<'_>, label: &str, value: &str) {
    ui.vertical(|ui| {
        common::muted(ui, &ctx.theme, label);
        common::line(ui, &ctx.theme, value);
    });
}

fn arrow(ui: &mut Ui, ctx: &ContentCtx<'_>) {
    common::muted(ui, &ctx.theme, egui_phosphor::regular::ARROW_RIGHT);
}

fn conditions(ui: &mut Ui, ctx: &ContentCtx<'_>, d: &FluxDetail) {
    let theme = ctx.theme;
    if d.conditions.is_empty() {
        common::section(ui, &theme, |ui| {
            common::heading(ui, &theme, "Conditions");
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
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "Conditions");
        common::table_fit(ui, ctx, ("flux-conditions", &columns), &rows, None);
    });
}

/// The rows of every Flux kind in one list, the kinds that could not be listed, and whether any
/// kind is still being read.
pub(super) fn merged<'a>(feed: &OpsFeed<'a>) -> (Vec<&'a FluxRow>, Vec<ListIssue>, bool) {
    let mut items: Vec<&FluxRow> = Vec::new();
    let mut refusals = Vec::new();
    let mut waiting = feed.flux.is_empty();
    for (kind, listing) in &feed.flux {
        match states::classify(listing.result) {
            states::Body::Connecting => waiting = true,
            states::Body::Rows { rows, missing, .. } => {
                items.extend(rows.iter());
                let missing = missing.and_then(kubecortex_core::ResultScope::missing);
                let of = |what| {
                    ListIssue::with(
                        format!("Flux {}s were read only in part", kind.kind_name()),
                        format!("Not read: {what}"),
                    )
                };
                refusals.extend(missing.unwrap_or_default().into_iter().map(of));
            }
            // A 404: the kind is not served, so Flux is not installed; not a failure.
            states::Body::Failed(error) if error.kind == QueryErrorKind::NotServed => {}
            states::Body::Forbidden(error) => refusals.push(ListIssue::with(
                format!("Flux {}s could not be read (refused)", kind.kind_name()),
                error.message.clone(),
            )),
            states::Body::Failed(error) => refusals.push(ListIssue::with(
                format!("Flux {}s could not be read", kind.kind_name()),
                error.message.clone(),
            )),
            states::Body::Unsupported(reason) => refusals.push(ListIssue::with(
                format!("Flux {}s are not read here", kind.kind_name()),
                reason,
            )),
        }
    }
    (items, refusals, waiting)
}

#[cfg(test)]
mod tests {
    //! provenance: derived from `design/mock/NOTES.md` at 15fb0ad, "List filter on Argo CD, Flux,
    //! Secrets and Helm (Wave 15)": Flux matches name, kind and namespace; in the app the list
    //! follows the namespace scope, and the Wave 14 rule holds (the namespace is matched only while
    //! the list spans more than one namespace). The row is fictional.
    use super::matches;
    use kubecortex_core::{FluxResourceKind, FluxRow, Reported};

    fn row() -> FluxRow {
        FluxRow {
            kind: FluxResourceKind::HelmRelease,
            namespace: Some("platform".to_owned()),
            name: "ingress".to_owned(),
            resource_version: "1".to_owned(),
            ready: Reported::Absent,
            message: Some("install retries exhausted".to_owned()),
            suspended: false,
            revision: Reported::Absent,
            source_ref: None,
            target: None,
            interval: None,
            created: None,
            ready_since: None,
            url: None,
            destination: None,
        }
    }

    #[test]
    fn name_and_kind_match_in_any_scope() {
        for by_namespace in [true, false] {
            assert!(matches(&row(), "INGR", by_namespace));
            assert!(matches(&row(), "helmrelease", by_namespace));
        }
    }

    #[test]
    fn the_namespace_matches_only_while_the_list_spans_namespaces() {
        assert!(matches(&row(), "platform", true));
        assert!(!matches(&row(), "platform", false));
    }

    #[test]
    fn what_the_row_does_not_show_never_matches() {
        assert!(!matches(&row(), "retries", true));
    }
}
