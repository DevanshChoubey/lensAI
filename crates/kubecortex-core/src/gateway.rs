//! Gateway API view types (Wave 13, task 13a): the kinds of `gateway.networking.k8s.io`, typed
//! rows and details, condition health, and a Service's routes worked out from `backendRefs`.
//! Shapes follow the upstream Gateway API reference (read 2026-11-30). Built in `kubecortex-api`; the
//! UI only draws them (rule C5).

use crate::known::{KindServed, Known, closed_enum, pick_version};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// The API group of every Gateway API kind.
pub const GATEWAY_GROUP: &str = "gateway.networking.k8s.io";

/// A kind of the Gateway API this app shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GatewayKind {
    /// `GatewayClass` (cluster-scoped).
    GatewayClass,
    /// `Gateway`.
    Gateway,
    /// `HTTPRoute`.
    HttpRoute,
    /// `GRPCRoute`.
    GrpcRoute,
    /// `TLSRoute`.
    TlsRoute,
    /// `TCPRoute`.
    TcpRoute,
    /// `ReferenceGrant`.
    ReferenceGrant,
    /// `BackendTLSPolicy`.
    BackendTlsPolicy,
}

impl GatewayKind {
    /// Every kind, in the order a screen lists them.
    pub const ALL: [Self; 8] = [
        Self::GatewayClass,
        Self::Gateway,
        Self::HttpRoute,
        Self::GrpcRoute,
        Self::TlsRoute,
        Self::TcpRoute,
        Self::ReferenceGrant,
        Self::BackendTlsPolicy,
    ];

    /// The route kinds, which carry `parentRefs` and `backendRefs`.
    pub const ROUTES: [Self; 4] = [
        Self::HttpRoute,
        Self::GrpcRoute,
        Self::TlsRoute,
        Self::TcpRoute,
    ];

    /// The `kind` field.
    pub const fn kind_name(self) -> &'static str {
        match self {
            Self::GatewayClass => "GatewayClass",
            Self::Gateway => "Gateway",
            Self::HttpRoute => "HTTPRoute",
            Self::GrpcRoute => "GRPCRoute",
            Self::TlsRoute => "TLSRoute",
            Self::TcpRoute => "TCPRoute",
            Self::ReferenceGrant => "ReferenceGrant",
            Self::BackendTlsPolicy => "BackendTLSPolicy",
        }
    }

    /// The plural resource name used in URLs.
    pub const fn plural(self) -> &'static str {
        match self {
            Self::GatewayClass => "gatewayclasses",
            Self::Gateway => "gateways",
            Self::HttpRoute => "httproutes",
            Self::GrpcRoute => "grpcroutes",
            Self::TlsRoute => "tlsroutes",
            Self::TcpRoute => "tcproutes",
            Self::ReferenceGrant => "referencegrants",
            Self::BackendTlsPolicy => "backendtlspolicies",
        }
    }

    /// Whether instances live in namespaces.
    pub const fn namespaced(self) -> bool {
        match self {
            Self::GatewayClass => false,
            Self::Gateway
            | Self::HttpRoute
            | Self::GrpcRoute
            | Self::TlsRoute
            | Self::TcpRoute
            | Self::ReferenceGrant
            | Self::BackendTlsPolicy => true,
        }
    }

    /// The versions this app parses, in the order it prefers them (the reference lists these
    /// for each kind: standard channel first, then the older and experimental ones).
    pub const fn known_versions(self) -> &'static [&'static str] {
        match self {
            Self::GatewayClass | Self::Gateway | Self::HttpRoute => &["v1", "v1beta1"],
            Self::GrpcRoute | Self::TcpRoute => &["v1", "v1alpha2"],
            Self::TlsRoute => &["v1", "v1alpha3", "v1alpha2"],
            Self::ReferenceGrant => &["v1", "v1beta1", "v1alpha2"],
            Self::BackendTlsPolicy => &["v1", "v1alpha3"],
        }
    }

    /// Whether the kind is a route.
    pub const fn is_route(self) -> bool {
        match self {
            Self::HttpRoute | Self::GrpcRoute | Self::TlsRoute | Self::TcpRoute => true,
            Self::GatewayClass | Self::Gateway | Self::ReferenceGrant | Self::BackendTlsPolicy => {
                false
            }
        }
    }

    /// Which versions of this kind a server serves, as discovery found them, resolved to the
    /// version to read or to why none can be.
    pub fn served(self, served_versions: &[String]) -> KindServed {
        pick_version(
            GATEWAY_GROUP,
            self.kind_name(),
            self.known_versions(),
            served_versions,
        )
    }

    /// The kind named by a `kind` field in this group, if it is one this app knows.
    pub fn from_kind_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.kind_name() == name)
    }
}

