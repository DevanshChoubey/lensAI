//! Inputs to graph: nodes, edges with the reason each exists, tones and placeholders (rules A1,
//! A7, C5). Pure: the same inputs give the same graph whatever order they arrive in.

use super::cap;
use super::tone::counted;
use lensai_core::{
    CardLines, EdgeSource, EdgeStyle, EndpointsInput, EnvHostRef, IngressBackend, IngressInput,
    MissingKind, MissingNode, NamespaceScope, NodeId, NodeKind, PortRef, Readiness, ServiceInput,
    Tone, TopologyEdge, TopologyGraph, TopologyInputs, TopologyNode, TopologySummary,
    WorkloadInput, WorkloadKind,
};
use std::collections::BTreeMap;

/// The path shown for an Ingress `defaultBackend`, which has none.
const DEFAULT_BACKEND_PATH: &str = "(default backend)";

/// Builds the graph of `inputs` in `scope`: nodes sorted by (kind rank, namespace, name), edges
/// sorted by (from, to, reason), the 150-node cap applied, and a placeholder for every kind that
/// could not be read (rule A1). Objects outside `scope` are dropped; an in-scope workload that
/// names a Service outside it gets a dashed `OutOfScope` node.
pub fn build_graph(inputs: &TopologyInputs, scope: &NamespaceScope) -> TopologyGraph {
    let ctx = Ctx::new(inputs, scope);
    let mut b = Builder::default();
    b.add_ingresses(&ctx);
    b.add_services(&ctx);
    b.add_workloads(&ctx);
    b.add_selector_edges(&ctx);
    b.add_env_edges(&ctx);
    b.finish(&ctx)
}

/// Whether `ns` is in `scope`.
pub(super) fn in_scope(scope: &NamespaceScope, ns: &str) -> bool {
    match scope {
        NamespaceScope::All => true,
        NamespaceScope::One(one) => one == ns,
    }
}

/// The inputs indexed for lookups.
struct Ctx<'a> {
    inputs: &'a TopologyInputs,
    scope: &'a NamespaceScope,
    services: BTreeMap<(&'a str, &'a str), &'a ServiceInput>,
    endpoints: BTreeMap<(&'a str, &'a str), (u32, u32)>,
    endpoints_readable: bool,
}

impl<'a> Ctx<'a> {
    fn new(inputs: &'a TopologyInputs, scope: &'a NamespaceScope) -> Self {
        let mut services = BTreeMap::new();
        for s in inputs
            .services
            .iter()
            .filter(|s| in_scope(scope, &s.namespace))
        {
            services
                .entry((s.namespace.as_str(), s.name.as_str()))
                .or_insert(s);
        }
        let mut endpoints: BTreeMap<(&str, &str), (u32, u32)> = BTreeMap::new();
        for EndpointsInput {
            namespace,
            service,
            ready,
            total,
        } in &inputs.endpoints
        {
            let held = endpoints
                .entry((namespace.as_str(), service.as_str()))
                .or_insert((0, 0));
            held.0 = held.0.saturating_add(*ready);
            held.1 = held.1.saturating_add(*total);
        }
        Self {
            inputs,
            scope,
            services,
            endpoints,
            endpoints_readable: !inputs.missing.iter().any(|m| m.kind == KIND_ENDPOINT_SLICE),
        }
    }

    fn workloads(&self) -> impl Iterator<Item = &'a WorkloadInput> {
        scoped_workloads(self.inputs, self.scope)
    }
}

fn scoped_workloads<'a>(
    inputs: &'a TopologyInputs,
    scope: &'a NamespaceScope,
) -> impl Iterator<Item = &'a WorkloadInput> {
    inputs
        .workloads
        .iter()
        .filter(move |w| in_scope(scope, &w.namespace))
}

/// The `MissingKind::kind` names.
const KIND_ENDPOINT_SLICE: &str = "EndpointSlice";

#[derive(Default)]
struct Builder {
    nodes: BTreeMap<NodeId, TopologyNode>,
    edges: Vec<TopologyEdge>,
    resource_backends: u32,
}

