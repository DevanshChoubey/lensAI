//! The Service, ready pods and Network policy hops.

use super::facts::{
    PathInputs, PodFacts, PortRef, Read, ServiceFacts, ServiceKind, ServicePort, SliceFacts,
};
use super::policy::{Dest, policy_hop};
use kubecortex_core::{HopState, PathHop};

fn hop(title: &str, state: HopState, text: impl Into<String>) -> PathHop {
    PathHop {
        title: title.to_owned(),
        state,
        text: text.into(),
        note: None,
    }
}

/// The ports of `service` the path is about: the wanted one, or all; or the hops saying the wanted
/// port does not exist.
fn chosen_ports<'a>(
    service: &'a ServiceFacts,
    wanted: Option<&PortRef>,
    name: &str,
) -> Result<Vec<&'a ServicePort>, Vec<PathHop>> {
    let chosen: Vec<&ServicePort> = match wanted {
        Some(w) => service
            .ports
            .iter()
            .filter(|p| match w {
                PortRef::Number(n) => p.port == *n,
                PortRef::Name(n) => p.name.as_deref() == Some(n.as_str()),
            })
            .collect(),
        None => service.ports.iter().collect(),
    };
    if let (Some(w), true) = (wanted, chosen.is_empty()) {
        let have: Vec<String> = service.ports.iter().map(|p| p.port.to_string()).collect();
        return Err(vec![
            hop(
                "Service",
                HopState::Broken,
                format!(
                    "Service {name} has no port {} (it has {})",
                    w.describe(),
                    if have.is_empty() {
                        "none".to_owned()
                    } else {
                        have.join(", ")
                    }
                ),
            ),
            not_checked("Ready pods"),
            not_checked("Network policy"),
        ]);
    }
    Ok(chosen)
}

/// The hops from the Service on.
pub(super) fn hops(
    input: &PathInputs,
    wanted: Option<&PortRef>,
    partial: &mut Vec<String>,
) -> Vec<PathHop> {
    let namespace = input.subject.namespace.clone().unwrap_or_default();
    let name = &input.service_name;
    let service = match &input.service {
        Read::Unread(why) => {
            partial.push(format!("Service {name}: {why}"));
            let unknown = format!("Not known: Service {name} could not be read ({why})");
            return vec![
                hop("Service", HopState::Unknown, unknown.clone()),
                hop("Ready pods", HopState::Unknown, unknown.clone()),
                hop("Network policy", HopState::Unknown, unknown),
            ];
        }
        Read::Value(None) => {
            return vec![
                hop(
                    "Service",
                    HopState::Broken,
                    format!("Service {name} does not exist in {namespace}"),
                ),
                not_checked("Ready pods"),
                not_checked("Network policy"),
            ];
        }
        Read::Value(Some(s)) => s,
    };
    if let ServiceKind::ExternalName(target) = &service.kind {
        let text =
            "The path leaves the cluster here: an ExternalName Service has no pods".to_owned();
        return vec![
            hop(
                "Service",
                HopState::Passes,
                format!("Service {name} is an ExternalName alias for {target}"),
            ),
            hop("Ready pods", HopState::NotChecked, text.clone()),
            hop("Network policy", HopState::NotChecked, text),
        ];
    }
    let chosen = match chosen_ports(service, wanted, name) {
        Ok(chosen) => chosen,
        Err(hops) => return hops,
    };
    let slices = match &input.slices {
        Read::Value(s) => Some(s.as_slice()),
        Read::Unread(_) => None,
    };
    let resolved: Vec<(&ServicePort, Option<i32>)> =
        chosen.iter().map(|p| (*p, resolve(p, slices))).collect();
    let mut out = vec![hop(
        "Service",
        HopState::Passes,
        service_text(service, &resolved),
    )];
    let (ready, pods_hop) = ready_pods(input, service, slices);
    let broken = pods_hop.state == HopState::Broken;
    out.push(pods_hop);
    if broken {
        out.push(not_checked("Network policy"));
        return out;
    }
    out.push(policy(input, &namespace, &ready, &resolved));
    out
}

fn not_checked(title: &str) -> PathHop {
    hop(title, HopState::NotChecked, "")
}

/// The pod port a Service port reaches: the slice's resolved number when it has one, else a
/// numeric `targetPort`.
fn resolve(port: &ServicePort, slices: Option<&[SliceFacts]>) -> Option<i32> {
    let from_slices = slices.and_then(|all| {
        all.iter()
            .flat_map(|s| s.ports.iter())
            .find_map(|(name, number)| {
                let same = name.as_deref().unwrap_or("") == port.name.as_deref().unwrap_or("");
                same.then_some(*number).flatten()
            })
    });
    from_slices.or(match &port.target {
        PortRef::Number(n) => Some(*n),
        PortRef::Name(_) => None,
    })
}

