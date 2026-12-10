//! The Best practice read (Wave 39, IR-13): what the checks need of each Deployment,
//! `StatefulSet` and `DaemonSet` pod template, and of the disruption budgets' selectors. Only the
//! fields the checks name are kept: no environment value, command, argument or volume content
//! leaves this module (rule D7). A kind that cannot be listed is named; a budget list that cannot
//! be read makes only the budget check unsupported.

use super::kube_error::CallError;
use super::references::{api_of, failure, pages};
use crate::backend::BoxFuture;
use kubecortex_core::{
    BudgetSelector, CheckInputs, CheckedKind, ContainerFacts, ContextId, LabelSelector, QueryError,
    QueryErrorKind, QueryResult, ReadScope, Requirement, ResultScope, Target, WorkloadFacts,
    WorkloadId,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, Deployment, StatefulSet};
use kubecortex_kube::k8s_openapi::api::core::v1::{Container, PodSpec, PodTemplateSpec};
use kubecortex_kube::k8s_openapi::api::policy::v1::PodDisruptionBudget;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::LabelSelector as KubeSelector;
use std::sync::Arc;

fn container(c: &Container, init: bool) -> ContainerFacts {
    let resources = c.resources.as_ref();
    let has = |map: Option<&std::collections::BTreeMap<String, _>>, key: &str| {
        map.is_some_and(|m| m.contains_key(key))
    };
    let limits = resources.and_then(|r| r.limits.as_ref());
    let requests = resources.and_then(|r| r.requests.as_ref());
    let ctx = c.security_context.as_ref();
    ContainerFacts {
        name: c.name.clone(),
        init,
        image: c.image.clone().unwrap_or_default(),
        has_readiness_probe: c.readiness_probe.is_some(),
        has_memory_limit: has(limits, "memory"),
        has_cpu_request: has(requests, "cpu"),
        has_memory_request: has(requests, "memory"),
        run_as_non_root: ctx.and_then(|s| s.run_as_non_root),
        run_as_user: ctx.and_then(|s| s.run_as_user),
        allow_privilege_escalation: ctx.and_then(|s| s.allow_privilege_escalation),
        privileged: ctx.and_then(|s| s.privileged),
    }
}

fn facts_of_spec(
    id: WorkloadId,
    replicas: Option<i32>,
    template: &PodTemplateSpec,
) -> WorkloadFacts {
    let empty = PodSpec::default();
    let spec = template.spec.as_ref().unwrap_or(&empty);
    let mut containers: Vec<ContainerFacts> = spec
        .containers
        .iter()
        .map(|c| container(c, false))
        .collect();
    containers.extend(
        spec.init_containers
            .iter()
            .flatten()
            .map(|c| container(c, true)),
    );
    let pod_ctx = spec.security_context.as_ref();
    WorkloadFacts {
        id,
        replicas,
        labels: template
            .metadata
            .as_ref()
            .and_then(|m| m.labels.clone())
            .unwrap_or_default(),
        pod_run_as_non_root: pod_ctx.and_then(|c| c.run_as_non_root),
        pod_run_as_user: pod_ctx.and_then(|c| c.run_as_user),
        host_network: spec.host_network == Some(true),
        host_pid: spec.host_pid == Some(true),
        host_ipc: spec.host_ipc == Some(true),
        host_path: spec.volumes.iter().flatten().any(|v| v.host_path.is_some()),
        containers,
    }
}

fn id_of(
    kind: CheckedKind,
    meta: &kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta,
) -> Option<WorkloadId> {
    Some(WorkloadId {
        kind,
        namespace: meta.namespace.clone()?,
        name: meta.name.clone()?,
    })
}

/// A budget's selector. An operator this app does not know is an error, never a guess.
pub(super) fn selector_of(selector: &KubeSelector) -> Result<LabelSelector, String> {
    let mut expressions = Vec::new();
    for e in selector.match_expressions.iter().flatten() {
        let values = e.values.clone().unwrap_or_default();
        expressions.push(match e.operator.as_str() {
            "In" => Requirement::In(e.key.clone(), values),
            "NotIn" => Requirement::NotIn(e.key.clone(), values),
            "Exists" => Requirement::Exists(e.key.clone()),
            "DoesNotExist" => Requirement::DoesNotExist(e.key.clone()),
            other => return Err(format!("the selector operator \"{other}\" is not known")),
        });
    }
    Ok(LabelSelector {
        labels: selector.match_labels.clone().unwrap_or_default(),
        expressions,
    })
}

fn budgets_of(list: &[PodDisruptionBudget]) -> Result<Vec<BudgetSelector>, String> {
    let mut out = Vec::new();
    for b in list {
        let (Some(namespace), Some(name)) = (b.metadata.namespace.clone(), b.metadata.name.clone())
        else {
            continue;
        };
        let selector = match b.spec.as_ref().and_then(|s| s.selector.as_ref()) {
            None => None,
            Some(s) => {
                Some(selector_of(s).map_err(|why| format!("budget {namespace}/{name}: {why}"))?)
            }
        };
        out.push(BudgetSelector {
            namespace,
            name,
            selector,
        });
    }
    out.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    Ok(out)
}

type Listed = Result<Vec<WorkloadFacts>, CallError>;

async fn deployments(client: kubecortex_kube::kube::Client, scope: ReadScope) -> Listed {
    Ok(pages(api_of::<Deployment>(&client, &scope))
        .await?
        .iter()
        .filter_map(|d| {
            let id = id_of(CheckedKind::Deployment, &d.metadata)?;
            let spec = d.spec.as_ref()?;
            Some(facts_of_spec(id, spec.replicas, &spec.template))
        })
        .collect())
}