/// One kind and whether the cluster serves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayKindState {
    /// The kind.
    pub kind: GatewayKind,
    /// Served, not installed, or served at no version this app parses.
    pub served: KindServed,
}

closed_enum! {
    /// A condition's status (`True`, `False`, `Unknown`).
    CondState {
        /// `True`.
        True = "True",
        /// `False`.
        False = "False",
        /// `Unknown`.
        Unknown = "Unknown",
    }
}

/// One entry of `status.conditions`. The status is closed; the reason and message are the
/// server's text, shown as written (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GwCondition {
    /// The condition type, for example `Accepted`, `Programmed`, `ResolvedRefs`.
    pub kind: String,
    /// Its status.
    pub status: Known<CondState>,
    /// The reason string, verbatim (empty when none).
    pub reason: String,
    /// The message, verbatim (empty when none).
    pub message: String,
}

/// What a set of conditions says about an object (engine rule, derived below).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Health {
    /// Every required condition is `True`.
    Healthy,
    /// A required condition is `False`.
    Failing {
        /// The condition type.
        condition: String,
        /// Its reason, verbatim.
        reason: String,
    },
    /// No required condition is `False`, but one is `Unknown` or absent: the controller has not
    /// finished.
    Pending {
        /// The condition type that is not yet `True`.
        condition: String,
    },
    /// The object has no conditions at all (no controller has reported, or the kind has no status).
    NoStatus,
    /// A condition has a status the app does not know.
    Unsupported {
        /// What was not understood.
        reason: String,
    },
}

/// Rule: any unknown status makes the answer `Unsupported`; else a `False` required condition
/// is `Failing`; else a required condition that is `Unknown` or absent is `Pending`; else
/// `Healthy`. No conditions at all is `NoStatus`. Required types come from the reference's
/// status sections: `Accepted` for a class, `Accepted` and `Programmed` for a Gateway,
/// `Accepted` and `ResolvedRefs` for a route's parent, `Accepted` for a policy's ancestor.
pub fn health_of(required: &[&str], conditions: &[GwCondition]) -> Health {
    if conditions.is_empty() {
        return Health::NoStatus;
    }
    for c in conditions {
        if let Known::Unsupported { reason } = &c.status {
            return Health::Unsupported {
                reason: format!("condition {}: {reason}", c.kind),
            };
        }
    }
    let status_of = |kind: &str| {
        conditions
            .iter()
            .find(|c| c.kind == kind)
            .and_then(|c| c.status.value().copied().map(|s| (s, c)))
    };
    let mut pending = None;
    for kind in required {
        match status_of(kind) {
            Some((CondState::False, c)) => {
                return Health::Failing {
                    condition: c.kind.clone(),
                    reason: c.reason.clone(),
                };
            }
            Some((CondState::True, _)) => {}
            Some((CondState::Unknown, _)) | None => {
                pending.get_or_insert_with(|| (*kind).to_owned());
            }
        }
    }
    match pending {
        Some(condition) => Health::Pending { condition },
        None => Health::Healthy,
    }
}