/// The id of a node: `Kind/namespace/name`, with `:port` after an external host's name.
pub(super) fn node_id(kind: NodeKind, ns: Option<&str>, name: &str, port: Option<u16>) -> NodeId {
    let slug = match kind {
        NodeKind::Ingress => "Ingress",
        NodeKind::Service => "Service",
        NodeKind::Deployment => "Deployment",
        NodeKind::StatefulSet => "StatefulSet",
        NodeKind::DaemonSet => "DaemonSet",
        NodeKind::ExternalHost => "ExternalHost",
        NodeKind::OutOfScope => "OutOfScope",
        NodeKind::Placeholder => "Placeholder",
    };
    let ns = ns.unwrap_or_default();
    match port {
        Some(port) => NodeId(format!("{slug}/{ns}/{name}:{port}")),
        None => NodeId(format!("{slug}/{ns}/{name}")),
    }
}

fn workload_kind(kind: WorkloadKind) -> NodeKind {
    match kind {
        WorkloadKind::Deployment => NodeKind::Deployment,
        WorkloadKind::StatefulSet => NodeKind::StatefulSet,
        WorkloadKind::DaemonSet => NodeKind::DaemonSet,
    }
}

fn port_words(port: Option<&PortRef>) -> String {
    match port {
        Some(PortRef::Number(n)) => format!(", port {n}"),
        Some(PortRef::Name(name)) => format!(", port {name}"),
        None => String::new(),
    }
}

impl Builder {
    fn add_node(&mut self, node: TopologyNode) {
        self.nodes.entry(node.id.clone()).or_insert(node);
    }

    fn add_ingresses(&mut self, ctx: &Ctx<'_>) {
        for ing in ctx
            .inputs
            .ingresses
            .iter()
            .filter(|i| in_scope(ctx.scope, &i.namespace))
        {
            let id = node_id(NodeKind::Ingress, Some(&ing.namespace), &ing.name, None);
            self.add_node(TopologyNode {
                id: id.clone(),
                kind: NodeKind::Ingress,
                namespace: Some(ing.namespace.clone()),
                name: ing.name.clone(),
                port: None,
                // An Ingress has no replicas to count: it is not checked, and it is not failing.
                readiness: Readiness::NotChecked,
                tone: Tone::Ok,
                lines: None,
            });
            self.add_ingress_edges(ctx, ing, &id);
        }
    }

    fn add_ingress_edges(&mut self, ctx: &Ctx<'_>, ing: &IngressInput, id: &NodeId) {
        let rules = ing
            .rules
            .iter()
            .map(|r| (r.host.as_deref(), r.path.as_str(), &r.backend));
        let default = ing
            .default_backend
            .iter()
            .map(|b| (None, DEFAULT_BACKEND_PATH, b));
        for (host, path, backend) in rules.chain(default) {
            let IngressBackend::Service { name, port } = backend else {
                self.resource_backends = self.resource_backends.saturating_add(1);
                continue;
            };
            if !ctx
                .services
                .contains_key(&(ing.namespace.as_str(), name.as_str()))
            {
                continue;
            }
            let why = if path == DEFAULT_BACKEND_PATH {
                format!(
                    "Ingress default backend sends to Service {name}{}",
                    port_words(port.as_ref())
                )
            } else {
                format!(
                    "Ingress rule: {} {} sends to Service {name}{}",
                    host.unwrap_or("any host"),
                    if path.is_empty() { "(any path)" } else { path },
                    port_words(port.as_ref())
                )
            };
            self.edges.push(TopologyEdge {
                from: id.clone(),
                to: node_id(NodeKind::Service, Some(&ing.namespace), name, None),
                source: EdgeSource::IngressRule {
                    host: host.map(str::to_owned),
                    path: path.to_owned(),
                },
                why,
                style: EdgeStyle::Plain,
            });
        }
    }

    fn add_services(&mut self, ctx: &Ctx<'_>) {
        for s in ctx.services.values() {
            let (readiness, tone) = if ctx.endpoints_readable {
                let (ready, total) = ctx
                    .endpoints
                    .get(&(s.namespace.as_str(), s.name.as_str()))
                    .copied()
                    .unwrap_or((0, 0));
                counted(ready, total)
            } else {
                (Readiness::NotChecked, Tone::Idle)
            };
            self.add_node(TopologyNode {
                id: node_id(NodeKind::Service, Some(&s.namespace), &s.name, None),
                kind: NodeKind::Service,
                namespace: Some(s.namespace.clone()),
                name: s.name.clone(),
                port: None,
                readiness,
                tone,
                lines: None,
            });
        }
    }

