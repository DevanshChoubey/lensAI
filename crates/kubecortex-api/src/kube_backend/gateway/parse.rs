//! Gateway API objects (as JSON) to typed rows and details (Wave 13, task 13a). Pure.
//!
//! Defaults applied. Confirmed against the reference (read 2026-11-30): a parentRef's group is
//! `gateway.networking.k8s.io` and kind `Gateway`, and an absent namespace is the Route's own.
//! `pending` (not read in the pages fetched): a backendRef's group is empty (core), kind `Service`,
//! weight 1. Other defaults: an absent namespace is the referring object's own; a listener's
//! `allowedRoutes.namespaces.from` is `Same` and its `tls.mode` is `Terminate`.

use crate::kube_backend::net_json::{
    Meta, conditions, int, items, meta, obj, strings, text, text_or_empty,
};
use kubecortex_core::{
    AllowedFrom, AncestorView, BackendView, GATEWAY_GROUP, GatewayBody, GatewayDetail,
    GatewayFacts, GatewayKind, GatewayRow, GrantFrom, GrantTo, GwRef, Health, ListenerView,
    ParentView, RuleView, TlsMode, health_of, route_health, worst_health,
};
use kubecortex_kube::k8s_openapi::serde_json::Value;

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn gw_ref(v: &Value, default_group: &str, default_kind: &str, default_ns: Option<&str>) -> GwRef {
    GwRef {
        group: text(v, "group").unwrap_or(default_group).to_owned(),
        kind: text(v, "kind").unwrap_or(default_kind).to_owned(),
        namespace: text(v, "namespace")
            .map(str::to_owned)
            .or_else(|| default_ns.map(str::to_owned)),
        name: text(v, "name").map(str::to_owned),
        section: text(v, "sectionName").map(str::to_owned),
        port: int(v, "port"),
    }
}

fn parent_ref(v: &Value, ns: Option<&str>) -> GwRef {
    gw_ref(v, GATEWAY_GROUP, "Gateway", ns)
}

fn backend_ref(v: &Value, ns: Option<&str>) -> GwRef {
    gw_ref(v, "", "Service", ns)
}

fn listener(spec: &Value, status: Option<&Value>) -> ListenerView {
    let from = text(obj(obj(spec, "allowedRoutes"), "namespaces"), "from").unwrap_or("Same");
    let tls = spec.get("tls").filter(|t| t.is_object());
    ListenerView {
        name: text_or_empty(spec, "name"),
        port: int(spec, "port"),
        protocol: text_or_empty(spec, "protocol"),
        hostname: text(spec, "hostname").map(str::to_owned),
        tls_mode: tls.map(|t| TlsMode::parse("tls.mode", text(t, "mode").unwrap_or("Terminate"))),
        allowed_from: AllowedFrom::parse("allowedRoutes.namespaces.from", from),
        attached_routes: status.and_then(|s| int(s, "attachedRoutes")),
        conditions: status.map_or_else(Vec::new, conditions),
        supported_kinds: status.map_or_else(Vec::new, |s| {
            items(s, "supportedKinds")
                .iter()
                .map(|k| text_or_empty(k, "kind"))
                .collect()
        }),
    }
}

fn sum_attached(listeners: &[ListenerView]) -> Option<i64> {
    listeners
        .iter()
        .try_fold(0_i64, |sum, l| sum.checked_add(l.attached_routes?))
}

fn parse_gateway(
    v: &Value,
) -> (
    GatewayFacts,
    GatewayBody,
    Vec<kubecortex_core::GwCondition>,
    Health,
) {
    let spec = obj(v, "spec");
    let status = obj(v, "status");
    let status_listeners = items(status, "listeners");
    let listeners: Vec<ListenerView> = items(spec, "listeners")
        .iter()
        .map(|l| {
            let st = status_listeners
                .iter()
                .find(|s| text(s, "name") == text(l, "name"));
            listener(l, st)
        })
        .collect();
    let addresses: Vec<String> = items(status, "addresses")
        .iter()
        .filter_map(|a| text(a, "value").map(str::to_owned))
        .collect();
    let class = text_or_empty(spec, "gatewayClassName");
    let conds = conditions(status);
    let health = health_of(&["Accepted", "Programmed"], &conds);
    let facts = GatewayFacts::Gateway {
        class: class.clone(),
        listeners: to_u32(listeners.len()),
        attached_routes: sum_attached(&listeners),
        addresses: addresses.clone(),
    };
    (
        facts,
        GatewayBody::Gateway {
            class,
            listeners,
            addresses,
        },
        conds,
        health,
    )
}