/// The worst of several healths, in the order `Failing`, `Unsupported`, `Pending`, `Healthy`;
/// an empty list, or only `NoStatus`, is `NoStatus`.
pub fn worst_health(each: &[Health]) -> Health {
    let pick = |f: fn(&Health) -> bool| each.iter().find(|h| f(h)).cloned();
    pick(|h| matches!(h, Health::Failing { .. }))
        .or_else(|| pick(|h| matches!(h, Health::Unsupported { .. })))
        .or_else(|| pick(|h| matches!(h, Health::Pending { .. })))
        .or_else(|| pick(|h| matches!(h, Health::Healthy)))
        .unwrap_or(Health::NoStatus)
}

/// The health of a route: the worst of its parents that have status. `Healthy` is claimed only
/// when every parent has status and all are healthy; a parent with no status leaves a
/// would-be `Healthy` as `NoStatus`, and no parent status at all is `NoStatus`.
pub fn route_health(parents: &[ParentView]) -> Health {
    let worst = worst_health(
        &parents
            .iter()
            .filter(|p| !p.conditions.is_empty())
            .map(|p| health_of(&["Accepted", "ResolvedRefs"], &p.conditions))
            .collect::<Vec<_>>(),
    );
    let any_silent = parents.iter().any(|p| p.conditions.is_empty());
    if worst == Health::Healthy && any_silent {
        Health::NoStatus
    } else {
        worst
    }
}

/// A reference to another object, with the API defaults applied by `kubecortex-api`: a parent's group
/// is `gateway.networking.k8s.io` and kind `Gateway`, a backend's group is empty (core) and
/// kind `Service`, and an absent namespace is the referring object's own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GwRef {
    /// The API group (empty is the core group).
    pub group: String,
    /// The kind, as written.
    pub kind: String,
    /// The namespace, resolved. `None` for a cluster-scoped target or one with no name.
    pub namespace: Option<String>,
    /// The name; `None` when the reference names none (a `ReferenceGrant.to` may omit it).
    pub name: Option<String>,
    /// `sectionName`: a listener of a Gateway.
    pub section: Option<String>,
    /// `port`.
    pub port: Option<i64>,
}

closed_enum! {
    /// Where a listener accepts routes from (`allowedRoutes.namespaces.from`).
    AllowedFrom {
        /// Routes from every namespace.
        All = "All",
        /// Routes from the Gateway's own namespace (the default).
        Same = "Same",
        /// Routes from namespaces matching a selector.
        Selector = "Selector",
        /// No routes.
        None = "None",
    }
}

closed_enum! {
    /// How a listener handles TLS (`tls.mode`).
    TlsMode {
        /// The Gateway terminates TLS (the default).
        Terminate = "Terminate",
        /// TLS passes through to the backend.
        Passthrough = "Passthrough",
    }
}

/// One listener of a Gateway with its status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenerView {
    /// `name`.
    pub name: String,
    /// `port`; `None` when the object carries none (it is required by the API, so absence is
    /// shown rather than invented).
    pub port: Option<i64>,
    /// `protocol`, as written (it is an open string: core values plus implementation-specific
    /// domain-prefixed ones).
    pub protocol: String,
    /// `hostname`.
    pub hostname: Option<String>,
    /// `tls.mode`, when the listener has a `tls` block.
    pub tls_mode: Option<Known<TlsMode>>,
    /// `allowedRoutes.namespaces.from` (default `Same`).
    pub allowed_from: Known<AllowedFrom>,
    /// `status.listeners[].attachedRoutes` for this name; `None` when the controller reported no
    /// status for the listener (never shown as zero).
    pub attached_routes: Option<i64>,
    /// The listener's status conditions.
    pub conditions: Vec<GwCondition>,
    /// The route kinds the controller says the listener supports, as written.
    pub supported_kinds: Vec<String>,
}

/// One entry of a route's `status.parents` joined with the spec's reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentView {
    /// The parent reference.
    pub parent: GwRef,
    /// The controller that wrote the status, empty when there is no status yet.
    pub controller: String,
    /// The parent's conditions (empty when the route has no status for it).
    pub conditions: Vec<GwCondition>,
}

