//! The first hops: the Ingress rule and address, the Gateway and route, or the named sender.

use super::facts::{
    IngressBackend, IngressFacts, PathInputs, Peer, PolicyFacts, PortRef, RouteFacts, Sender, Start,
};
use super::selector::{Labels, Selector};
use kubecortex_core::{HopState, PathCall, PathHop, PathSource};

fn hop(title: &str, state: HopState, text: impl Into<String>) -> PathHop {
    PathHop {
        title: title.to_owned(),
        state,
        text: text.into(),
        note: None,
    }
}

/// The port the first hops ask the Service for, when they name one.
pub(super) fn wanted_port(start: &Start) -> Option<PortRef> {
    match start {
        Start::Ingress(i) => match &i.backend {
            Some(IngressBackend::Service { port, .. }) => Some(port.clone()),
            Some(IngressBackend::Resource(_)) | None => None,
        },
        Start::Route(r) => r.port.clone(),
        Start::Service => None,
    }
}

/// What a live check may call: the Ingress host, and the Service port the proxy GET goes to (the
/// port the first hops ask for, else the Service's first port; a name when it has one).
pub(super) fn call(input: &PathInputs) -> PathCall {
    let host = match &input.start {
        Start::Ingress(i) if !i.host.is_empty() => Some(i.host.clone()),
        Start::Ingress(_) | Start::Route(_) | Start::Service => None,
    };
    let proxy = match &input.service {
        super::facts::Read::Value(Some(s)) if matches!(s.kind, super::facts::ServiceKind::Pods) => {
            let wanted = wanted_port(&input.start);
            let port = s.ports.iter().find(|p| match &wanted {
                Some(PortRef::Number(n)) => p.port == *n,
                Some(PortRef::Name(n)) => p.name.as_deref() == Some(n.as_str()),
                None => true,
            });
            port.map(|p| {
                (
                    s.name.clone(),
                    p.name.clone().unwrap_or_else(|| p.port.to_string()),
                )
            })
        }
        super::facts::Read::Value(_) | super::facts::Read::Unread(_) => None,
    };
    PathCall { host, proxy }
}

pub(super) fn hops(input: &PathInputs, partial: &mut Vec<String>) -> Vec<PathHop> {
    match &input.start {
        Start::Ingress(i) => ingress(i, partial),
        Start::Route(r) => route(r),
        Start::Service => match &input.sender {
            Sender::Pods(p) => vec![hop("From", HopState::Passes, p.label.clone())],
            Sender::Unknown(_) | Sender::None => Vec::new(),
        },
    }
}

fn ingress(i: &IngressFacts, partial: &mut Vec<String>) -> Vec<PathHop> {
    if i.rules > 1 {
        partial.push(format!(
            "The Ingress has {} rules; this path follows the first",
            i.rules
        ));
    }
    let rule = match &i.backend {
        Some(IngressBackend::Service { name, port }) => {
            let host = if i.host.is_empty() {
                "any host"
            } else {
                &i.host
            };
            hop(
                "Rule",
                HopState::Passes,
                format!(
                    "{host} {} goes to Service {name} port {}",
                    i.path,
                    port.describe()
                ),
            )
        }
        Some(IngressBackend::Resource(kind)) => hop(
            "Rule",
            HopState::Unknown,
            format!(
                "Not known: the backend is a {kind} resource, not a Service, and KubeCortex AI does not follow it"
            ),
        ),
        None => hop(
            "Rule",
            HopState::Broken,
            "The Ingress has no rule and no default backend, so it sends nothing anywhere",
        ),
    };
    let address = if i.address.is_empty() {
        hop(
            "Address",
            HopState::Broken,
            "No address: the ingress controller has not written one",
        )
    } else {
        hop(
            "Address",
            HopState::Passes,
            format!(
                "{}, written by the ingress controller",
                i.address.join(", ")
            ),
        )
    };
    vec![rule, address]
}

fn cond(title: &str, found: Option<bool>, ok: String, bad: String, unknown: String) -> PathHop {
    match found {
        Some(true) => hop(title, HopState::Passes, ok),
        Some(false) => hop(title, HopState::Broken, bad),
        None => hop(title, HopState::Unknown, unknown),
    }
}

