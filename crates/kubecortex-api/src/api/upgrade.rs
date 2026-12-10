//! The Upgrade check (Wave 39): the one-shot reads it works from and the report for a chosen
//! target. Each read is a value, an `Unsupported { reason }` or an error; none becomes an empty
//! list (rule A1). Disruption budgets and aggregated APIs are the same reads the Problems screen
//! makes, so the two screens cannot count differently.

use super::reads::stamp_snapshot;
use super::{Api, Ticket};
use kubecortex_core::sre::{ApiServiceState, BudgetState, Input};
use kubecortex_core::{
    ContextId, KubeVersion, NodeKubelet, QueryResult, ReadScope, ReleaseObjects, ResultScope,
    UpgradeInputs, UpgradeReport, check_upgrade,
};
use std::sync::Arc;

/// What the Upgrade check read. Each field is read or says why not.
#[derive(Debug, Clone)]
pub struct UpgradeReads {
    /// The server version text.
    pub server_version: Input<String>,
    /// Stored manifests of the Helm releases (`apiVersion` and kind only).
    pub manifests: Input<ReleaseObjects>,
    /// Each node's kubelet version.
    pub nodes: Input<NodeKubelet>,
    /// Disruption budgets.
    pub budgets: Input<BudgetState>,
    /// Aggregated APIs that are not available.
    pub api_services: Input<ApiServiceState>,
    /// What a partial read left out, one line each.
    pub partial: Vec<String>,
}

fn input<T>(what: &str, result: QueryResult<Vec<T>>, partial: &mut Vec<String>) -> Input<T> {
    match result {
        QueryResult::Value(snapshot) => {
            if let ResultScope::Partial { missing } = &snapshot.scope {
                partial.extend(missing.iter().map(|m| format!("{what}: {m}")));
            }
            Input::read(snapshot.value, snapshot.freshness)
        }
        QueryResult::Unsupported { reason } => Input::unsupported(reason),
        QueryResult::Error(e) => Input::unsupported(format!("{}: {}", e.kind, e.message)),
    }
}

impl Api {
    /// Reads what the Upgrade check works from. The answer is a snapshot taken when the reads
    /// finished.
    pub fn upgrade_reads(&self, context: &ContextId, scope: &ReadScope) -> Ticket<UpgradeReads> {
        let span = tracing::info_span!("upgrade_reads", context = %context);
        let b = &self.backend;
        let version = b.server_version(context);
        let manifests = b.helm_manifests(context, scope.clone());
        let nodes = b.kubelet_versions(context);
        let budgets = b.budgets(context, scope.clone());
        let aggregated = b.api_services(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            let (version, manifests, nodes, budgets, aggregated) =
                futures::join!(version, manifests, nodes, budgets, aggregated);
            let now = clock.as_ref();
            let mut partial = Vec::new();
            let server_version = input(
                "server version",
                match stamp_snapshot(version, now) {
                    QueryResult::Value(s) => QueryResult::Value(kubecortex_core::Snapshot {
                        value: vec![s.value],
                        freshness: s.freshness,
                        scope: s.scope,
                    }),
                    QueryResult::Unsupported { reason } => QueryResult::Unsupported { reason },
                    QueryResult::Error(e) => QueryResult::Error(e),
                },
                &mut partial,
            );
            UpgradeReads {
                server_version,
                manifests: input(
                    "Helm releases",
                    stamp_snapshot(manifests, now),
                    &mut partial,
                ),
                nodes: input("nodes", stamp_snapshot(nodes, now), &mut partial),
                budgets: input(
                    "disruption budgets",
                    stamp_snapshot(budgets, now),
                    &mut partial,
                ),
                api_services: input(
                    "aggregated APIs",
                    stamp_snapshot(aggregated, now),
                    &mut partial,
                ),
                partial,
            }
        })
    }

    /// The check for `target` over what was read. Pure: no call is made.
    pub fn upgrade_check(&self, target: KubeVersion, reads: &UpgradeReads) -> UpgradeReport {
        check_upgrade(
            target,
            &UpgradeInputs {
                server_version: reads.server_version.clone(),
                manifests: reads.manifests.clone(),
                nodes: reads.nodes.clone(),
                budgets: reads.budgets.clone(),
                api_services: reads.api_services.clone(),
                partial: reads.partial.clone(),
            },
        )
    }
}
