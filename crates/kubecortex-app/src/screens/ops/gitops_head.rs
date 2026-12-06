//! Wave 30: the top of the `GitOps` applications list when one tool cannot be read. The list
//! needs neither tool on its own (`w29Items` in `design/mock/index.html` lists both side by
//! side): with Flux installed, an Argo CD that is not installed, refused or unreadable is one line
//! above the Flux rows, never a blank screen; with neither tool, the Argo CD card stays. Also the
//! freshness line, which names Argo CD and Flux objects apart (the mock's header: "8 Argo CD and
//! 7 Flux objects").

use super::OpsFeed;
use crate::screens::states;
use crate::shell::ContentCtx;
use egui::Ui;
use kubecortex_core::{ArgoAppRow, OperatorFamily, OperatorPresence, QueryResult};

/// The Argo CD side of the list.
pub(super) enum ArgoSide<'a> {
    /// The applications read (possibly none).
    Rows(&'a [ArgoAppRow]),
    /// Argo CD cannot be read here and Flux can: the line that says why. No Argo CD row.
    Line(String),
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

/// Whether the presence read says Flux is installed and listable.
pub(super) fn flux_installed(feed: &OpsFeed<'_>) -> bool {
    match presence(feed, OperatorFamily::Flux) {
        Some(OperatorPresence::Installed { .. }) => true,
        Some(
            OperatorPresence::NotInstalled { .. }
            | OperatorPresence::NotReadable { .. }
            | OperatorPresence::UnsupportedVersion { .. },
        )
        | None => false,
    }
}

/// The Argo CD line from the presence read, when Argo CD is not installed, refused or served at
/// a version this app does not read. `None` when it is installed or presence is not read yet.
pub(super) fn argo_presence_line(feed: &OpsFeed<'_>) -> Option<String> {
    match presence(feed, OperatorFamily::ArgoCd)? {
        OperatorPresence::Installed { .. } => None,
        OperatorPresence::NotInstalled { crd } => Some(format!(
            "Argo CD is not installed in this context (no {crd}), so only Flux objects are \
             listed."
        )),
        OperatorPresence::NotReadable { reason } => Some(refusal(reason.as_str())),
        OperatorPresence::UnsupportedVersion { served, known } => Some(format!(
            "Argo CD is served as {} and KubeCortex AI reads {}, so no Argo CD object is \
             listed; only Flux objects are.",
            served.join(", "),
            known.join(", ")
        )),
    }
}

fn refusal(reason: &str) -> String {
    format!(
        "Argo CD cannot be listed: {reason}. This is a refusal, not an empty list; only Flux \
         objects are listed."
    )
}

/// The Argo CD side from the applications' watch, once presence says it is installed: the rows,
/// or (with Flux installed) a line for a list that could not be read. `None` while it loads or
/// when it failed without Flux: the caller draws the full state then.
pub(super) fn argo_from_watch(
    result: Option<&QueryResult<Vec<ArgoAppRow>>>,
    flux: bool,
) -> Option<ArgoSide<'_>> {
    match states::classify(result) {
        states::Body::Rows { rows, .. } => Some(ArgoSide::Rows(rows)),
        states::Body::Forbidden(e) if flux => Some(ArgoSide::Line(refusal(&e.message))),
        states::Body::Failed(e) if flux => Some(ArgoSide::Line(format!(
            "Argo CD applications could not be read: {}. Only Flux objects are listed.",
            e.message
        ))),
        states::Body::Unsupported(reason) if flux => Some(ArgoSide::Line(format!(
            "Argo CD applications are not read here: {reason}. Only Flux objects are listed."
        ))),
        states::Body::Connecting
        | states::Body::Forbidden(_)
        | states::Body::Failed(_)
        | states::Body::Unsupported(_) => None,
    }
}

/// The freshness line: the Argo CD and Flux objects read, counted apart (rule C5: the counts are
/// the rows the reads returned). Its freshness is the Argo CD watch's, or the first Flux watch's
/// when Argo CD is not read; each other read's staleness has its own line above the list.
pub(super) fn freshness(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (argo, flux): (Option<usize>, Option<usize>),
    argo_out: bool,
) {
    let what = match (argo, flux) {
        (Some(a), Some(f)) => format!("{a} Argo CD and {f} Flux objects"),
        (Some(a), None) => format!("{a} Argo CD objects"),
        (None, Some(f)) => format!("{f} Flux objects"),
        (None, None) => "GitOps objects".to_owned(),
    };
    let argo_listing = feed.argo.as_ref();
    let flux_listing = feed.flux.first().map(|(_, l)| l);
    if argo_out && let Some(listing) = flux_listing {
        ctx.counted_freshness_line(ui, listing.result, (&what, "objects"), listing.started);
        return;
    }
    let result = argo_listing.and_then(|l| l.result);
    let listing = argo_listing;
    ctx.counted_freshness_line(
        ui,
        result,
        (&what, "objects"),
        listing.and_then(|l| l.started),
    );
}