    fn add_workloads(&mut self, ctx: &Ctx<'_>) {
        for w in ctx.workloads() {
            let kind = workload_kind(w.kind);
            let (readiness, tone) = counted(w.ready, w.desired);
            self.add_node(TopologyNode {
                id: node_id(kind, Some(&w.namespace), &w.name, None),
                kind,
                namespace: Some(w.namespace.clone()),
                name: w.name.clone(),
                port: None,
                readiness,
                tone,
                lines: None,
            });
        }
    }

    fn add_selector_edges(&mut self, ctx: &Ctx<'_>) {
        let mut by_ns: BTreeMap<&str, Vec<&WorkloadInput>> = BTreeMap::new();
        for w in ctx.workloads() {
            by_ns.entry(w.namespace.as_str()).or_default().push(w);
        }
        for s in ctx.services.values().filter(|s| !s.selector.is_empty()) {
            let Some(candidates) = by_ns.get(s.namespace.as_str()) else {
                continue;
            };
            for w in candidates.iter().filter(|w| selects(&s.selector, w)) {
                let kind = workload_kind(w.kind);
                let selector = s
                    .selector
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.edges.push(TopologyEdge {
                    from: node_id(NodeKind::Service, Some(&s.namespace), &s.name, None),
                    to: node_id(kind, Some(&w.namespace), &w.name, None),
                    source: EdgeSource::ServiceSelector {
                        selector: s.selector.clone(),
                    },
                    why: format!(
                        "Service selector {selector} matches {} {}",
                        kind.label(),
                        w.name
                    ),
                    style: EdgeStyle::Plain,
                });
            }
        }
    }

    fn add_env_edges(&mut self, ctx: &Ctx<'_>) {
        for w in ctx.workloads() {
            let kind = workload_kind(w.kind);
            let from = node_id(kind, Some(&w.namespace), &w.name, None);
            for env in &w.env_hosts {
                let Some(to) = self.env_target(ctx, w, env) else {
                    continue;
                };
                self.edges.push(TopologyEdge {
                    from: from.clone(),
                    to,
                    source: EdgeSource::EnvHost {
                        var: env.var.clone(),
                    },
                    why: format!(
                        "env {} on {} {} names {}{}",
                        env.var,
                        kind.label(),
                        w.name,
                        env.host,
                        env.port.map_or_else(String::new, |p| format!(", port {p}")),
                    ),
                    style: EdgeStyle::Plain,
                });
            }
        }
    }

    /// The node an environment host stands for, creating it when it is an external host or a
    /// Service outside the scope; `None` when it names a Service that does not exist.
    fn env_target(&mut self, ctx: &Ctx<'_>, w: &WorkloadInput, env: &EnvHostRef) -> Option<NodeId> {
        match classify(&env.host, &w.namespace) {
            HostForm::External => Some(self.external(env)),
            HostForm::Service { ns, name, certain } => {
                if !in_scope(ctx.scope, &ns) {
                    return if certain {
                        Some(self.out_of_scope(&ns, &name))
                    } else {
                        // `NAME.NS` outside the scope cannot be told from a public name.
                        Some(self.external(env))
                    };
                }
                if ctx.services.contains_key(&(ns.as_str(), name.as_str())) {
                    Some(node_id(NodeKind::Service, Some(&ns), &name, None))
                } else if certain {
                    None
                } else {
                    Some(self.external(env))
                }
            }
        }
    }

    fn external(&mut self, env: &EnvHostRef) -> NodeId {
        let id = node_id(NodeKind::ExternalHost, None, &env.host, env.port);
        self.add_node(TopologyNode {
            id: id.clone(),
            kind: NodeKind::ExternalHost,
            namespace: None,
            name: env.host.clone(),
            port: env.port,
            readiness: Readiness::NotChecked,
            tone: Tone::Idle,
            lines: None,
        });
        id
    }

    fn out_of_scope(&mut self, ns: &str, name: &str) -> NodeId {
        let id = node_id(NodeKind::OutOfScope, Some(ns), name, None);
        self.add_node(TopologyNode {
            id: id.clone(),
            kind: NodeKind::OutOfScope,
            namespace: Some(ns.to_owned()),
            name: name.to_owned(),
            port: None,
            readiness: Readiness::NotChecked,
            tone: Tone::Idle,
            lines: None,
        });
        id
    }

