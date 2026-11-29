//! The sentences of the Topology screen, as pure functions of what the engine sent, so each can be
//! checked against the mock's text (`SCREENS.topology` in `design/mock/index.html`).
//!
//! Nothing here decides anything about the cluster (rule C5): it joins names, counts and reasons
//! the engine already chose into words.

use lens_core::{
    CapNotice, MissingKind, MissingNode, NamespaceScope, NodeKind, QueryErrorKind, TopologyNode,
    TopologyView,
};
use std::collections::BTreeSet;

/// The plural of a kind's name: `Ingress` to `Ingresses`, `Service` to `Services`.
pub(super) fn plural(kind: &str) -> String {
    if kind.ends_with('s') {
        format!("{kind}es")
    } else {
        format!("{kind}s")
    }
}

/// "A", "A and B", "A, B and C".
pub(super) fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// Why a kind could not be read, in a few words (exhaustive, rule A3).
pub(super) fn why(kind: QueryErrorKind) -> &'static str {
    match kind {
        QueryErrorKind::Forbidden => "RBAC refused the list",
        QueryErrorKind::NotServed => "the cluster does not serve it",
        QueryErrorKind::ConnectionFailed => "the connection failed",
        QueryErrorKind::AuthExpired => "the sign-in expired",
        QueryErrorKind::BadKubeconfig => "the kubeconfig entry cannot be used",
        QueryErrorKind::Conflict => "the read conflicted",
        QueryErrorKind::Refused => "the request was refused",
        QueryErrorKind::Unsupported => "it is not supported here",
        QueryErrorKind::Other => "the read failed",
    }
}

/// Where a list was asked for: "all namespaces" or the namespace.
pub(super) fn scope_phrase(scope: &NamespaceScope) -> String {
    match scope {
        NamespaceScope::All => "all namespaces".to_owned(),
        NamespaceScope::One(name) => name.clone(),
    }
}

/// Whether the node is an object of the graph rather than a dashed stand-in.
fn is_object(node: &TopologyNode) -> bool {
    match node.kind {
        NodeKind::Ingress
        | NodeKind::Service
        | NodeKind::Deployment
        | NodeKind::StatefulSet
        | NodeKind::DaemonSet
        | NodeKind::ExternalHost => true,
        NodeKind::OutOfScope | NodeKind::Placeholder => false,
    }
}

/// The namespaces of the drawn objects: up to three by name, more as a count.
fn namespaces_phrase(view: &TopologyView) -> String {
    let names: BTreeSet<&str> = view
        .graph
        .nodes
        .iter()
        .filter(|n| is_object(n))
        .filter_map(|n| n.namespace.as_deref())
        .collect();
    let names: Vec<String> = names.into_iter().map(str::to_owned).collect();
    match names.len() {
        0 => String::new(),
        1..=3 => format!(" in {}", join_and(&names)),
        n => format!(" in {n} namespaces"),
    }
}

/// The line beside the freshness: what the graph holds. Counts the nodes and edges of the view;
/// they are what is drawn, not a count of cluster objects (the cap's own figures are the
/// engine's). The mock: "8 objects and 7 links in payments and checkout".
pub(super) fn summary(view: &TopologyView) -> String {
    let graph = &view.graph;
    if let Some(cap) = &graph.cap {
        return format!(
            "{} of {} objects ({} hidden)",
            cap.shown,
            cap.total,
            cap.hidden_total()
        );
    }
    let objects = graph.nodes.iter().filter(|n| is_object(n)).count();
    let outside = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::OutOfScope)
        .count();
    let line = format!(
        "{objects} {} and {} {}{}",
        if objects == 1 { "object" } else { "objects" },
        graph.edges.len(),
        if graph.edges.len() == 1 {
            "link"
        } else {
            "links"
        },
        namespaces_phrase(view),
    );
    let outside = (outside > 0).then(|| {
        format!(
            "; {outside} linked {} outside the scope",
            if outside == 1 { "object" } else { "objects" }
        )
    });
    let kinds: Vec<String> = graph.missing.iter().map(|m| plural(&m.kind)).collect();
    let missing = (!kinds.is_empty()).then(|| format!("; {} not readable", join_and(&kinds)));
    format!(
        "{line}{}{}",
        outside.unwrap_or_default(),
        missing.unwrap_or_default()
    )
}