/// One backend a rule sends traffic to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendView {
    /// The target.
    pub target: GwRef,
    /// `weight`; the API default is 1 when it is absent.
    pub weight: i64,
}

/// One rule of a route: the backends of its `backendRefs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleView {
    /// The backends.
    pub backends: Vec<BackendView>,
}

/// One `from` entry of a `ReferenceGrant`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantFrom {
    /// The referring group.
    pub group: String,
    /// The referring kind.
    pub kind: String,
    /// The referring namespace.
    pub namespace: String,
}

/// One `to` entry of a `ReferenceGrant`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantTo {
    /// The referent group (empty is core).
    pub group: String,
    /// The referent kind.
    pub kind: String,
    /// A name; `None` grants every object of the kind in the grant's namespace.
    pub name: Option<String>,
}

/// One entry of a `BackendTLSPolicy`'s `status.ancestors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AncestorView {
    /// The ancestor.
    pub ancestor: GwRef,
    /// The controller that wrote it.
    pub controller: String,
    /// Its conditions.
    pub conditions: Vec<GwCondition>,
}

/// The few facts a list row carries, by kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GatewayFacts {
    /// A `GatewayClass`.
    Class {
        /// `spec.controllerName`.
        controller: String,
    },
    /// A `Gateway`.
    Gateway {
        /// `spec.gatewayClassName`.
        class: String,
        /// How many listeners the spec has.
        listeners: u32,
        /// The sum of `attachedRoutes` over listeners; `None` when a listener has no status.
        attached_routes: Option<i64>,
        /// `status.addresses[].value`.
        addresses: Vec<String>,
    },
    /// A route.
    Route {
        /// `spec.hostnames` (empty for TCP and gRPC routes without any).
        hostnames: Vec<String>,
        /// How many `parentRefs`.
        parents: u32,
        /// How many `backendRefs` over all rules.
        backends: u32,
    },
    /// A `ReferenceGrant`.
    Grant {
        /// How many `from` entries.
        from: u32,
        /// How many `to` entries.
        to: u32,
    },
    /// A `BackendTLSPolicy`.
    BackendTls {
        /// How many `targetRefs`.
        targets: u32,
        /// `spec.validation.hostname`.
        hostname: String,
    },
}

/// One row of a Gateway API list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayRow {
    /// The kind.
    pub kind: GatewayKind,
    /// The namespace; `None` for a `GatewayClass`.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// `metadata.creationTimestamp`.
    pub created: Option<SystemTime>,
    /// What the conditions say.
    pub health: Health,
    /// The per-kind facts.
    pub facts: GatewayFacts,
}

/// The body of a detail, by kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GatewayBody {
    /// A `GatewayClass`.
    Class {
        /// `spec.controllerName`.
        controller: String,
        /// `spec.description`.
        description: Option<String>,
    },
    /// A `Gateway`.
    Gateway {
        /// `spec.gatewayClassName`.
        class: String,
        /// The listeners with their status.
        listeners: Vec<ListenerView>,
        /// `status.addresses[].value`.
        addresses: Vec<String>,
    },
    /// A route.
    Route {
        /// `spec.hostnames`.
        hostnames: Vec<String>,
        /// The parents.
        parents: Vec<ParentView>,
        /// The rules' backends.
        rules: Vec<RuleView>,
    },
    /// A `ReferenceGrant`.
    Grant {
        /// Who may refer.
        from: Vec<GrantFrom>,
        /// What may be referred to.
        to: Vec<GrantTo>,
    },
    /// A `BackendTLSPolicy`.
    BackendTls {
        /// `spec.targetRefs`.
        targets: Vec<GwRef>,
        /// `spec.validation.hostname`.
        hostname: String,
        /// `spec.validation.wellKnownCACertificates`, as written.
        well_known_ca: Option<String>,
        /// `spec.validation.caCertificateRefs`.
        ca_refs: Vec<GwRef>,
        /// `status.ancestors`.
        ancestors: Vec<AncestorView>,
    },
}