    fn finish(mut self, ctx: &Ctx<'_>) -> TopologyGraph {
        let (placeholders, missing) = placeholders(&ctx.inputs.missing);
        let mut nodes: Vec<TopologyNode> = std::mem::take(&mut self.nodes).into_values().collect();
        nodes.sort_by(|a, b| super::sort_key(a).cmp(&super::sort_key(b)));
        let mut edges = std::mem::take(&mut self.edges);
        edges.sort_by(|a, b| (&a.from, &a.to, &a.why).cmp(&(&b.from, &b.to, &b.why)));
        edges.dedup_by(|a, b| (&a.from, &a.to, &a.why) == (&b.from, &b.to, &b.why));
        let tones: BTreeMap<NodeId, (NodeKind, Tone)> = nodes
            .iter()
            .map(|n| (n.id.clone(), (n.kind, n.tone)))
            .collect();
        for e in &mut edges {
            e.style = match tones.get(&e.to) {
                // The mock's `topoSvg` dots an edge whose target has `c:"ext"`: an external host, and the
                // "Outside scope" box a namespace scope turns a linked object into.
                Some((NodeKind::ExternalHost | NodeKind::OutOfScope, _)) => EdgeStyle::Dotted,
                Some((_, Tone::Bad)) => EdgeStyle::Bad,
                Some(_) | None => EdgeStyle::Plain,
            };
        }
        let capped = cap::apply(nodes, edges, placeholders);
        let summary = TopologySummary::of(&capped.nodes, capped.edges.len());
        TopologyGraph {
            nodes: capped.nodes,
            edges: capped.edges,
            cap: capped.notice,
            missing,
            resource_backends: self.resource_backends,
            summary,
        }
    }
}

/// Whether every pair of `selector` is a label of the workload's pod template.
fn selects(selector: &BTreeMap<String, String>, w: &WorkloadInput) -> bool {
    selector.iter().all(|(k, v)| w.pod_labels.get(k) == Some(v))
}

/// How a host names something.
enum HostForm {
    /// A name outside the cluster.
    External,
    /// A cluster Service. `certain` is false for the two-label `NAME.NS`, which can also be a
    /// public name such as `example.com`.
    Service {
        ns: String,
        name: String,
        certain: bool,
    },
}

/// Reads a host as the plan says: `NAME`, `NAME.NS.svc` and `NAME.NS.svc.cluster.local` name
/// Service NAME for certain, `NAME.NS` only if that Service exists, and any other dotted name is
/// outside the cluster.
fn classify(host: &str, own_ns: &str) -> HostForm {
    let labels: Vec<&str> = host.split('.').collect();
    match labels.as_slice() {
        [name] => HostForm::Service {
            ns: own_ns.to_owned(),
            name: (*name).to_owned(),
            certain: true,
        },
        [name, ns] => HostForm::Service {
            ns: (*ns).to_owned(),
            name: (*name).to_owned(),
            certain: false,
        },
        [name, ns, "svc"] | [name, ns, "svc", "cluster", "local"] => HostForm::Service {
            ns: (*ns).to_owned(),
            name: (*name).to_owned(),
            certain: true,
        },
        _ => HostForm::External,
    }
}

/// The word for a kind's placeholder: the kind in the plural (`Ingresses`), the first of its two
/// card lines; the second says "not readable".
fn placeholder_name(kind: &str) -> String {
    match kind {
        "Ingress" => "Ingresses".to_owned(),
        other => format!("{other}s"),
    }
}

/// A placeholder node for each missing kind, and the `missing` list naming them. Sorted by kind
/// so the order never depends on how the watches reported.
fn placeholders(missing: &[MissingKind]) -> (Vec<TopologyNode>, Vec<MissingNode>) {
    let mut kinds: Vec<&MissingKind> = missing.iter().collect();
    kinds.sort_by(|a, b| a.kind.cmp(&b.kind));
    kinds.dedup_by(|a, b| a.kind == b.kind);
    let mut nodes = Vec::new();
    let mut named = Vec::new();
    for m in kinds {
        let id = node_id(NodeKind::Placeholder, None, &m.kind, None);
        nodes.push(TopologyNode {
            id: id.clone(),
            kind: NodeKind::Placeholder,
            namespace: None,
            name: placeholder_name(&m.kind),
            port: None,
            readiness: Readiness::NotChecked,
            tone: Tone::Idle,
            lines: Some(CardLines::unreadable(&placeholder_name(&m.kind))),
        });
        named.push(MissingNode {
            kind: m.kind.clone(),
            why: m.why,
            node: id,
        });
    }
    (nodes, named)
}
