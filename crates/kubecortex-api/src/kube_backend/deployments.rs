//! The deployment watch: raw `apps/v1` Deployments as [`DeploymentRow`]s (rules A1, A7, A8).
//!
//! KubeCortex's `DeploymentSummary` carries no conditions, images or strategy, so this module
//! watches the objects themselves (see `raw_watch`).

use super::convert::{RowError, system_time};
use super::raw_watch::{Converted, Key, run};
use crate::backend::{BoxFuture, WatchSink};
use kubecortex_core::{
    ConditionStatus, ContextId, DeploymentCondition, DeploymentRow, DeploymentStrategy, ReadScope,
    RolloutState, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::apps::v1::{
    Deployment, DeploymentCondition as KubeCondition, DeploymentStrategy as KubeStrategy,
};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kubecortex_kube::kube::Api;
use std::sync::Arc;
use std::time::SystemTime;

pub(super) fn watch_deployments(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: &ReadScope,
    sink: WatchSink<DeploymentRow>,
) -> BoxFuture {
    let namespace = match scope {
        ReadScope::All => None,
        ReadScope::One(ns) => Some(ns.clone()),
    };
    let target = Target {
        context: context.clone(),
        namespace: namespace.clone(),
        kind: "Deployment".to_owned(),
        name: None,
    };
    Box::pin(async move {
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => {
                sink.failed(super::classify::query_error(&target, &message));
                return;
            }
        };
        let api: Api<Deployment> = match namespace {
            Some(ns) => Api::namespaced(client, &ns),
            None => Api::all(client),
        };
        run(api, convert, target, sink).await;
    })
}

/// A deployment's key and row; a deployment that cannot be converted exactly carries its error.
pub(super) fn convert(deployment: &Deployment) -> Converted<DeploymentRow> {
    let namespace = deployment.metadata.namespace.clone().unwrap_or_default();
    let name = deployment.metadata.name.clone().unwrap_or_default();
    let key: Key = (namespace.clone(), name.clone());
    let row = deployment_row(deployment).map_err(|problem| RowError {
        kind: "Deployment",
        name: format!("{namespace}/{name}"),
        problem,
    });
    (key, row)
}

fn count(value: Option<i32>, what: &str) -> Result<u32, String> {
    // The API omits a zero count (`omitempty`), so an absent status count is 0.
    let n = value.unwrap_or(0);
    u32::try_from(n).map_err(|_| format!("{what} {n} is negative"))
}

fn int_or_string(value: Option<&IntOrString>, what: &str) -> Result<String, String> {
    match value {
        Some(IntOrString::Int(n)) => Ok(n.to_string()),
        Some(IntOrString::String(s)) => Ok(s.clone()),
        None => Err(format!("{what} is missing")),
    }
}

fn strategy(strategy: Option<&KubeStrategy>) -> Result<DeploymentStrategy, String> {
    let strategy = strategy.ok_or("strategy is missing")?;
    match strategy.type_.as_deref() {
        Some("RollingUpdate") => {
            let rolling = strategy
                .rolling_update
                .as_ref()
                .ok_or("RollingUpdate strategy has no rollingUpdate settings")?;
            Ok(DeploymentStrategy::RollingUpdate {
                max_surge: int_or_string(rolling.max_surge.as_ref(), "maxSurge")?,
                max_unavailable: int_or_string(rolling.max_unavailable.as_ref(), "maxUnavailable")?,
            })
        }
        Some("Recreate") => Ok(DeploymentStrategy::Recreate),
        Some(other) => Ok(DeploymentStrategy::Other(other.to_owned())),
        None => Err("strategy has no type".to_owned()),
    }
}

fn time(value: Option<&Time>, what: &str) -> Result<Option<SystemTime>, String> {
    match value {
        None => Ok(None),
        Some(Time(ts)) => system_time(*ts)
            .map(Some)
            .ok_or_else(|| format!("{what} {ts} is not a usable time")),
    }
}

fn condition(c: &KubeCondition) -> Result<DeploymentCondition, String> {
    Ok(DeploymentCondition {
        kind: c.type_.clone(),
        status: match c.status.as_str() {
            "True" => ConditionStatus::True,
            "False" => ConditionStatus::False,
            "Unknown" => ConditionStatus::Unknown,
            other => ConditionStatus::Other(other.to_owned()),
        },
        reason: c.reason.clone().unwrap_or_default(),
        message: c.message.clone().unwrap_or_default(),
        last_transition: time(c.last_transition_time.as_ref(), "condition transition time")?,
    })
}

