//! The scaling reads on the real backend (Wave 11): one `scaling_inputs` read that gathers what
//! `kubecortex_core::scaling_chain`, `scaling_home` and the action builders need. Reading and parsing
//! only: every link and every word is decided in `kubecortex-core` (rules A1, C5).

mod cluster;
mod custom;
mod hpa;
mod owners;

use super::classify::query_error;
use super::reads::read_value;
use crate::backend::BoxFuture;
use kubecortex_core::{ContextId, QueryResult, ScalingInputs};
use kubecortex_kube::client_cache::ClientCache;
use std::sync::Arc;

/// The trait method of the real backend, expanded inside `impl ClusterBackend for
/// KubeBackend` so `mod.rs` gains one line.
macro_rules! scaling_kube_methods {
    () => {
        fn scaling_inputs(
            &self,
            context: &kubecortex_core::ContextId,
        ) -> $crate::backend::BoxFuture<kubecortex_core::QueryResult<kubecortex_core::ScalingInputs>> {
            scaling::scaling_inputs(std::sync::Arc::clone(&self.cache), context)
        }
    };
}

/// Reads everything the scaling views need from `context`.
pub(super) fn scaling_inputs(
    cache: Arc<ClientCache>,
    context: &ContextId,
) -> BoxFuture<QueryResult<ScalingInputs>> {
    let context = context.clone();
    Box::pin(async move {
        let shown = cluster::target(&context, "Deployment");
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&shown, &message)),
        };
        let workloads = match cluster::workloads(&client).await {
            Ok(w) => w,
            Err(e) => return QueryResult::Error(e.to_query_error(&shown)),
        };
        let pending = match cluster::pending_pods(&client, &context).await {
            Ok(p) => p,
            Err(e) => {
                return QueryResult::Error(e.to_query_error(&cluster::target(&context, "Pod")));
            }
        };
        let (hpas, vpas, keda, karpenter, events) = tokio::join!(
            cluster::hpas(&client, &context),
            custom::vpas(&client, &context),
            custom::keda(&client, &context),
            custom::karpenter(&client, &context),
            cluster::pod_events(&client, &context, &pending),
        );
        read_value(ScalingInputs {
            workloads,
            hpas,
            vpas,
            keda,
            karpenter,
            pending,
            events,
        })
    })
}
