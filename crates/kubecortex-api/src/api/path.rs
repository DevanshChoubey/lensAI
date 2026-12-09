//! The Path tab on `Api` (Wave 38, IR-9 and IR-10): the hops worked out from what the cluster says,
//! and the live checks that run only on a button. Opening the tab reads objects and sends nothing
//! to any pod or host.

use super::{Api, Ticket};
use crate::ClusterBackend;
use crate::live::{LiveProbe, proxy_outcome};
use crate::path::{PathInputs, PortRef, RouteFacts, Sender, Start, work_out};
use kubecortex_core::{
    CondState, ContextId, Freshness, GatewayBody, GatewayDetail, GatewayKind, GwCondition, Known,
    LiveOutcome, LiveRefusal, LiveReport, LiveVia, ObjectRef, PathReport, PathSource, QueryResult,
    ResourceKind, ResultScope, ServiceRoute, Snapshot,
};
use std::sync::Arc;

fn condition(all: &[GwCondition], kind: &str) -> Option<bool> {
    all.iter()
        .find(|c| c.kind == kind)
        .and_then(|c| match &c.status {
            Known::Value(CondState::True) => Some(true),
            Known::Value(CondState::False) => Some(false),
            Known::Value(CondState::Unknown) | Known::Unsupported { .. } => None,
        })
}

fn route_source(r: &ServiceRoute) -> PathSource {
    PathSource {
        label: format!("From {} {}", r.kind.kind_name(), r.name),
        key: format!("route|{}|{}|{}", r.kind.kind_name(), r.namespace, r.name),
    }
}

/// The route and its Gateway as the path's first hops.
async fn route_start(
    backend: &dyn ClusterBackend,
    context: &ContextId,
    route: &ServiceRoute,
) -> RouteFacts {
    let detail = backend
        .get_gateway(context, route.kind, Some(&route.namespace), &route.name)
        .await;
    let (accepted, resolved, parent): (Option<bool>, Option<bool>, Option<_>) = match &detail {
        QueryResult::Value(found) => match &found.value.body {
            GatewayBody::Route { parents, .. } => {
                let first = parents.first();
                let conditions = first.map_or(&[][..], |p| p.conditions.as_slice());
                (
                    condition(conditions, "Accepted"),
                    condition(conditions, "ResolvedRefs"),
                    first.map(|p| p.parent.clone()),
                )
            }
            GatewayBody::Class { .. }
            | GatewayBody::Gateway { .. }
            | GatewayBody::Grant { .. }
            | GatewayBody::BackendTls { .. } => (None, None, None),
        },
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => (None, None, None),
    };
    let gateway_ref = parent.filter(|p| p.kind == "Gateway" && p.name.is_some());
    let (gateway, programmed) = match gateway_ref {
        Some(g) => {
            let name = g.name.clone().unwrap_or_default();
            let ns = g
                .namespace
                .clone()
                .unwrap_or_else(|| route.namespace.clone());
            let read: QueryResult<GatewayDetail> = backend
                .get_gateway(context, GatewayKind::Gateway, Some(&ns), &name)
                .await;
            let programmed = match &read {
                QueryResult::Value(found) => condition(&found.value.conditions, "Programmed"),
                QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
            };
            let section = g
                .section
                .map_or_else(String::new, |s| format!(", listener {s}"));
            (format!("Gateway {name} in {ns}{section}"), programmed)
        }
        None => ("Gateway (not named by the route's status)".to_owned(), None),
    };
    RouteFacts {
        gateway,
        programmed,
        route: format!(
            "{} {} in {}",
            route.kind.kind_name(),
            route.name,
            route.namespace
        ),
        accepted,
        resolved,
        rule: match route.port {
            Some(p) => format!("It sends to this Service on port {p}"),
            None => "It sends to this Service".to_owned(),
        },
        port: route
            .port
            .and_then(|p| i32::try_from(p).ok())
            .map(PortRef::Number),
    }
}