fn service_text(service: &ServiceFacts, resolved: &[(&ServicePort, Option<i32>)]) -> String {
    let each: Vec<String> = resolved
        .iter()
        .map(|(p, number)| match (&p.target, number) {
            (PortRef::Number(n), _) => format!("Port {} goes to targetPort {n}", p.port),
            (PortRef::Name(t), Some(n)) => {
                format!(
                    "Port {} goes to targetPort {t}, which the endpoints resolve to {n}",
                    p.port
                )
            }
            (PortRef::Name(t), None) => format!(
                "Port {} goes to targetPort {t}, which no endpoint resolves yet",
                p.port
            ),
        })
        .collect();
    let selector = if service.selector.is_empty() {
        " It has no selector, so its endpoints are made by hand."
    } else {
        ""
    };
    format!("{} exists. {}.{selector}", service.name, each.join("; "))
        .replace(". .", ".")
        .trim_end_matches('.')
        .to_owned()
}

fn list_names(names: &[String]) -> String {
    let shown: Vec<&str> = names.iter().take(3).map(String::as_str).collect();
    let more = names.len().saturating_sub(3);
    if more > 0 {
        format!("{} and {more} more", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

/// The ready endpoints' pod names (with `None` for ready endpoints that are not a pod) and the hop.
fn ready_pods(
    input: &PathInputs,
    service: &ServiceFacts,
    slices: Option<&[SliceFacts]>,
) -> (Vec<Option<String>>, PathHop) {
    let Some(slices) = slices else {
        let why = match &input.slices {
            Read::Unread(w) => w.clone(),
            Read::Value(_) => String::new(),
        };
        return (
            Vec::new(),
            hop(
                "Ready pods",
                HopState::Unknown,
                format!("Not known: the EndpointSlices could not be read ({why})"),
            ),
        );
    };
    let endpoints: Vec<_> = slices.iter().flat_map(|s| s.endpoints.iter()).collect();
    let total = endpoints.len();
    let ready: Vec<Option<String>> = endpoints
        .iter()
        .filter(|e| e.ready)
        .map(|e| e.pod.clone())
        .collect();
    let named: Vec<String> = ready.iter().flatten().cloned().collect();
    if total == 0 {
        let why = if service.selector.is_empty() {
            "the Service has no selector, so its endpoints are made by hand and there are none"
                .to_owned()
        } else {
            let sel = service
                .selector
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(",");
            match &input.pods {
                Read::Value(p) if p.is_empty() => {
                    format!("no pod in the namespace carries the labels {sel}")
                }
                Read::Value(p) => format!(
                    "{} pods carry the labels {sel}, but none has an endpoint yet",
                    p.len()
                ),
                Read::Unread(_) => format!("the selector is {sel}"),
            }
        };
        return (
            ready,
            hop(
                "Ready pods",
                HopState::Broken,
                format!("No endpoints: {why}"),
            ),
        );
    }
    let r = ready.len();
    let (state, text) = if r == 0 {
        (HopState::Broken, format!("0 of {total} endpoints ready"))
    } else if r < total {
        (
            HopState::Degraded,
            format!(
                "{r} of {total} endpoints ready: {}. The other {} get no traffic",
                list_names(&named),
                total - r
            ),
        )
    } else {
        (
            HopState::Passes,
            format!("{total} of {total} endpoints ready"),
        )
    };
    (ready, hop("Ready pods", state, text))
}

fn policy(
    input: &PathInputs,
    namespace: &str,
    ready: &[Option<String>],
    resolved: &[(&ServicePort, Option<i32>)],
) -> PathHop {
    let pods: &[PodFacts] = match &input.pods {
        Read::Value(p) => p,
        Read::Unread(why) => {
            return hop(
                "Network policy",
                HopState::Unknown,
                format!("Not known: the pods could not be read ({why})"),
            );
        }
    };
    let targets: Vec<&PodFacts> = pods
        .iter()
        .filter(|p| ready.iter().flatten().any(|n| *n == p.name))
        .collect();
    if targets.len() != ready.len() {
        return hop(
            "Network policy",
            HopState::Unknown,
            "Not known: some ready endpoints are not pods KubeCortex AI could read, so their labels are not known",
        );
    }
    let (port, protocol) = match resolved {
        [(p, number)] => (*number, p.protocol.as_str()),
        _ => (None, "TCP"),
    };
    policy_hop(
        (&input.policies, &input.other_policy_kinds),
        namespace,
        &targets,
        Dest { port, protocol },
        &input.sender,
    )
}