/// The title of the banner over a graph with unreadable kinds.
pub(super) fn partial_title(missing: &[MissingNode]) -> String {
    let kinds: Vec<String> = missing.iter().map(|m| plural(&m.kind)).collect();
    if missing.iter().all(|m| m.why == QueryErrorKind::Forbidden) {
        format!("Incomplete: you cannot list {}", join_and(&kinds))
    } else {
        format!("Incomplete: {} could not be read", join_and(&kinds))
    }
}

/// The sentences of that banner, one per reason, then what the dashed boxes mean.
pub(super) fn partial_lines(missing: &[MissingNode], scope: &NamespaceScope) -> Vec<String> {
    let place = scope_phrase(scope);
    let mut lines = Vec::new();
    let forbidden: Vec<String> = missing
        .iter()
        .filter(|m| m.why == QueryErrorKind::Forbidden)
        .map(|m| plural(&m.kind))
        .collect();
    if !forbidden.is_empty() {
        lines.push(format!(
            "Your credentials are not allowed to list {} in {place}, so nothing of those kinds is drawn. Ask a cluster admin for the list permission on them.",
            join_and(&forbidden)
        ));
    }
    for m in missing
        .iter()
        .filter(|m| m.why != QueryErrorKind::Forbidden)
    {
        lines.push(format!(
            "{} could not be read: {}.",
            plural(&m.kind),
            why(m.why)
        ));
    }
    lines.push(
        "Everything else drawn was read in full. The dashed boxes mark what is missing.".to_owned(),
    );
    lines
}

/// "54 Ingresses, 134 Services and 4 StatefulSets": the hidden objects by kind, in the engine's
/// order.
pub(super) fn hidden_by_kind(cap: &CapNotice) -> String {
    let parts: Vec<String> = cap
        .hidden
        .iter()
        .map(|h| {
            if h.count == 1 {
                format!("1 {}", h.kind.label())
            } else {
                format!("{} {}", h.count, plural(h.kind.label()))
            }
        })
        .collect();
    join_and(&parts)
}

/// The cap banner's sentence about what was kept and whether a not-ready object was cut. The
/// mock's two endings, chosen by `hidden_not_ready`, which the engine sets.
pub(super) fn cap_lines(cap: &CapNotice) -> Vec<String> {
    let mut lines = vec![
        format!("{} are hidden: {}.", cap.hidden_total(), hidden_by_kind(cap)),
        "The graph keeps everything that is not fully ready first, then what links to it, then the rest by namespace and name.".to_owned(),
    ];
    lines.push(if cap.hidden_not_ready == 0 {
        "Every object that is not ready is shown. Narrow the scope to see the rest.".to_owned()
    } else {
        format!(
            "More than {} objects are not ready, so some that are not ready are hidden too: {} of the hidden objects. Narrow the scope, or open Problems for the full list of what is failing.",
            cap.shown, cap.hidden_not_ready
        )
    });
    lines
}

/// The refusal of the workload kinds, for the page-level panel: which kinds, and whether it is an
/// RBAC refusal (said only when every kind was refused that way).
pub(super) fn no_access_kinds(kinds: &[MissingKind]) -> (String, bool) {
    let names: Vec<String> = kinds.iter().map(|k| plural(&k.kind)).collect();
    let rbac = !kinds.is_empty() && kinds.iter().all(|k| k.why == QueryErrorKind::Forbidden);
    (join_and(&names), rbac)
}