/// The detail of one object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayDetail {
    /// The row as it is now.
    pub row: GatewayRow,
    /// The object's own `status.conditions` (a route's are per parent).
    pub conditions: Vec<GwCondition>,
    /// The kind's body.
    pub body: GatewayBody,
}

/// Whether a cross-namespace reference is allowed (Gateway API: it needs a `ReferenceGrant` in
/// the referent's namespace).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReferenceStatus {
    /// The route is in the Service's namespace; no grant is needed.
    SameNamespace,
    /// A `ReferenceGrant` in the Service's namespace allows it.
    Granted,
    /// No grant in the Service's namespace allows it.
    NotGranted,
}

/// One route's backend reference to a Service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceRoute {
    /// The route's kind.
    pub kind: GatewayKind,
    /// The route's namespace.
    pub namespace: String,
    /// The route's name.
    pub name: String,
    /// The route's hostnames.
    pub hostnames: Vec<String>,
    /// The route's parents.
    pub parents: Vec<GwRef>,
    /// The backend's `port`.
    pub port: Option<i64>,
    /// The backend's weight.
    pub weight: i64,
    /// Whether the reference is permitted.
    pub reference: ReferenceStatus,
    /// The route's health.
    pub health: Health,
}

fn grant_allows(grant: &GatewayDetail, route: &GatewayRow, service: &str) -> bool {
    let GatewayBody::Grant { from, to } = &grant.body else {
        return false;
    };
    let from_ok = from.iter().any(|f| {
        f.group == GATEWAY_GROUP
            && f.kind == route.kind.kind_name()
            && Some(&f.namespace) == route.namespace.as_ref()
    });
    let to_ok = to.iter().any(|t| {
        t.group.is_empty() && t.kind == "Service" && t.name.as_deref().is_none_or(|n| n == service)
    });
    from_ok && to_ok
}

/// The routes whose `backendRefs` name the Service `namespace/name` (group empty, kind
/// `Service`), one entry per reference, sorted by route namespace, kind, name, port. A
/// reference from another namespace is `Granted` only when a `ReferenceGrant` in the Service's
/// namespace lists the route's group, kind and namespace in `from` and `Service` (that name or
/// no name) in `to`; otherwise `NotGranted`. Pure: only the fields it is given.
pub fn service_routes(
    namespace: &str,
    name: &str,
    routes: &[GatewayDetail],
    grants: &[GatewayDetail],
) -> Vec<ServiceRoute> {
    let mut found = Vec::new();
    for route in routes {
        let GatewayBody::Route {
            hostnames,
            parents,
            rules,
        } = &route.body
        else {
            continue;
        };
        let Some(route_ns) = route.row.namespace.as_deref() else {
            continue;
        };
        for backend in rules.iter().flat_map(|r| &r.backends) {
            let t = &backend.target;
            let hits = t.group.is_empty()
                && t.kind == "Service"
                && t.name.as_deref() == Some(name)
                && t.namespace.as_deref() == Some(namespace);
            if !hits {
                continue;
            }
            let reference = if route_ns == namespace {
                ReferenceStatus::SameNamespace
            } else if grants
                .iter()
                .filter(|g| g.row.namespace.as_deref() == Some(namespace))
                .any(|g| grant_allows(g, &route.row, name))
            {
                ReferenceStatus::Granted
            } else {
                ReferenceStatus::NotGranted
            };
            found.push(ServiceRoute {
                kind: route.row.kind,
                namespace: route_ns.to_owned(),
                name: route.row.name.clone(),
                hostnames: hostnames.clone(),
                parents: parents.iter().map(|p| p.parent.clone()).collect(),
                port: t.port,
                weight: backend.weight,
                reference,
                health: route.row.health.clone(),
            });
        }
    }
    found.sort_by(|a, b| {
        (&a.namespace, a.kind, &a.name, a.port).cmp(&(&b.namespace, b.kind, &b.name, b.port))
    });
    found
}

#[cfg(test)]
mod tests;
