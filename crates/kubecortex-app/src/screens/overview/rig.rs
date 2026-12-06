//! Helpers for driving the Overview through the whole app, over the demo fixtures.
//!
//! provenance: the figures the tests expect come from the demo fixture's rows (hand-added in each
//! test) and from the mock's `overview` screen in `design/mock/index.html`.

pub(super) use crate::app::tests::wait_until;
pub(super) use crate::screens::kinds::rig::{H, go, open, see, shown};

use kubecortex_api::{FixtureBackend, Scenario, Step, fixture_epoch};
use kubecortex_core::{
    ContextId, ContextInfo, NamespacePhase, NamespaceRow, NodeReady, NodeRow, NodeUsage,
    ResultScope,
};
use std::time::Duration;

/// A context named `lab`.
pub(super) fn info() -> ContextInfo {
    ContextInfo {
        id: ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    }
}

/// A node with nothing but a name and a readiness, 4000 m CPU and 16 GiB allocatable.
pub(super) fn node(name: &str, ready: NodeReady) -> NodeRow {
    NodeRow {
        name: name.to_owned(),
        ready,
        roles: Vec::new(),
        unschedulable: false,
        kubelet_version: None,
        internal_ip: None,
        zone: None,
        allocatable_pods: None,
        allocatable_cpu_millis: Some(4000),
        allocatable_memory_bytes: Some(16 * 1024 * 1024 * 1024),
        taints: Vec::new(),
        pressures: Vec::new(),
        conditions: Vec::new(),
        created: fixture_epoch().checked_sub(Duration::from_hours(1)),
    }
}

/// A usage figure sampled 30 s before the fixture epoch (23:59:30).
pub(super) fn usage(name: &str, cpu_millis: u64, memory_bytes: u64) -> NodeUsage {
    NodeUsage {
        node: name.to_owned(),
        cpu_millis,
        memory_bytes,
        at: fixture_epoch() - Duration::from_secs(30),
    }
}

/// The one namespace of `lab`, live.
pub(super) fn namespaces() -> Vec<Step<NamespaceRow>> {
    vec![Step::Rows(
        vec![NamespaceRow {
            name: "web".to_owned(),
            phase: NamespacePhase::Active,
            created: fixture_epoch().checked_sub(Duration::from_hours(48)),
        }],
        ResultScope::Complete,
    )]
}

/// One context `lab` with these nodes and metrics; everything else the default (unsupported).
pub(super) fn lab(nodes: Vec<NodeRow>, metrics: Option<Vec<NodeUsage>>) -> FixtureBackend {
    let scenario = Scenario {
        namespaces: namespaces(),
        nodes: vec![Step::Rows(nodes, ResultScope::Complete)],
        metrics,
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info(), scenario)])
}
