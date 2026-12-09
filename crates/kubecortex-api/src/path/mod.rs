//! The Path tab's engine (Wave 38, `docs/plans/wave-38.md`): from what the objects say, the hops
//! from an Ingress rule, a Gateway route or a Service down to ready pods, each Passes, Degraded,
//! Broken or Unknown, the first broken hop named and the later ones Not checked. Pure: it is given
//! facts (each read a value or the reason it was not read) and reads nothing, sends nothing.

mod facts;
#[cfg(feature = "fixtures")]
pub mod fixtures;
mod head;
mod policy;
mod selector;
mod service;

pub use facts::{
    EndpointFacts, IngressBackend, IngressFacts, OtherPolicyKind, PathInputs, Peer, PodFacts,
    PolicyFacts, PolicyPort, PolicyRule, PortRef, Read, RouteFacts, Sender, SenderPods,
    ServiceFacts, ServiceKind, ServicePort, SliceFacts, Start,
};
pub use head::{peer_sources, resolve_peer_key};
pub use selector::{Expr, Labels, Op, Selector};

use kubecortex_core::{HopState, PathHop, PathReport};

/// The line a hop after a broken one carries on screen when its text is empty.
pub const NOT_CHECKED_WORDS: &str = "an earlier hop is broken";

/// Works the path out.
#[must_use]
pub fn work_out(input: &PathInputs) -> PathReport {
    let mut partial = Vec::new();
    let mut hops = head::hops(input, &mut partial);
    let wanted = head::wanted_port(&input.start);
    hops.extend(service::hops(input, wanted.as_ref(), &mut partial));
    // Rule: nothing after the first broken hop was looked at, whatever the engine worked out.
    if let Some(first) = hops.iter().position(|h| h.state == HopState::Broken) {
        for hop in hops.iter_mut().skip(first + 1) {
            *hop = PathHop {
                title: hop.title.clone(),
                state: HopState::NotChecked,
                text: String::new(),
                note: None,
            };
        }
    }
    PathReport {
        subject: input.subject.clone(),
        sources: input.sources.clone(),
        source: input.source.clone(),
        hops,
        partial,
        call: head::call(input),
        read_at: input.read_at,
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_policy;
