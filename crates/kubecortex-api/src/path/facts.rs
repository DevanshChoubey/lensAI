//! What the path engine is given: plain facts read from the cluster, each read either a value or
//! the reason it could not be read (rule A1). The engine never reads anything itself.

use super::selector::{Labels, Selector};
use kubecortex_core::{ObjectRef, PathSource};
use std::time::SystemTime;

/// A read: its value, or why it could not be read (refused, failed, kind not served).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read<T> {
    /// The read worked.
    Value(T),
    /// It did not, and why, as shown.
    Unread(String),
}

/// A port as an Ingress, a Gateway route or a policy names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortRef {
    /// A number.
    Number(i32),
    /// A name.
    Name(String),
}

impl PortRef {
    /// The port as written.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Name(n) => n.clone(),
        }
    }
}

/// A Service's type, as far as the path cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceKind {
    /// `ClusterIP`, `NodePort` or `LoadBalancer`: traffic goes to selected pods.
    Pods,
    /// `ExternalName`: a DNS alias, no pods.
    ExternalName(String),
}

/// One port of a Service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServicePort {
    /// Its name, when it has one.
    pub name: Option<String>,
    /// The Service's port.
    pub port: i32,
    /// `targetPort` (the port number when the Service does not set one, per the API).
    pub target: PortRef,
    /// `TCP`, `UDP` or `SCTP`.
    pub protocol: String,
}

/// A Service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceFacts {
    /// Its name.
    pub name: String,
    /// Its namespace.
    pub namespace: String,
    /// What it is.
    pub kind: ServiceKind,
    /// `spec.selector`; empty means its endpoints are made by hand.
    pub selector: Labels,
    /// Its ports.
    pub ports: Vec<ServicePort>,
}

/// One endpoint of an `EndpointSlice`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointFacts {
    /// `conditions.ready`, where a missing value is true (the API says so).
    pub ready: bool,
    /// The pod it points at (`targetRef`), when it is one.
    pub pod: Option<String>,
}

/// One `EndpointSlice` of the Service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceFacts {
    /// The slice's ports: the Service port's name (or none) and the resolved target port.
    pub ports: Vec<(Option<String>, Option<i32>)>,
    /// Its endpoints.
    pub endpoints: Vec<EndpointFacts>,
}

/// A pod the Service selects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodFacts {
    /// Its name.
    pub name: String,
    /// Its labels.
    pub labels: Labels,
    /// Named container ports, name to number.
    pub named_ports: Vec<(String, i32)>,
}

/// A policy peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Peer {
    /// `podSelector` alone: pods of the policy's own namespace.
    Pods(Selector),
    /// `namespaceSelector`, with `podSelector` when both are set.
    Namespaces(Selector, Option<Selector>),
    /// `ipBlock`: addresses, which a pod sender cannot be placed in.
    IpBlock(String),
}

/// A policy port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyPort {
    /// The port, or none for every port of the protocol.
    pub port: Option<PortRef>,
    /// `endPort`.
    pub end_port: Option<i32>,
    /// The protocol; `TCP` when unset.
    pub protocol: String,
}

/// One ingress rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRule {
    /// `ports`; empty allows every port.
    pub ports: Vec<PolicyPort>,
    /// `from`; empty allows every sender.
    pub from: Vec<Peer>,
}

/// A `NetworkPolicy` of the Service's namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyFacts {
    /// Its name.
    pub name: String,
    /// `spec.podSelector`.
    pub selector: Selector,
    /// Whether `Ingress` is among its policy types (the API defaults it in).
    pub ingress: bool,
    /// Its ingress rules.
    pub rules: Vec<PolicyRule>,
}

/// A kind of policy the cluster serves and the app does not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherPolicyKind {
    /// The kind (`CiliumNetworkPolicy`).
    pub kind: String,
    /// The API group.
    pub group: String,
}

/// The pods traffic comes from, for the policy prediction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sender {
    /// No sender was chosen.
    None,
    /// The sender's pods are not known (the ingress controller of an Ingress whose address is not a
    /// Service's, a Gateway's data plane), with why.
    Unknown(String),
    /// A group of pods.
    Pods(SenderPods),
}

/// A group of sending pods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenderPods {
    /// How it is named in words ("pods app=checkout-api in checkout").
    pub label: String,
    /// Their namespace.
    pub namespace: String,
    /// The namespace's labels; `None` when the Namespace could not be read.
    pub namespace_labels: Option<Labels>,
    /// Each pod's labels.
    pub pods: Vec<Labels>,
}

/// What an Ingress sends to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngressBackend {
    /// A Service and port.
    Service {
        /// The Service's name.
        name: String,
        /// The port it names.
        port: PortRef,
    },
    /// A resource backend (not a Service): not followed.
    Resource(String),
}

/// The Ingress rule followed and its address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngressFacts {
    /// The rule's host, or empty for a rule without one.
    pub host: String,
    /// The rule's path.
    pub path: String,
    /// Where it goes; `None` when the Ingress has no rule or default backend to follow.
    pub backend: Option<IngressBackend>,
    /// How many rules and default backends the Ingress has (the first is followed).
    pub rules: usize,
    /// `status.loadBalancer.ingress`, as addresses or host names.
    pub address: Vec<String>,
}

/// A Gateway API route's own conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteFacts {
    /// "Gateway edge in ingress, listener https 443 for pay.example.com".
    pub gateway: String,
    /// The Gateway's `Programmed` condition, when it has one.
    pub programmed: Option<bool>,
    /// "`HTTPRoute` pay in payments".
    pub route: String,
    /// The route's `Accepted` condition.
    pub accepted: Option<bool>,
    /// The route's `ResolvedRefs` condition.
    pub resolved: Option<bool>,
    /// "Rule /pay goes to payments-gateway port 80".
    pub rule: String,
    /// The port the rule names.
    pub port: Option<PortRef>,
}

/// Where the path starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// An Ingress.
    Ingress(IngressFacts),
    /// A Gateway API route.
    Route(RouteFacts),
    /// Pods (or nothing named) calling the Service.
    Service,
}

/// Everything one path is worked out from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathInputs {
    /// The Service or Ingress the tab is on.
    pub subject: ObjectRef,
    /// Where it starts.
    pub start: Start,
    /// The name of the Service followed (in the subject's namespace).
    pub service_name: String,
    /// The Service followed; `Value(None)` is "does not exist".
    pub service: Read<Option<ServiceFacts>>,
    /// Its `EndpointSlices`.
    pub slices: Read<Vec<SliceFacts>>,
    /// The pods its selector picks.
    pub pods: Read<Vec<PodFacts>>,
    /// The `NetworkPolicies` of its namespace.
    pub policies: Read<Vec<PolicyFacts>>,
    /// Other policy kinds the cluster serves.
    pub other_policy_kinds: Read<Vec<OtherPolicyKind>>,
    /// Who sends.
    pub sender: Sender,
    /// The sender chosen, as the screen shows it.
    pub source: Option<PathSource>,
    /// The senders offered.
    pub sources: Vec<PathSource>,
    /// When the objects were read.
    pub read_at: SystemTime,
}
