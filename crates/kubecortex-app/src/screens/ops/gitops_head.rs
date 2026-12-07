//! Wave 30: the top of the `GitOps` applications list when one tool is not installed or cannot
//! be read. The list needs neither tool on its own (`w29Items` in `design/mock/index.html` lists
//! both side by side):
//!
//! - A tool that is not installed is not a failure: its rows are simply absent, the freshness
//!   line says "Flux is not installed" (the mock's header, `dv=notinst`), and the Tool facet says
//!   "Not installed in `<context>`". Not installed means the presence read found no CRD, or every
//!   watch of the tool answered `NotServed` (the API server routes no such group: a 404).
//! - A tool that is refused or served at a version this app does not read is one compact issue
//!   line ([`super::issue_line`]), its server text behind a click.
//! - With neither tool, the Argo CD card stays.
//!
//! Also the freshness line, which names Argo CD and Flux objects apart ("8 Argo CD and 7 Flux
//! objects").

use super::OpsFeed;
use super::issue_line::ListIssue;
use crate::screens::states;
use crate::shell::ContentCtx;
use egui::Ui;
use kubecortex_core::{ArgoAppRow, OperatorFamily, OperatorPresence, QueryErrorKind, QueryResult};

/// What the list can say about one tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ToolSide {
    /// Installed, or not known yet: its watches decide.
    Installed,
    /// Not installed here: no rows and no issue.
    NotInstalled,
    /// Installed but not readable here: one issue line, no rows.
    Out(ListIssue),
}

/// The Argo CD side of the list.
pub(super) enum ArgoSide<'a> {
    /// The applications read (possibly none).
    Rows(&'a [ArgoAppRow]),
    /// Argo CD is not installed, or cannot be read, and Flux can: no Argo CD row.
    Gone(ToolSide),
}

fn presence<'a>(feed: &OpsFeed<'a>, family: OperatorFamily) -> Option<&'a OperatorPresence> {
    let Some(QueryResult::Value(snapshot)) = feed.presence else {
        return None;
    };
    snapshot
        .value
        .iter()
        .find(|s| s.family == family)
        .map(|s| &s.presence)
}

/// Whether `result` is the API server saying it routes no such resource (a 404).
fn unrouted<T>(result: Option<&QueryResult<T>>) -> bool {
    matches!(result, Some(QueryResult::Error(e)) if e.kind == QueryErrorKind::NotServed)
}

/// What presence says about `family`, with `all_unrouted` (every watch answered 404) counting
/// as not installed while presence says installed or has not answered.
fn side_of(
    feed: &OpsFeed<'_>,
    (family, name): (OperatorFamily, &str),
    all_unrouted: bool,
) -> ToolSide {
    match presence(feed, family) {
        Some(OperatorPresence::NotInstalled { .. }) => ToolSide::NotInstalled,
        Some(OperatorPresence::NotReadable { reason }) => ToolSide::Out(ListIssue::with(
            format!("{name} cannot be listed (refused)"),
            reason.clone(),
        )),
        Some(OperatorPresence::UnsupportedVersion { served, known }) => {
            ToolSide::Out(ListIssue::with(
                format!("{name} is served at a version KubeCortex AI does not read"),
                format!(
                    "Served: {}. Read by KubeCortex AI: {}.",
                    served.join(", "),
                    known.join(", ")
                ),
            ))
        }
        Some(OperatorPresence::Installed { .. }) | None if all_unrouted => ToolSide::NotInstalled,
        Some(OperatorPresence::Installed { .. }) | None => ToolSide::Installed,
    }
}

/// The Flux side: not installed when presence says so or every Flux watch answered 404.
pub(super) fn flux_side(feed: &OpsFeed<'_>) -> ToolSide {
    let all_unrouted = !feed.flux.is_empty() && feed.flux.iter().all(|(_, l)| unrouted(l.result));
    side_of(feed, (OperatorFamily::Flux, "Flux"), all_unrouted)
}

/// The Argo CD side before its rows: not installed when presence says so or its watch answered
/// 404.
pub(super) fn argo_side(feed: &OpsFeed<'_>) -> ToolSide {
    let all_unrouted = feed.argo.as_ref().is_some_and(|l| unrouted(l.result));
    side_of(feed, (OperatorFamily::ArgoCd, "Argo CD"), all_unrouted)
}

/// The Argo CD side from the applications' watch, once it is known installed: the rows, or (with
/// Flux readable) an issue for a list that could not be read. `None` while it loads or when it
/// failed without Flux: the caller draws the full state then.
pub(super) fn argo_from_watch(
    result: Option<&QueryResult<Vec<ArgoAppRow>>>,
    flux: bool,
) -> Option<ArgoSide<'_>> {
    let out = |short: &str, detail: &str| {
        Some(ArgoSide::Gone(ToolSide::Out(ListIssue::with(
            short, detail,
        ))))
    };
    match states::classify(result) {
        states::Body::Rows { rows, .. } => Some(ArgoSide::Rows(rows)),
        states::Body::Forbidden(e) if flux => out(
            "Argo CD applications could not be read (refused)",
            &e.message,
        ),
        states::Body::Failed(e) if flux => {
            out("Argo CD applications could not be read", &e.message)
        }
        states::Body::Unsupported(reason) if flux => {
            out("Argo CD applications are not read here", reason)
        }
        states::Body::Connecting
        | states::Body::Forbidden(_)
        | states::Body::Failed(_)
        | states::Body::Unsupported(_) => None,
    }
}

/// The freshness line: the Argo CD and Flux objects read, counted apart (rule C5: the counts are
/// the rows the reads returned), and a tool that is not installed or cannot be listed named after
/// them (the mock's header: "8 Argo CD objects; Flux is not installed"). Its freshness is the
/// Argo CD watch's, or the first Flux watch's when Argo CD is not read.
pub(super) fn freshness(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (argo, flux): (Option<usize>, Option<usize>),
    (argo_side, flux_side): (&ToolSide, &ToolSide),
) {
    let mut what = match (argo, flux) {
        (Some(a), Some(f)) => format!("{a} Argo CD and {f} Flux objects"),
        (Some(a), None) => format!("{a} Argo CD objects"),
        (None, Some(f)) => format!("{f} Flux objects"),
        (None, None) => "GitOps objects".to_owned(),
    };
    for (name, side) in [("Argo CD", argo_side), ("Flux", flux_side)] {
        match side {
            ToolSide::NotInstalled => {
                what.push_str("; ");
                what.push_str(name);
                what.push_str(" is not installed");
            }
            ToolSide::Out(_) => {
                what.push_str("; ");
                what.push_str(name);
                what.push_str(" cannot be listed");
            }
            ToolSide::Installed => {}
        }
    }
    let argo_out = !matches!(argo_side, ToolSide::Installed);
    let argo_listing = feed.argo.as_ref();
    let flux_listing = feed.flux.first().map(|(_, l)| l);
    if argo_out && let Some(listing) = flux_listing {
        ctx.counted_freshness_line(ui, listing.result, (&what, "objects"), listing.started);
        return;
    }
    ctx.counted_freshness_line(
        ui,
        argo_listing.and_then(|l| l.result),
        (&what, "objects"),
        argo_listing.and_then(|l| l.started),
    );
}