/// The row for one deployment. The error is the problem, without the object's name (the caller
/// adds it).
pub(super) fn deployment_row(deployment: &Deployment) -> Result<DeploymentRow, String> {
    let name = deployment.metadata.name.clone().ok_or("it has no name")?;
    let namespace = deployment
        .metadata
        .namespace
        .clone()
        .ok_or("it has no namespace")?;
    let spec = deployment.spec.as_ref().ok_or("it has no spec")?;
    let status = deployment.status.as_ref();
    // `spec.replicas` "Defaults to 1" (Deployment v1 reference), so absent means 1.
    let desired = u32::try_from(spec.replicas.unwrap_or(1))
        .map_err(|_| "spec.replicas is negative".to_owned())?;
    let conditions = status
        .and_then(|s| s.conditions.as_ref())
        .map(|list| list.iter().map(condition).collect::<Result<Vec<_>, _>>())
        .transpose()?
        .unwrap_or_default();
    let images = spec.template.spec.as_ref().map_or_default(|pod| {
        pod.containers
            .iter()
            .filter_map(|c| c.image.clone())
            .collect()
    });
    Ok(DeploymentRow {
        namespace,
        name,
        desired,
        ready: count(status.and_then(|s| s.ready_replicas), "readyReplicas")?,
        updated: count(status.and_then(|s| s.updated_replicas), "updatedReplicas")?,
        available: count(
            status.and_then(|s| s.available_replicas),
            "availableReplicas",
        )?,
        rollout: RolloutState::from_conditions(&conditions),
        paused: spec.paused.unwrap_or(false),
        strategy: strategy(spec.strategy.as_ref())?,
        images,
        conditions,
        created: time(
            deployment.metadata.creation_timestamp.as_ref(),
            "creation time",
        )?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_kube::k8s_openapi::serde_json::{Value, from_value, json};
    use std::time::{Duration, UNIX_EPOCH};

    // provenance of every fixture here: derived from the Kubernetes API reference for apps/v1
    // Deployment (https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/
    // deployment-v1/), via the field docs of k8s-openapi 0.28 (generated from the same API
    // spec; read offline 2026-11-29, the web page itself was not re-fetched). Names and images
    // are fictional. Times: 2026-01-02T03:04:05Z is 1_767_323_045 s after the epoch (hand
    // derivation in `convert.rs`).
    fn deployment_json() -> Value {
        json!({
            "apiVersion": "apps/v1",
            "kind": "Deployment",
            "metadata": {
                "name": "checkout-api", "namespace": "shop",
                "creationTimestamp": "2026-01-02T03:04:05Z"
            },
            "spec": {
                "replicas": 3,
                "paused": true,
                "strategy": {
                    "type": "RollingUpdate",
                    "rollingUpdate": {"maxSurge": "25%", "maxUnavailable": 1}
                },
                "selector": {"matchLabels": {"app": "checkout-api"}},
                "template": {"spec": {
                    "initContainers": [{"name": "migrate", "image": "registry.example.com/migrate:1"}],
                    "containers": [
                        {"name": "api", "image": "registry.example.com/checkout-api:1.4.2"},
                        {"name": "proxy", "image": "registry.example.com/proxy:0.9"}
                    ]
                }}
            },
            "status": {
                "replicas": 4, "readyReplicas": 2, "updatedReplicas": 3,
                "conditions": [
                    {"type": "Available", "status": "True", "reason": "MinimumReplicasAvailable",
                     "lastTransitionTime": "2026-01-02T03:04:05Z"},
                    {"type": "Progressing", "status": "False",
                     "reason": "ProgressDeadlineExceeded", "message": "ReplicaSet has timed out"},
                    {"type": "Odd", "status": "Maybe"}
                ]
            }
        })
    }

    fn row(json: Value) -> Result<DeploymentRow, RowError> {
        convert(&from_value::<Deployment>(json).expect("fixture is a Deployment")).1
    }

    #[test]
    fn every_field_is_read_from_the_object() {
        let r = row(deployment_json()).expect("row");
        assert_eq!(
            (r.namespace.as_str(), r.name.as_str()),
            ("shop", "checkout-api")
        );
        // `availableReplicas` is absent: the API omits zero counts, so it reads 0.
        assert_eq!((r.desired, r.ready, r.updated, r.available), (3, 2, 3, 0));
        assert!(r.paused);
        assert_eq!(
            r.strategy,
            DeploymentStrategy::RollingUpdate {
                max_surge: "25%".to_owned(),
                max_unavailable: "1".to_owned()
            }
        );
        // App containers only, in spec order: the init container is not an image the
        // deployment runs.
        assert_eq!(
            r.images,
            [
                "registry.example.com/checkout-api:1.4.2",
                "registry.example.com/proxy:0.9"
            ]
        );
        assert_eq!(
            r.created,
            Some(UNIX_EPOCH + Duration::from_secs(1_767_323_045))
        );
    }

    #[test]
    fn conditions_are_kept_and_the_rollout_comes_from_them() {
        let r = row(deployment_json()).expect("row");
        assert_eq!(r.rollout, RolloutState::Stalled);
        let kinds: Vec<(&str, &ConditionStatus)> = r
            .conditions
            .iter()
            .map(|c| (c.kind.as_str(), &c.status))
            .collect();
        assert_eq!(
            kinds,
            [
                ("Available", &ConditionStatus::True),
                ("Progressing", &ConditionStatus::False),
                ("Odd", &ConditionStatus::Other("Maybe".to_owned())),
            ]
        );
        assert_eq!(
            r.conditions[0].last_transition,
            Some(UNIX_EPOCH + Duration::from_secs(1_767_323_045))
        );
        assert_eq!(r.conditions[1].last_transition, None);
        assert_eq!(r.conditions[1].message, "ReplicaSet has timed out");
    }

    #[test]
    fn strategies_keep_unknown_types_and_recreate_has_no_settings() {
        let mut j = deployment_json();
        j["spec"]["strategy"] = json!({"type": "Recreate"});
        assert_eq!(
            row(j.clone()).expect("row").strategy,
            DeploymentStrategy::Recreate
        );
        j["spec"]["strategy"] = json!({"type": "BlueGreen"});
        assert_eq!(
            row(j).expect("row").strategy,
            DeploymentStrategy::Other("BlueGreen".to_owned())
        );
    }

    #[test]
    fn absent_replicas_default_to_one_and_a_bare_object_has_no_conditions() {
        // "Number of desired pods ... Defaults to 1." (DeploymentSpec.replicas).
        let mut j = deployment_json();
        j["spec"].as_object_mut().expect("spec").remove("replicas");
        j.as_object_mut().expect("obj").remove("status");
        let r = row(j).expect("row");
        assert_eq!((r.desired, r.ready), (1, 0));
        assert_eq!(r.rollout, RolloutState::Unknown);
        assert_eq!(r.conditions.len(), 0);
    }

    #[test]
    fn data_that_cannot_be_read_exactly_fails_naming_the_deployment() {
        let mut j = deployment_json();
        j["spec"]["replicas"] = json!(-1);
        let e = row(j).expect_err("must fail");
        assert_eq!(e.name, "shop/checkout-api");
        assert!(e.problem.contains("spec.replicas is negative"), "{e}");
        let mut j = deployment_json();
        j["status"]["readyReplicas"] = json!(-2);
        assert!(
            row(j)
                .expect_err("fail")
                .problem
                .contains("readyReplicas -2")
        );
        let mut j = deployment_json();
        j["spec"].as_object_mut().expect("spec").remove("strategy");
        assert!(row(j).expect_err("fail").problem.contains("strategy"));
        let mut j = deployment_json();
        j["spec"]["strategy"]["rollingUpdate"] = json!({"maxSurge": 1});
        assert!(row(j).expect_err("fail").problem.contains("maxUnavailable"));
        let mut j = deployment_json();
        j["status"]["conditions"][0]["lastTransitionTime"] = json!("1969-12-31T23:59:59Z");
        assert!(
            row(j)
                .expect_err("fail")
                .problem
                .contains("not a usable time")
        );
    }

    #[test]
    fn the_key_is_namespace_then_name() {
        let d: Deployment = from_value(deployment_json()).expect("deployment");
        assert_eq!(
            convert(&d).0,
            ("shop".to_owned(), "checkout-api".to_owned())
        );
    }
}
