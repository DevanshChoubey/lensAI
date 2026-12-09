//! The `NetworkPolicy` prediction (Wave 38, derived K2 in `docs/plans/wave-38.md`): a pod is
//! isolated for ingress when some policy with `Ingress` among its types selects it; then only
//! traffic that matches a rule of some selecting policy gets in (policies add). The network
//! plugin enforces the policies; this is read from their rules and says so.

use super::facts::{
    OtherPolicyKind, Peer, PodFacts, PolicyFacts, PolicyPort, PolicyRule, PortRef, Read, Sender,
    SenderPods,
};
use super::selector::Labels;
use kubecortex_core::{HopState, PathHop};

/// An answer that may be "cannot tell" (rule A1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tri {
    Allowed,
    Denied,
    Unknown,
}

impl Tri {
    /// Any rule of any policy: allowed beats unknown beats denied.
    fn any(items: impl IntoIterator<Item = Self>) -> Self {
        let mut out = Self::Denied;
        for t in items {
            match t {
                Self::Allowed => return Self::Allowed,
                Self::Unknown => out = Self::Unknown,
                Self::Denied => {}
            }
        }
        out
    }

    /// Every part: denied beats unknown beats allowed.
    fn all(items: impl IntoIterator<Item = Self>) -> Self {
        let mut out = Self::Allowed;
        for t in items {
            match t {
                Self::Denied => return Self::Denied,
                Self::Unknown => out = Self::Unknown,
                Self::Allowed => {}
            }
        }
        out
    }
}

/// The traffic's destination: the port the pod listens on and its protocol.
#[derive(Clone, Copy)]
pub(super) struct Dest<'a> {
    /// The pod's port number the Service's `targetPort` resolves to; `None` when not known.
    pub port: Option<i32>,
    /// The protocol.
    pub protocol: &'a str,
}

fn port_matches(spec: &PolicyPort, dest: Dest<'_>, pod: &PodFacts) -> Tri {
    if spec.protocol != dest.protocol {
        return Tri::Denied;
    }
    let Some(want) = &spec.port else {
        return Tri::Allowed;
    };
    let number = match want {
        PortRef::Number(n) => Some(*n),
        PortRef::Name(name) => pod
            .named_ports
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v),
    };
    match (number, dest.port) {
        (Some(low), Some(port)) => {
            let high = spec.end_port.unwrap_or(low);
            if (low..=high).contains(&port) {
                Tri::Allowed
            } else {
                Tri::Denied
            }
        }
        (None, Some(_)) => Tri::Denied,
        (_, None) => Tri::Unknown,
    }
}

fn peer_matches(peer: &Peer, policy_namespace: &str, sender: &SenderPods, pod: &Labels) -> Tri {
    match peer {
        Peer::Pods(selector) => {
            if sender.namespace == policy_namespace && selector.matches(pod) {
                Tri::Allowed
            } else {
                Tri::Denied
            }
        }
        Peer::Namespaces(namespaces, pods) => {
            let Some(labels) = &sender.namespace_labels else {
                return Tri::Unknown;
            };
            if namespaces.matches(labels) && pods.as_ref().is_none_or(|p| p.matches(pod)) {
                Tri::Allowed
            } else {
                Tri::Denied
            }
        }
        // A pod's address is not read, so it cannot be placed in a block.
        Peer::IpBlock(_) => Tri::Unknown,
    }
}

fn rule_allows(
    rule: &PolicyRule,
    policy_namespace: &str,
    sender: (&SenderPods, &Labels),
    dest: (Dest<'_>, &PodFacts),
) -> Tri {
    let ports = if rule.ports.is_empty() {
        Tri::Allowed
    } else {
        Tri::any(rule.ports.iter().map(|p| port_matches(p, dest.0, dest.1)))
    };
    let from = if rule.from.is_empty() {
        Tri::Allowed
    } else {
        Tri::any(
            rule.from
                .iter()
                .map(|p| peer_matches(p, policy_namespace, sender.0, sender.1)),
        )
    };
    Tri::all([ports, from])
}

fn selecting<'a>(
    policies: &'a [PolicyFacts],
    pod: &'a PodFacts,
) -> impl Iterator<Item = &'a PolicyFacts> {
    policies
        .iter()
        .filter(move |p| p.ingress && p.selector.matches(&pod.labels))
}

/// Whether `sender` reaches `pod` through `policies`: not isolated is allowed.
fn pod_accepts(
    policies: &[PolicyFacts],
    namespace: &str,
    pod: &PodFacts,
    sender: &SenderPods,
    dest: Dest<'_>,
) -> Tri {
    if selecting(policies, pod).next().is_none() {
        return Tri::Allowed;
    }
    if sender.pods.is_empty() {
        return Tri::Unknown;
    }
    // A sender group is let in only when every one of its pods is: the rules are tried per pod.
    let per_pod = sender.pods.iter().map(|from_pod| {
        Tri::any(selecting(policies, pod).flat_map(|policy| {
            policy
                .rules
                .iter()
                .map(move |r| rule_allows(r, namespace, (sender, from_pod), (dest, pod)))
        }))
    });
    Tri::all(per_pod)
}

