//! Wave 30: what the application page reads beyond the Application, for the Tree's Workloads
//! and Everything scopes and the Changes tab's events. The page asks for the reads
//! ([`OpsRequest::Owned`]) in the destination namespace; the walk and the event choice are
//! `kubecortex_core`'s (`owned_tree`, `resource_events`). A kind that could not be read is named
//! with its reason, never drawn as empty (rule A1).

use super::{OpsFeed, OpsRequest, Out};
use crate::screens::states::{self, Body};
use kubecortex_core::{
    ArgoAppDetail, ArgoAppRow, EventRow, KindRead, OWNED_CAP, OWNED_DEPTH, OwnedKind, OwnedTree,
    QueryResult, owned_scope, owned_tree,
};

/// What the page could read beyond the Application.
pub(super) struct OwnedRead<'a> {
    /// The walk, once every kind has answered (some may be refused: see `lines`).
    pub(super) tree: Option<OwnedTree>,
    /// What the Tree says about the walk: refusals, kinds not read, limits.
    pub(super) lines: Vec<String>,
    /// The events in the destination namespace, or why there are none to show.
    pub(super) events: Result<&'a [EventRow], String>,
}

/// Asks for the reads (when the Application deploys to this cluster) and turns the answers into
/// the walk, its lines and the events.
pub(super) fn read<'a>(
    feed: &OpsFeed<'a>,
    (app, d): (&ArgoAppRow, &ArgoAppDetail),
    out: &mut Vec<Out>,
) -> OwnedRead<'a> {
    let namespace = match owned_scope(&app.destination) {
        Ok(namespace) => namespace,
        Err(refusal) => {
            let words = refusal.words();
            return OwnedRead {
                tree: None,
                lines: vec![words.clone()],
                events: Err(words),
            };
        }
    };
    out.push(Out::Ops(OpsRequest::Owned(namespace.clone())));
    let Some(owned) = feed.owned.as_ref().filter(|o| o.namespace == namespace) else {
        return OwnedRead {
            tree: None,
            lines: vec![format!(
                "Reading what the declared resources own in {namespace}."
            )],
            events: Err(format!("Reading the events in {namespace}.")),
        };
    };
    let mut gaps: Vec<(OwnedKind, Gap)> = Vec::new();
    let reads: Vec<(OwnedKind, KindRead<'a>)> = OwnedKind::ALL
        .iter()
        .map(|kind| {
            let result = owned
                .kinds
                .iter()
                .find(|(k, _)| k == kind)
                .and_then(|(_, listing)| listing.result);
            match kind_read(result) {
                Ok(rows) => (*kind, KindRead::Rows(rows)),
                Err(gap) => {
                    gaps.push((*kind, gap));
                    (*kind, KindRead::NotRead)
                }
            }
        })
        .collect();
    let mut lines = gap_lines(&gaps, &namespace);
    let tree = owned_tree(&d.resources, &namespace, &reads);
    lines.extend(limits(&tree));
    lines.push(
        "Read here: ReplicaSets, Jobs and Pods only; owned objects have no sync status and no \
         controller verdict."
            .to_owned(),
    );
    let events = events_of(owned.events.result, &namespace);
    OwnedRead {
        tree: Some(tree),
        lines,
        events,
    }
}

/// Why a kind was not read: the state, and the server's words when there are some.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Gap {
    Partial,
    Reading,
    Forbidden(String),
    Failed(String),
    Unsupported(String),
}

/// One kind's rows, or why there are none to walk.
fn kind_read(
    result: Option<&QueryResult<Vec<kubecortex_core::OwnedObject>>>,
) -> Result<&[kubecortex_core::OwnedObject], Gap> {
    match states::classify(result) {
        Body::Rows {
            rows,
            missing: None,
            ..
        } => Ok(rows),
        Body::Rows {
            missing: Some(_), ..
        } => Err(Gap::Partial),
        Body::Connecting => Err(Gap::Reading),
        Body::Forbidden(e) => Err(Gap::Forbidden(e.message.clone())),
        Body::Failed(e) => Err(Gap::Failed(e.message.clone())),
        Body::Unsupported(reason) => Err(Gap::Unsupported(reason.to_owned())),
    }
}

/// One line per distinct reason, naming every kind it holds back ("`ReplicaSets` and Pods ...").
fn gap_lines(gaps: &[(OwnedKind, Gap)], namespace: &str) -> Vec<String> {
    let mut groups: Vec<(&Gap, Vec<&'static str>)> = Vec::new();
    for (kind, gap) in gaps {
        match groups.iter_mut().find(|(g, _)| *g == gap) {
            Some((_, kinds)) => kinds.push(kind.plural_words()),
            None => groups.push((gap, vec![kind.plural_words()])),
        }
    }
    groups
        .into_iter()
        .map(|(gap, kinds)| {
            let plural = and_list(&kinds);
            match gap {
                Gap::Partial => {
                    format!("{plural} were read only in part in {namespace}, so none is drawn.")
                }
                Gap::Reading => format!("Reading {plural} in {namespace}."),
                Gap::Forbidden(message) => format!(
                    "{plural} could not be read in {namespace}: {message}. This is a refusal, \
                     not an absence: none is drawn."
                ),
                Gap::Failed(message) => {
                    format!("{plural} could not be read in {namespace}: {message}. None is drawn.")
                }
                Gap::Unsupported(reason) => format!("{plural} are not read here: {reason}."),
            }
        })
        .collect()
}

/// "A", "A and B", "A, B and C".
fn and_list(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The lines for what the walk left out on purpose.
fn limits(tree: &OwnedTree) -> Vec<String> {
    let mut lines = Vec::new();
    match tree.outside {
        0 => {}
        1 => lines.push(format!(
            "1 declared resource is outside {} or cluster-scoped: what it owns is not read.",
            tree.namespace
        )),
        n => lines.push(format!(
            "{n} declared resources are outside {} or cluster-scoped: what they own is not \
             read.",
            tree.namespace
        )),
    }
    if tree.cut > 0 {
        lines.push(format!(
            "{} more owned objects are not shown: the tree stops at {OWNED_CAP}.",
            tree.cut
        ));
    }
    if tree.too_deep {
        lines.push(format!(
            "Some chains go deeper than {OWNED_DEPTH} levels under a declared resource; the \
             objects below that are not shown."
        ));
    }
    lines
}

/// The events of the namespace, or why they cannot be shown.
fn events_of<'a>(
    result: Option<&'a QueryResult<Vec<EventRow>>>,
    namespace: &str,
) -> Result<&'a [EventRow], String> {
    match states::classify(result) {
        Body::Rows {
            rows,
            missing: None,
            ..
        } => Ok(rows),
        Body::Rows {
            missing: Some(_), ..
        } => Err(format!(
            "The events in {namespace} were read only in part, so none is listed."
        )),
        Body::Connecting => Err(format!("Reading the events in {namespace}.")),
        Body::Forbidden(e) => Err(format!(
            "The events in {namespace} could not be read: {}. This is a refusal, not an \
             absence of events.",
            e.message
        )),
        Body::Failed(e) => Err(format!(
            "The events in {namespace} could not be read: {}.",
            e.message
        )),
        Body::Unsupported(reason) => Err(format!(
            "The events in {namespace} are not read here: {reason}."
        )),
    }
}
