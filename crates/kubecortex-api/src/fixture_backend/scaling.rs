//! The fixture's Wave 11 read: the scaling inputs of a context, and the resource versions the
//! gated patches bind to. Fictional (rule E7): `checkout` and `payments` namespaces of
//! `staging-eu`. Nothing here claims to be observed cluster behaviour.

use super::{target, unknown_context_error};
use crate::backend::BoxFuture;
use kubecortex_core::{ContextId, QueryResult, ScalingInputs};

#[path = "scaling_data.rs"]
mod data;
pub use data::mock_inputs;

/// What one context shows of the scaling tools.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScalingScenario {
    /// What `scaling_inputs` answers; `None` is unsupported (no script).
    pub inputs: Option<ScalingInputs>,
}

/// The trait method of the fixture backend, expanded inside `impl ClusterBackend for
/// FixtureBackend` so `fixture_backend.rs` gains one line.
macro_rules! scaling_fixture_methods {
    () => {
        fn scaling_inputs(
            &self,
            context: &kubecortex_core::ContextId,
        ) -> $crate::backend::BoxFuture<kubecortex_core::QueryResult<kubecortex_core::ScalingInputs>> {
            let read = scaling::answer(self.scenario(context), context);
            let hold = self.held();
            Box::pin(async move {
                if let Some(gate) = hold {
                    gate.opened().await;
                }
                read.await
            })
        }
    };
}

/// The answer for `context`: the scenario's inputs, `Unsupported` without a script, an error for
/// a context the fixture does not serve.
pub(super) fn answer(
    scenario: Option<&super::Scenario>,
    context: &ContextId,
) -> BoxFuture<QueryResult<ScalingInputs>> {
    let result = match scenario {
        None => QueryResult::Error(unknown_context_error(target(context, None, "Deployment"))),
        Some(s) => match &s.scaling.inputs {
            Some(inputs) => super::io::snapshot(inputs.clone()),
            None => QueryResult::Unsupported {
                reason: "the fixture has no script for scaling".to_owned(),
            },
        },
    };
    Box::pin(async move { result })
}

/// `(group, plural, namespace, name, resource version)` of every object a scaling action can
/// patch, so the fixture's gated patch binds to the versions the user was shown.
pub(super) fn versions(
    scenario: &ScalingScenario,
) -> Vec<(String, String, Option<String>, String, String)> {
    let Some(i) = &scenario.inputs else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for w in &i.workloads {
        out.push((
            w.workload.kind.group().to_owned(),
            w.workload.kind.plural().to_owned(),
            Some(w.workload.namespace.clone()),
            w.workload.name.clone(),
            w.resource_version.clone(),
        ));
    }
    if let Some(k) = i.keda.value() {
        for s in &k.scaled_objects {
            out.push((
                "keda.sh".into(),
                "scaledobjects".into(),
                Some(s.namespace.clone()),
                s.name.clone(),
                s.resource_version.clone(),
            ));
        }
    }
    if let Some(k) = i.karpenter.value() {
        for n in &k.nodes {
            out.push((
                String::new(),
                "nodes".into(),
                None,
                n.node.clone(),
                n.resource_version.clone(),
            ));
        }
        for c in &k.claims {
            out.push((
                "karpenter.sh".into(),
                "nodeclaims".into(),
                None,
                c.name.clone(),
                c.resource_version.clone(),
            ));
        }
    }
    out
}
