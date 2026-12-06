//! Drain: cordon, then evict through the Eviction subresource (rules A1, A4, A5; the decisions
//! are in `docs/plans/wave-3.md`).
//!
//! - Pods are never deleted directly and nothing is forced: an eviction the API server refuses
//!   (a `PodDisruptionBudget`, or anything else) leaves the pod where it is.
//! - The dry run is the cordon's dry run plus one eviction dry run per pod. Evictions carry no
//!   preconditions: kube-core 4.2.1 writes the Eviction body's `deleteOptions` under the key
//!   `delete_options` (`kube-core/src/subresource.rs`), which the API does not know, so options
//!   set there would be silently ignored. `dryRun` travels as a query parameter instead.
//! - Once the real cordon has succeeded, no path ends as `Failed` or `Conflict`: the node is
//!   cordoned, so whatever follows is a `Partial`.

use super::classify::query_error;
use super::drain_plan::{self, Answer, PodRef, Selection};
use super::kube_error::call;
use super::patch_actions::{Change, dry_run_result, patch_outcome, patch_params, read};
use crate::actions::target_of;
use futures::StreamExt;
use kubecortex_core::{ActionOutcome, DryRun, ObjectRef, QueryError, QueryErrorKind, Target};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::api::core::v1::{Node, Pod};
use kubecortex_kube::k8s_openapi::serde_json::Value;
use kubecortex_kube::kube::api::{EvictParams, ListParams, Patch, PostParams};
use kubecortex_kube::kube::{Api, Client};

/// How many eviction dry runs are in flight at once. Results keep the pods' order.
const DRY_RUN_CONCURRENCY: usize = 8;

fn failure(target: &Target, message: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: target.clone(),
        message,
    }
}

/// The options of an eviction call. `delete_options` stays `None` (see the module docs); a dry
/// run is `dryRun=All` on the URL.
pub(super) fn evict_params(dry_run: bool) -> EvictParams {
    EvictParams {
        delete_options: None,
        post_options: PostParams {
            dry_run,
            ..PostParams::default()
        },
    }
}

