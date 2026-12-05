//! Hooks only the crate's own tests use: read and replace a context's scenario.

use super::{FixtureBackend, Scenario, demo_wave5, wave6};
use kubecortex_core::ContextId;

impl FixtureBackend {
    /// A copy of `context`'s scenario, for a test to change and hand back.
    pub(crate) fn scenario_for_tests(&self, context: &str) -> Scenario {
        self.scenario(&ContextId(context.to_owned()))
            .cloned()
            .unwrap_or_default()
    }

    /// This backend with `context`'s scenario replaced.
    pub(crate) fn with_scenario_for_tests(mut self, context: &str, scenario: &Scenario) -> Self {
        for (info, current) in &mut self.contexts {
            if info.id.0 == context {
                *current = scenario.clone();
            }
        }
        self.w6 = wave6::Wave6::new(
            self.contexts
                .iter()
                .map(|(info, scenario)| (info.id.clone(), scenario.helm.clone()))
                .collect(),
        );
        self
    }
}

/// The demo's Deployment text, for tests that edit it.
pub(crate) fn payments_gateway_yaml_for_tests(version: &str, replicas: u32, tag: &str) -> String {
    demo_wave5::payments_gateway_yaml(version, replicas, tag)
}