async fn stateful_sets(client: kubecortex_kube::kube::Client, scope: ReadScope) -> Listed {
    Ok(pages(api_of::<StatefulSet>(&client, &scope))
        .await?
        .iter()
        .filter_map(|d| {
            let id = id_of(CheckedKind::StatefulSet, &d.metadata)?;
            let spec = d.spec.as_ref()?;
            Some(facts_of_spec(id, spec.replicas, &spec.template))
        })
        .collect())
}

async fn daemon_sets(client: kubecortex_kube::kube::Client, scope: ReadScope) -> Listed {
    Ok(pages(api_of::<DaemonSet>(&client, &scope))
        .await?
        .iter()
        .filter_map(|d| {
            let id = id_of(CheckedKind::DaemonSet, &d.metadata)?;
            let spec = d.spec.as_ref()?;
            Some(facts_of_spec(id, None, &spec.template))
        })
        .collect())
}

/// The inputs of the Best practice checks for `scope`.
pub(super) fn check_inputs(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<CheckInputs>> {
    Box::pin(async move {
        let client = match cache.get(&context.0).await {
            Ok(c) => c,
            Err(message) => {
                return QueryResult::Error(QueryError {
                    kind: QueryErrorKind::ConnectionFailed,
                    target: Target {
                        context,
                        namespace: None,
                        kind: "workloads".to_owned(),
                        name: None,
                    },
                    message,
                });
            }
        };
        let (d, s, ds, pdb) = futures::join!(
            deployments(client.clone(), scope.clone()),
            stateful_sets(client.clone(), scope.clone()),
            daemon_sets(client.clone(), scope.clone()),
            pages(api_of::<PodDisruptionBudget>(&client, &scope)),
        );
        let (mut workloads, mut failed) = (Vec::new(), Vec::new());
        for (kind, read) in [("Deployment", d), ("StatefulSet", s), ("DaemonSet", ds)] {
            match read {
                Ok(found) => workloads.extend(found),
                Err(e) => failed.push(failure(&e, kind, &scope)),
            }
        }
        if failed.len() == 3 {
            return QueryResult::Unsupported {
                reason: format!("no workload kind could be listed ({})", failed.join("; ")),
            };
        }
        let budgets = match pdb {
            Ok(list) => budgets_of(&list),
            Err(e) => Err(failure(&e, "PodDisruptionBudget", &scope)),
        };
        failed.sort();
        let scope = if failed.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing: failed }
        };
        super::reads::read_scoped(CheckInputs { workloads, budgets }, scope)
    })
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived`. Field names are the Kubernetes API's (Pod, Container, `SecurityContext`,
    //! `PodSecurityContext`, `LabelSelector`; <https://kubernetes.io/docs/reference/kubernetes-api/>).
    //! The templates are hand-written JSON with sentinel env values that must not appear in the facts.
    use super::*;
    use kubecortex_kube::k8s_openapi::serde_json::json;

    fn template(value: serde_json::Value) -> PodTemplateSpec {
        serde_json::from_value(value).unwrap()
    }

    fn id() -> WorkloadId {
        WorkloadId {
            kind: CheckedKind::Deployment,
            namespace: "shop".into(),
            name: "web".into(),
        }
    }

    #[test]
    fn the_facts_hold_what_the_checks_name_and_no_env_value() {
        let t = template(json!({
            "metadata": {"labels": {"app": "web"}},
            "spec": {
                "securityContext": {"runAsNonRoot": true, "runAsUser": 1000},
                "hostNetwork": true,
                "volumes": [{"name": "h", "hostPath": {"path": "/var/log"}}],
                "initContainers": [{"name": "setup", "image": "busybox:1.36"}],
                "containers": [{
                    "name": "app", "image": "web:latest",
                    "env": [{"name": "TOKEN", "value": "SENTINEL-ENV-VALUE"}],
                    "readinessProbe": {"httpGet": {"path": "/", "port": 80}},
                    "resources": {"limits": {"memory": "1Gi"}, "requests": {"cpu": "100m"}},
                    "securityContext": {"allowPrivilegeEscalation": false, "privileged": true}
                }]
            }
        }));
        let f = facts_of_spec(id(), Some(2), &t);
        assert_eq!(f.replicas, Some(2));
        assert_eq!(f.labels["app"], "web");
        assert_eq!(f.pod_run_as_non_root, Some(true));
        assert_eq!(f.pod_run_as_user, Some(1000));
        assert!(f.host_network && !f.host_pid && f.host_path);
        assert_eq!(f.containers.len(), 2);
        let app = &f.containers[0];
        assert!(app.has_readiness_probe && app.has_memory_limit && app.has_cpu_request);
        assert!(!app.has_memory_request);
        assert_eq!(app.allow_privilege_escalation, Some(false));
        assert_eq!(app.privileged, Some(true));
        assert!(f.containers[1].init);
        assert!(!format!("{f:?}").contains("SENTINEL-ENV-VALUE"));
    }

    #[test]
    fn a_selector_converts_and_an_unknown_operator_is_an_error() {
        let s: KubeSelector = serde_json::from_value(json!({
            "matchLabels": {"app": "web"},
            "matchExpressions": [{"key": "tier", "operator": "NotIn", "values": ["db"]},
                                 {"key": "x", "operator": "Exists"}]
        }))
        .unwrap();
        let got = selector_of(&s).unwrap();
        assert_eq!(got.labels["app"], "web");
        assert_eq!(got.expressions.len(), 2);
        let bad: KubeSelector = serde_json::from_value(json!({
            "matchExpressions": [{"key": "x", "operator": "Gt", "values": ["1"]}]
        }))
        .unwrap();
        assert!(selector_of(&bad).is_err());
    }
}