/// A node name goes into a field selector, so only DNS-subdomain characters are accepted.
fn selector_safe(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

/// The pods whose `spec.nodeName` is `node`, sorted into evictions and skips.
async fn pods_on(client: Client, node: &str, shown: &Target) -> Result<Selection, Box<QueryError>> {
    if !selector_safe(node) {
        return Err(Box::new(failure(
            shown,
            format!("{node:?} is not a node name the API can have; nothing was changed"),
        )));
    }
    let params = ListParams::default().fields(&format!("spec.nodeName={node}"));
    let list = call(Api::<Pod>::all(client).list(&params))
        .await
        .map_err(|e| Box::new(e.to_query_error(shown)))?;
    drain_plan::select(&list.items).map_err(|m| Box::new(failure(shown, m)))
}

/// One eviction, dry or real, and what the server said.
async fn evict_one(client: Client, pod: PodRef, dry_run: bool, shown: &Target) -> (PodRef, Answer) {
    let api = Api::<Pod>::namespaced(client, &pod.namespace);
    let result = call(api.evict(&pod.name, &evict_params(dry_run)))
        .await
        .map(|_| ());
    let answer = drain_plan::classify(result, shown);
    (pod, answer)
}

/// Dry-runs a drain: the cordon, then every evictable pod's eviction.
pub(super) async fn prepare(
    cache: &ClientCache,
    target: &ObjectRef,
) -> Result<(String, DryRun), Box<QueryError>> {
    let shown = target_of(target);
    let client = cache
        .get(&target.context.0)
        .await
        .map_err(|m| Box::new(query_error(&shown, &m)))?;
    let nodes = Api::<Node>::all(client.clone());
    let (current, version) = read(&nodes, &target.name, &shown, "node").await?;
    let body = Change::Unschedulable(true).body(&version);
    let cordon = call(nodes.patch(&target.name, &patch_params(true), &Patch::Merge(&body))).await;
    let after = match cordon {
        Ok(after) => after,
        Err(error) => {
            let dry_run = dry_run_result(&shown, Err(error))?;
            return Ok((version, dry_run));
        }
    };
    let unschedulable =
        |node: &Node| node.spec.as_ref().and_then(|s| s.unschedulable) == Some(true);
    if !unschedulable(&after) {
        let reason = format!(
            "the server's dry run response does not show node {} cordoned",
            target.name
        );
        return Ok((version, DryRun::NotOffered { reason }));
    }
    let selection = pods_on(client.clone(), &target.name, &shown).await?;
    let answers: Vec<(PodRef, Answer)> = futures::stream::iter(selection.evict.clone())
        .map(|pod| evict_one(client.clone(), pod, true, &shown))
        .buffered(DRY_RUN_CONCURRENCY)
        .collect()
        .await;
    let dry_run = match drain_plan::fold_preview(answers) {
        Ok(preview) => DryRun::Accepted {
            summary: drain_plan::dry_run_summary(
                &target.name,
                unschedulable(&current),
                &selection,
                &preview,
            ),
        },
        Err(stop) => stop.into_dry_run()?,
    };
    Ok((version, dry_run))
}

/// A partial outcome for a drain that cordoned the node and then could not go on.
fn cordoned_only(node: &str, why: &str) -> ActionOutcome {
    ActionOutcome::Partial {
        done: format!("Node {node} is cordoned and stays cordoned. No pod was evicted"),
        remaining: vec![format!("every pod on the node: {why}")],
    }
}

/// Cordons the node (bound to `resource_version`), then evicts its pods one at a time in
/// sorted order, with no retry and no waiting.
pub(super) async fn execute(
    cache: &ClientCache,
    target: &ObjectRef,
    resource_version: &str,
) -> ActionOutcome {
    let shown = target_of(target);
    if resource_version.is_empty() {
        // Without a version the cordon would be unconditional (rule A5).
        return ActionOutcome::Failed(failure(
            &shown,
            "no resource version was confirmed, so nothing was changed".to_owned(),
        ));
    }
    let client = match cache.get(&target.context.0).await {
        Ok(client) => client,
        Err(m) => return ActionOutcome::Failed(query_error(&shown, &m)),
    };
    let body: Value = Change::Unschedulable(true).body(resource_version);
    let nodes = Api::<Node>::all(client.clone());
    let cordon = call(nodes.patch(&target.name, &patch_params(false), &Patch::Merge(&body)))
        .await
        .map(|_| ());
    if let Err(error) = cordon {
        // Not cordoned (or not known to be): nothing else was attempted.
        return patch_outcome(
            &shown,
            "node",
            &target.name,
            resource_version,
            Err(error),
            String::new(),
        );
    }
    evict_all(client, &target.name, &shown).await
}

/// After a successful cordon: list, select and evict. Never `Failed` or `Conflict`.
async fn evict_all(client: Client, node: &str, shown: &Target) -> ActionOutcome {
    let selection = match pods_on(client.clone(), node, shown).await {
        Ok(selection) => selection,
        Err(error) => {
            let why = format!(
                "the pods on the node could not be listed: {}",
                error.message
            );
            return cordoned_only(node, &why);
        }
    };
    let mut answers = Vec::with_capacity(selection.evict.len());
    for pod in selection.evict {
        answers.push(evict_one(client.clone(), pod, false, shown).await);
    }
    drain_plan::outcome(node, &selection.skipped, answers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_kube::kube::core::Request;

    #[test]
    fn an_eviction_dry_run_is_dry_run_all_on_the_url_and_sends_no_delete_options() {
        // provenance: derived from kube-core 4.2.1 `Request::evict` (builds `.../eviction?` with
        // `PostParams::populate_qp`, and a body `{"delete_options": ..., "metadata": {"name"}}`)
        // and the Kubernetes API reference (policy/v1 Eviction; common parameter `dryRun=All`).
        // The request is built, not sent. That the server honours dryRun on an Eviction is
        // `pending` (wave-3.md "Unverified").
        let request = Request::new("/api/v1/namespaces/shop/pods");
        let dry = request
            .evict("web-1", &evict_params(true))
            .expect("request");
        let real = request
            .evict("web-1", &evict_params(false))
            .expect("request");
        let dry_uri = dry.uri().to_string();
        assert!(
            dry_uri.starts_with("/api/v1/namespaces/shop/pods/web-1/eviction?"),
            "{dry_uri}"
        );
        assert!(dry_uri.contains("dryRun=All"), "{dry_uri}");
        assert!(!real.uri().to_string().contains("dryRun"));
        for request in [&dry, &real] {
            let body: Value =
                kubecortex_kube::k8s_openapi::serde_json::from_slice(request.body()).expect("json");
            assert_eq!(body["metadata"]["name"], "web-1");
            assert_eq!(body["delete_options"], Value::Null);
        }
    }

    #[test]
    fn only_dns_subdomain_characters_reach_the_field_selector() {
        // provenance: derived from the Kubernetes naming rules (node names are DNS subdomains)
        // and the field-selector grammar, where `,` separates and `=` and `!` are operators.
        assert!(selector_safe("node-a.example.com"));
        for bad in ["", "a,spec.nodeName=b", "a=b", "a!=b", "a b"] {
            assert!(!selector_safe(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_cordoned_drain_that_could_not_go_on_is_partial_and_says_so() {
        let ActionOutcome::Partial { done, remaining } = cordoned_only("node-a", "boom") else {
            panic!("expected Partial");
        };
        assert!(
            done.contains("stays cordoned") && done.contains("No pod was evicted"),
            "{done}"
        );
        assert_eq!(remaining, ["every pod on the node: boom"]);
    }
}