fn route(r: &RouteFacts) -> Vec<PathHop> {
    let gateway = cond(
        "Gateway",
        r.programmed,
        format!("{}: Programmed is True", r.gateway),
        format!("{}: Programmed is False", r.gateway),
        format!("Not known: {} has no Programmed condition", r.gateway),
    );
    // A condition that is False is a fact whatever the other says; a missing one is not read as
    // False, so with none False it leaves the hop not known.
    let conditions = [(r.accepted, "Accepted"), (r.resolved, "ResolvedRefs")];
    let false_ones: Vec<&str> = conditions
        .iter()
        .filter(|(state, _)| *state == Some(false))
        .map(|(_, name)| *name)
        .collect();
    let route = if !false_ones.is_empty() {
        hop(
            "Route",
            HopState::Broken,
            format!("{}: {} is False", r.route, false_ones.join(" and ")),
        )
    } else if conditions.iter().any(|(state, _)| state.is_none()) {
        hop(
            "Route",
            HopState::Unknown,
            format!(
                "Not known: {} lacks an Accepted or ResolvedRefs condition",
                r.route
            ),
        )
    } else {
        hop(
            "Route",
            HopState::Passes,
            format!(
                "{}: Accepted and ResolvedRefs are True. {}",
                r.route, r.rule
            ),
        )
    };
    vec![gateway, route]
}

/// The one-pod-group senders a policy names by `matchLabels`: each pod peer with a label selector
/// in the policy's own namespace, or in a namespace named by `kubernetes.io/metadata.name`.
#[must_use]
pub fn peer_sources(policies: &[PolicyFacts], namespace: &str) -> Vec<PathSource> {
    let mut found: Vec<(String, String, String)> = Vec::new();
    for policy in policies.iter().filter(|p| p.ingress) {
        for rule in &policy.rules {
            for peer in &rule.from {
                let (ns, selector) = match peer {
                    Peer::Pods(s) => (Some(namespace.to_owned()), s),
                    Peer::Namespaces(n, Some(s)) => (named_namespace(n), s),
                    Peer::Namespaces(_, None) | Peer::IpBlock(_) => continue,
                };
                let Some(ns) = ns else { continue };
                if selector.match_labels.is_empty() || !selector.expressions.is_empty() {
                    continue;
                }
                let key = peer_key(&ns, &selector.match_labels);
                if !found.iter().any(|(k, _, _)| *k == key) {
                    found.push((key, pod_group(selector), ns));
                }
            }
        }
    }
    found.sort();
    // One short button each: the namespace is named only where two groups would read the same.
    let same = |name: &str| found.iter().filter(|(_, n, _)| n == name).count() > 1;
    found
        .iter()
        .map(|(key, name, ns)| PathSource {
            label: if same(name) {
                format!("From {name} pods in {ns}")
            } else {
                format!("From {name} pods")
            },
            key: key.clone(),
        })
        .collect()
}

/// How a pod group reads on a button: `checkout-api` for `app=checkout-api` (or the standard
/// `app.kubernetes.io/name`), else the selector as words.
fn pod_group(selector: &Selector) -> String {
    let mut labels = selector.match_labels.iter();
    match (labels.next(), labels.next()) {
        (Some((k, v)), None) if k == "app" || k == "app.kubernetes.io/name" => v.clone(),
        _ => selector.describe(),
    }
}

fn named_namespace(selector: &Selector) -> Option<String> {
    if !selector.expressions.is_empty() || selector.match_labels.len() != 1 {
        return None;
    }
    selector
        .match_labels
        .get("kubernetes.io/metadata.name")
        .cloned()
}

fn peer_key(namespace: &str, labels: &Labels) -> String {
    let pairs: Vec<String> = labels.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("pods|{namespace}|{}", pairs.join(","))
}

/// A source key back into its namespace and labels; `None` for a key that is not one of ours.
#[must_use]
pub fn resolve_peer_key(key: &str) -> Option<(String, Labels)> {
    let mut parts = key.splitn(3, '|');
    if parts.next()? != "pods" {
        return None;
    }
    let namespace = parts.next()?.to_owned();
    let labels = parts
        .next()?
        .split(',')
        .map(|p| {
            let (k, v) = p.split_once('=')?;
            Some((k.to_owned(), v.to_owned()))
        })
        .collect::<Option<Labels>>()?;
    Some((namespace, labels))
}