impl Api {
    /// The path from the Service or Ingress `subject`, for the sender `source` (a key from the
    /// sources the last answer offered). A snapshot taken when the reads finished (rule A2).
    pub fn path(
        &self,
        subject: &ObjectRef,
        source: Option<String>,
    ) -> Ticket<QueryResult<PathReport>> {
        let span = tracing::info_span!("path", kind = subject.kind.as_str(), name = %subject.name);
        let subject = subject.clone();
        let backend = Arc::clone(&self.backend);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            let route_key = source
                .as_deref()
                .filter(|k| k.starts_with("route|"))
                .map(str::to_owned);
            let backend_key = source.filter(|k| !k.starts_with("route|"));
            let inputs = match backend.path_inputs(&subject, backend_key).await {
                QueryResult::Value(found) => found.value,
                QueryResult::Unsupported { reason } => return QueryResult::Unsupported { reason },
                QueryResult::Error(e) => return QueryResult::Error(e),
            };
            let mut inputs: PathInputs = inputs;
            let mut note = Vec::new();
            if subject.kind == ResourceKind::Service {
                let ns = subject.namespace.clone().unwrap_or_default();
                match backend
                    .service_routes(&subject.context, &ns, &subject.name)
                    .await
                {
                    QueryResult::Value(found) => {
                        for r in &found.value {
                            let s = route_source(r);
                            if !inputs.sources.iter().any(|x| x.key == s.key) {
                                inputs.sources.push(s);
                            }
                        }
                        if let Some(key) = &route_key
                            && let Some(r) =
                                found.value.iter().find(|r| route_source(r).key == *key)
                        {
                            inputs.start = Start::Route(
                                route_start(backend.as_ref(), &subject.context, r).await,
                            );
                            inputs.sender = Sender::Unknown(
                                "which pods carry Gateway traffic is not known".to_owned(),
                            );
                            inputs.source = Some(route_source(r));
                        }
                    }
                    // Gateway API not installed is the common case: no route sources, no note.
                    QueryResult::Unsupported { .. } => {}
                    QueryResult::Error(e) => {
                        note.push(format!("Gateway routes could not be read ({})", e.message));
                    }
                }
            }
            inputs.read_at = clock.now();
            let mut report = work_out(&inputs);
            report.partial.extend(note);
            let scope = if report.partial.is_empty() {
                ResultScope::Complete
            } else {
                ResultScope::Partial {
                    missing: report.partial.clone(),
                }
            };
            let at = report.read_at;
            QueryResult::Value(Snapshot {
                value: report,
                freshness: Freshness::Snapshot { at },
                scope,
            })
        })
    }

    /// Runs the live check `via` for the Service or Ingress `subject`. Only a button press calls
    /// this; opening the tab never does. `host` is the Ingress host for this computer; `port` the
    /// Service port for the proxy.
    pub fn live_check(
        &self,
        subject: &ObjectRef,
        via: LiveVia,
        target: LiveTarget,
    ) -> Ticket<LiveReport> {
        let span = tracing::info_span!("live_check", name = %subject.name);
        let backend = Arc::clone(&self.backend);
        let probe = Arc::clone(&self.live);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            let outcome = match (via, target) {
                (LiveVia::ThisComputer, LiveTarget::Host(host)) => {
                    probe.check_from_computer(host).await
                }
                (LiveVia::ApiProxy, LiveTarget::Service(service, port)) => {
                    let answer = backend.service_proxy(&service, port.clone()).await;
                    proxy_outcome(&answer, &service.name, &port)
                }
                (LiveVia::ThisComputer, LiveTarget::Service(..))
                | (LiveVia::ApiProxy, LiveTarget::Host(_)) => {
                    LiveOutcome::Refused(LiveRefusal::NothingToCall {
                        reason: "this check does not run that way".to_owned(),
                    })
                }
            };
            LiveReport {
                via,
                at: clock.now(),
                outcome,
            }
        })
    }

    /// Replaces the probe that runs the checks from this computer (tests and headless renders put
    /// a scripted one here; nothing is sent).
    pub fn set_live_probe(&mut self, probe: Arc<dyn LiveProbe>) {
        self.live = probe;
    }
}

/// What a live check calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveTarget {
    /// An Ingress host, from this computer.
    Host(String),
    /// A Service and its port (a number or a name), through the API server proxy.
    Service(ObjectRef, String),
}