fn parse_route(v: &Value, m: &Meta) -> (GatewayFacts, GatewayBody, Health) {
    let spec = obj(v, "spec");
    let ns = m.namespace.as_deref();
    let spec_parents: Vec<GwRef> = items(spec, "parentRefs")
        .iter()
        .map(|p| parent_ref(p, ns))
        .collect();
    let status_parents = items(obj(v, "status"), "parents");
    // Every controller writes its own status entry for a parentRef; keep them all.
    let mut parents: Vec<ParentView> = Vec::new();
    for p in &spec_parents {
        let matching: Vec<&Value> = status_parents
            .iter()
            .filter(|s| &parent_ref(obj(s, "parentRef"), ns) == p)
            .collect();
        if matching.is_empty() {
            parents.push(ParentView {
                parent: p.clone(),
                controller: String::new(),
                conditions: Vec::new(),
            });
        }
        for st in matching {
            parents.push(ParentView {
                parent: p.clone(),
                controller: text_or_empty(st, "controllerName"),
                conditions: conditions(st),
            });
        }
    }
    // A status for a parent the spec no longer lists is kept, not hidden.
    for st in status_parents {
        let r = parent_ref(obj(st, "parentRef"), ns);
        if !spec_parents.contains(&r) {
            parents.push(ParentView {
                parent: r,
                controller: text_or_empty(st, "controllerName"),
                conditions: conditions(st),
            });
        }
    }
    let rules: Vec<RuleView> = items(spec, "rules")
        .iter()
        .map(|r| RuleView {
            backends: items(r, "backendRefs")
                .iter()
                .map(|b| BackendView {
                    target: backend_ref(b, ns),
                    weight: int(b, "weight").unwrap_or(1),
                })
                .collect(),
        })
        .collect();
    let hostnames = strings(spec, "hostnames");
    let facts = GatewayFacts::Route {
        hostnames: hostnames.clone(),
        parents: to_u32(spec_parents.len()),
        backends: to_u32(rules.iter().map(|r| r.backends.len()).sum()),
    };
    let health = route_health(&parents);
    (
        facts,
        GatewayBody::Route {
            hostnames,
            parents,
            rules,
        },
        health,
    )
}

fn parse_grant(v: &Value) -> (GatewayFacts, GatewayBody) {
    let spec = obj(v, "spec");
    let from: Vec<GrantFrom> = items(spec, "from")
        .iter()
        .map(|f| GrantFrom {
            group: text_or_empty(f, "group"),
            kind: text_or_empty(f, "kind"),
            namespace: text_or_empty(f, "namespace"),
        })
        .collect();
    let to: Vec<GrantTo> = items(spec, "to")
        .iter()
        .map(|t| GrantTo {
            group: text_or_empty(t, "group"),
            kind: text_or_empty(t, "kind"),
            name: text(t, "name").map(str::to_owned),
        })
        .collect();
    (
        GatewayFacts::Grant {
            from: to_u32(from.len()),
            to: to_u32(to.len()),
        },
        GatewayBody::Grant { from, to },
    )
}

fn parse_policy(v: &Value, m: &Meta) -> (GatewayFacts, GatewayBody, Health) {
    let spec = obj(v, "spec");
    let validation = obj(spec, "validation");
    let ns = m.namespace.as_deref();
    let targets: Vec<GwRef> = items(spec, "targetRefs")
        .iter()
        .map(|t| gw_ref(t, "", "", ns))
        .collect();
    let ca_refs: Vec<GwRef> = items(validation, "caCertificateRefs")
        .iter()
        .map(|t| gw_ref(t, "", "", ns))
        .collect();
    let ancestors: Vec<AncestorView> = items(obj(v, "status"), "ancestors")
        .iter()
        .map(|a| AncestorView {
            ancestor: parent_ref(obj(a, "ancestorRef"), ns),
            controller: text_or_empty(a, "controllerName"),
            conditions: conditions(a),
        })
        .collect();
    let health = worst_health(
        &ancestors
            .iter()
            .map(|a| health_of(&["Accepted"], &a.conditions))
            .collect::<Vec<_>>(),
    );
    let hostname = text_or_empty(validation, "hostname");
    (
        GatewayFacts::BackendTls {
            targets: to_u32(targets.len()),
            hostname: hostname.clone(),
        },
        GatewayBody::BackendTls {
            targets,
            hostname,
            well_known_ca: text(validation, "wellKnownCACertificates").map(str::to_owned),
            ca_refs,
            ancestors,
        },
        health,
    )
}

/// Parses one object of `kind`. An error names what could not be read.
pub(in crate::kube_backend) fn parse_object(
    kind: GatewayKind,
    v: &Value,
) -> Result<GatewayDetail, String> {
    let m = meta(v)?;
    let spec = obj(v, "spec");
    let (facts, body, conds, health) = match kind {
        GatewayKind::GatewayClass => {
            let conds = conditions(obj(v, "status"));
            let controller = text_or_empty(spec, "controllerName");
            (
                GatewayFacts::Class {
                    controller: controller.clone(),
                },
                GatewayBody::Class {
                    controller,
                    description: text(spec, "description").map(str::to_owned),
                },
                conds.clone(),
                health_of(&["Accepted"], &conds),
            )
        }
        GatewayKind::Gateway => parse_gateway(v),
        GatewayKind::HttpRoute
        | GatewayKind::GrpcRoute
        | GatewayKind::TlsRoute
        | GatewayKind::TcpRoute => {
            let (facts, body, health) = parse_route(v, &m);
            (facts, body, Vec::new(), health)
        }
        GatewayKind::ReferenceGrant => {
            let (facts, body) = parse_grant(v);
            (facts, body, Vec::new(), Health::NoStatus)
        }
        GatewayKind::BackendTlsPolicy => {
            let (facts, body, health) = parse_policy(v, &m);
            (facts, body, Vec::new(), health)
        }
    };
    Ok(GatewayDetail {
        row: GatewayRow {
            kind,
            namespace: m.namespace,
            name: m.name,
            created: m.created,
            health,
            facts,
        },
        conditions: conds,
        body,
    })
}
