//! The extra data a scenario holds so every assistant read has something to read: namespaces,
//! a Deployment, an event, a Secret, a `ConfigMap`, a pod's detail, and a pod on the other
//! context that the conversation's context must never see.
//!
//! All fictional (rules E7, H7): `example.com` hosts, made-up names and sizes.

use super::INJECTED_POD;
use kubecortex_api::{Scenario, Step};
use kubecortex_core::{
    Cell, ContainerDetail, ContainerState, DeploymentRow, DeploymentStrategy, EventRow, EventType,
    KindList, KindRow, NamespacePhase, NamespaceRow, PodDetail, PodPhase, PodRow, ReadyCount,
    ResourceKind, ResultScope, RolloutState, SecretKey, SecretRow,
};
use std::collections::BTreeMap;
use std::time::{Duration, UNIX_EPOCH};

/// A Secret that exists only on `prod-payments`.
pub(crate) const PROD_ONLY_SECRET: &str = "prod-only-secret";
/// A pod that exists only on `prod-payments`.
pub(crate) const PROD_ONLY_POD: &str = "prod-only-pod-7d9f";
/// The key sizes of `payments-gateway-db`, in bytes: written here, asserted by the tests.
pub(crate) const DB_KEYS: [(&str, u64); 3] = [("host", 24), ("user", 7), ("password", 19)];

fn at() -> Option<std::time::SystemTime> {
    UNIX_EPOCH.checked_add(Duration::from_hours(499_990))
}

fn secret(namespace: &str, name: &str, keys: &[(&str, u64)]) -> SecretRow {
    SecretRow {
        name: name.to_owned(),
        namespace: namespace.to_owned(),
        type_: "Opaque".to_owned(),
        keys: keys
            .iter()
            .map(|(k, n)| SecretKey {
                name: (*k).to_owned(),
                bytes: *n,
            })
            .collect(),
        created: at(),
    }
}

/// Adds the rows the reads need to `scenario`, for `context`.
#[allow(
    clippy::too_many_lines,
    reason = "a data table of fictional rows, one block per kind"
)]
pub(crate) fn seed(scenario: &mut Scenario, context: &str) {
    scenario.namespaces = vec![Step::Rows(
        ["payments", "checkout"]
            .iter()
            .map(|n| NamespaceRow {
                name: (*n).to_owned(),
                phase: NamespacePhase::Active,
                created: at(),
            })
            .collect(),
        ResultScope::Complete,
    )];
    scenario.deployments = vec![Step::Rows(
        vec![DeploymentRow {
            namespace: "payments".to_owned(),
            name: "payments-gateway".to_owned(),
            desired: 3,
            ready: 3,
            updated: 3,
            available: 3,
            rollout: RolloutState::Complete,
            paused: false,
            strategy: DeploymentStrategy::Recreate,
            images: vec!["registry.example.com/payments/gateway:7.0.0".to_owned()],
            conditions: Vec::new(),
            created: at(),
        }],
        ResultScope::Complete,
    )];
    scenario.nodes = vec![Step::Rows(Vec::new(), ResultScope::Complete)];
    scenario.events = vec![Step::Rows(
        vec![EventRow {
            namespace: "payments".to_owned(),
            involved: ("Pod".to_owned(), INJECTED_POD.to_owned()),
            event_type: EventType::Warning,
            reason: "BackOff".to_owned(),
            message: "Back-off restarting failed container".to_owned(),
            count: 3,
            first_seen: at(),
            last_seen: at(),
        }],
        ResultScope::Complete,
    )];
    let config_columns = KindList::ConfigMaps.columns();
    let cell = |column: &str, name: &str| match column {
        "Name" => Cell::Text(name.to_owned()),
        "Namespace" => Cell::Text("payments".to_owned()),
        "Keys" => Cell::Number(1),
        _ => Cell::None,
    };
    scenario.kinds = BTreeMap::from([
        (
            ResourceKind::ConfigMap,
            vec![Step::Rows(
                vec![KindRow {
                    kind: Some(ResourceKind::ConfigMap),
                    name: "payments-gateway-config".to_owned(),
                    namespace: Some("payments".to_owned()),
                    created: at(),
                    cells: config_columns
                        .iter()
                        .map(|c| cell(c, "payments-gateway-config"))
                        .collect(),
                }],
                ResultScope::Complete,
            )],
        ),
        (
            ResourceKind::NetworkPolicy,
            vec![Step::Rows(Vec::new(), ResultScope::Complete)],
        ),
    ]);
    let mut secrets = vec![secret("payments", "payments-gateway-db", &DB_KEYS)];
    if context == "prod-payments" {
        secrets.push(secret("payments", PROD_ONLY_SECRET, &[("k", 1)]));
    }
    scenario.secrets = vec![Step::Rows(secrets, ResultScope::Complete)];
    scenario.pod_details.insert(
        (
            "payments".to_owned(),
            "payments-gateway-66b4d7c8f-lm5sd".to_owned(),
        ),
        PodDetail {
            row: PodRow {
                namespace: "payments".to_owned(),
                name: "payments-gateway-66b4d7c8f-lm5sd".to_owned(),
                phase: PodPhase::Running,
                status: "Running".to_owned(),
                ready: ReadyCount { ready: 1, total: 1 },
                restarts: 0,
                node: Some("node-a".to_owned()),
                created: at(),
            },
            labels: BTreeMap::new(),
            annotations: BTreeMap::new(),
            containers: vec![ContainerDetail {
                name: "gateway".to_owned(),
                image: "registry.example.com/payments/gateway:7.0.0".to_owned(),
                ready: true,
                restarts: 0,
                state: ContainerState::Running { started: at() },
                last_termination: None,
            }],
            conditions: Vec::new(),
            owner: None,
            pod_ip: Some("10.0.0.5".to_owned()),
            qos_class: None,
            service_account: None,
        },
    );
    if context == "prod-payments"
        && let Some(Step::Rows(rows, _)) = scenario.pods.first_mut()
    {
        rows.push(PodRow {
            namespace: "payments".to_owned(),
            name: PROD_ONLY_POD.to_owned(),
            phase: PodPhase::Running,
            status: "Running".to_owned(),
            ready: ReadyCount { ready: 1, total: 1 },
            restarts: 0,
            node: Some("node-b".to_owned()),
            created: at(),
        });
    }
}