/// A line naming what a policy's rules let in.
fn describe_rules(policy: &PolicyFacts) -> String {
    if policy.rules.is_empty() {
        return "allows nothing in".to_owned();
    }
    let rules: Vec<String> = policy
        .rules
        .iter()
        .map(|r| {
            let from = if r.from.is_empty() {
                "any sender".to_owned()
            } else {
                r.from
                    .iter()
                    .map(|p| match p {
                        Peer::Pods(s) => format!("pods {} in its own namespace", s.describe()),
                        Peer::Namespaces(n, None) => format!("namespaces {}", n.describe()),
                        Peer::Namespaces(n, Some(p)) => {
                            format!("pods {} in namespaces {}", p.describe(), n.describe())
                        }
                        Peer::IpBlock(cidr) => format!("addresses {cidr}"),
                    })
                    .collect::<Vec<_>>()
                    .join(" or ")
            };
            let ports = if r.ports.is_empty() {
                String::new()
            } else {
                let list: Vec<String> = r
                    .ports
                    .iter()
                    .map(|p| match &p.port {
                        Some(port) => format!("{} {}", p.protocol, port.describe()),
                        None => p.protocol.clone(),
                    })
                    .collect();
                format!(", port {}", list.join(" or "))
            };
            format!("{from}{ports}")
        })
        .collect();
    format!("allows {}", rules.join("; "))
}

fn names(policies: &[&PolicyFacts]) -> String {
    policies
        .iter()
        .map(|p| p.name.clone())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The hop's note: the prediction is not enforcement.
const NOTE: &str = "Predicted from the policies' rules; the network plugin enforces them.";

fn hop(state: HopState, text: String) -> PathHop {
    PathHop {
        title: "Network policy".to_owned(),
        state,
        text,
        note: Some(NOTE.to_owned()),
    }
}

/// The policy hop for the `targets` (the Service's ready pods) from `sender`.
#[must_use]
pub(super) fn policy_hop(
    (policies, other): (&Read<Vec<PolicyFacts>>, &Read<Vec<OtherPolicyKind>>),
    namespace: &str,
    targets: &[&PodFacts],
    dest: Dest<'_>,
    sender: &Sender,
) -> PathHop {
    let policies = match policies {
        Read::Value(p) => p,
        Read::Unread(why) => {
            return hop(
                HopState::Unknown,
                format!("Not known: the NetworkPolicies could not be read ({why})"),
            );
        }
    };
    let base = nets_alone(policies, namespace, targets, dest, sender);
    match other {
        Read::Unread(why) => hop(
            HopState::Unknown,
            format!(
                "Not known: whether the cluster serves other policy kinds could not be read ({why}). {}",
                base.1
            ),
        ),
        Read::Value(kinds) if !kinds.is_empty() => {
            let served: Vec<String> = kinds
                .iter()
                .map(|k| format!("{} ({})", k.kind, k.group))
                .collect();
            hop(
                HopState::Unknown,
                format!(
                    "Not known: the cluster also serves {}, which KubeCortex AI does not read, and its policies may select these pods. The NetworkPolicies alone: {}",
                    served.join(", "),
                    base.1
                ),
            )
        }
        Read::Value(_) => hop(base.0, base.1),
    }
}

fn nets_alone(
    policies: &[PolicyFacts],
    namespace: &str,
    targets: &[&PodFacts],
    dest: Dest<'_>,
    sender: &Sender,
) -> (HopState, String) {
    let mut chosen: Vec<&PolicyFacts> = Vec::new();
    for pod in targets {
        for p in selecting(policies, pod) {
            if !chosen.iter().any(|c| c.name == p.name) {
                chosen.push(p);
            }
        }
    }
    chosen.sort_by(|a, b| a.name.cmp(&b.name));
    if chosen.is_empty() {
        return (
            HopState::Passes,
            "No policy selects these pods, so nothing is filtered".to_owned(),
        );
    }
    let who = names(&chosen);
    let rules: Vec<String> = chosen
        .iter()
        .map(|p| format!("{} {}", p.name, describe_rules(p)))
        .collect();
    match sender {
        Sender::None => (
            HopState::Unknown,
            format!(
                "Not known: no sender is chosen. {who} select these pods and filter ingress: {}",
                rules.join("; ")
            ),
        ),
        Sender::Unknown(why) => (
            HopState::Unknown,
            format!(
                "Not known: {why}. {who} select these pods and filter ingress: {}",
                rules.join("; ")
            ),
        ),
        Sender::Pods(from) => verdict_for(policies, namespace, targets, dest, from, (&who, &rules)),
    }
}

fn verdict_for(
    policies: &[PolicyFacts],
    namespace: &str,
    targets: &[&PodFacts],
    dest: Dest<'_>,
    from: &SenderPods,
    (who, rules): (&str, &[String]),
) -> (HopState, String) {
    let results: Vec<Tri> = targets
        .iter()
        .map(|pod| pod_accepts(policies, namespace, pod, from, dest))
        .collect();
    let allowed = results.iter().filter(|t| **t == Tri::Allowed).count();
    let unknown = results.iter().filter(|t| **t == Tri::Unknown).count();
    let total = results.len();
    let sentence = format!(
        "{who} select these pods and filter ingress: {}",
        rules.join("; ")
    );
    if unknown > 0 {
        return (
            HopState::Unknown,
            format!(
                "Not known whether {} gets in for {unknown} of {total} pods (a rule names addresses, an unread namespace or an unlisted sender). {sentence}",
                from.label
            ),
        );
    }
    if allowed == total {
        (
            HopState::Passes,
            format!("{sentence}. Allowed for {}", from.label),
        )
    } else if allowed == 0 {
        (
            HopState::Broken,
            format!(
                "{sentence}. No rule allows {}, so the traffic is dropped",
                from.label
            ),
        )
    } else {
        (
            HopState::Degraded,
            format!(
                "{sentence}. {} is allowed to {allowed} of {total} pods and dropped for the others",
                from.label
            ),
        )
    }
}
