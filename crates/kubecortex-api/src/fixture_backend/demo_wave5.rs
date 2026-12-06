//! Wave 5 demo data for `staging-eu`: the Edit YAML object, scripted terminals, a leftover node
//! shell pod and the forwards' ready pods. Fictional (rule E7); the texts follow
//! `design/mock/index.html` (`yamlCode`, `SCREENS.terminals`, `FORWARDS`).

use super::{ExecScript, Scenario};
use kubecortex_core::{ContextId, NodeShellPod, ResourceKind};
use std::collections::BTreeMap;

/// The version the editor opens `payments-gateway` at (the mock's 884213).
pub(super) const OPENED_VERSION: &str = "884213";
/// The version the cluster has after it moved (the mock's 884297).
pub(super) const MOVED_VERSION: &str = "884297";

/// The Deployment as the editor shows it: the mock's document plus the `resourceVersion` the
/// editor needs and a Helm release annotation (so the Checks panel has an ownership row).
pub(super) fn payments_gateway_yaml(version: &str, replicas: u32, image_tag: &str) -> String {
    format!(
        "apiVersion: apps/v1\n\
         kind: Deployment\n\
         metadata:\n  \
           name: payments-gateway\n  \
           namespace: payments\n  \
           resourceVersion: \"{version}\"\n  \
           annotations:\n    \
             meta.helm.sh/release-name: payments-gateway\n  \
           labels:\n    \
             app: payments-gateway\n\
         spec:\n  \
           replicas: {replicas}\n  \
           template:\n    \
             spec:\n      \
               containers:\n        \
                 - name: gateway\n          \
                   image: registry.example.com/payments-gateway:{image_tag}\n          \
                   env:\n            \
                     - name: LEDGER_DB_HOST\n              \
                       value: ledger-db.example.com\n          \
                   resources:\n            \
                     requests: {{ cpu: 250m, memory: 256Mi }}\n            \
                     limits: {{ cpu: \"1\", memory: 512Mi }}\n          \
                   readinessProbe:\n            \
                     httpGet: {{ path: /healthz, port: 8080 }}\n          \
                   x-team-notes: kept\n"
    )
}

/// The staging-eu nodes, as `demo_workloads::nodes` names them.
const NODE_NAMES: &[&str] = &[
    "ip-10-4-1-21.example.internal",
    "ip-10-4-2-57.example.internal",
    "ip-10-4-3-08.example.internal",
    "ip-10-4-1-90.example.internal",
];

fn node_yaml(name: &str, version: &str) -> String {
    format!(
        "apiVersion: v1\nkind: Node\nmetadata:\n  name: {name}\n  resourceVersion: \"{version}\"\n"
    )
}

fn wget_script(pod: &str, end_after: Option<usize>) -> ExecScript {
    ExecScript {
        greeting: "/app $ ".to_owned(),
        prompt: "/app $ ".to_owned(),
        replies: vec![(
            "wget -qO- localhost:8080/healthz".to_owned(),
            r#"{"status":"ok","db":"ok","payments":"degraded"}"#.to_owned(),
        )],
        end_after: end_after.map(|n| (n, format!("the pod {pod} was deleted"))),
        installed_shells: None,
        start_error: None,
    }
}

/// Adds the Wave 5 demo data to `staging-eu`'s scenario.
pub(super) fn add(scenario: &mut Scenario, context: &ContextId) {
    let deployment = |text: String| {
        (
            (
                ResourceKind::Deployment,
                Some("payments".to_owned()),
                "payments-gateway".to_owned(),
            ),
            text,
        )
    };
    scenario.objects.extend([deployment(payments_gateway_yaml(
        OPENED_VERSION,
        3,
        "7.0.0",
    ))]);
    scenario
        .objects_now
        .extend([deployment(payments_gateway_yaml(MOVED_VERSION, 4, "7.0.1"))]);
    for node in NODE_NAMES {
        scenario.objects.insert(
            (ResourceKind::Node, None, (*node).to_owned()),
            node_yaml(node, "52210"),
        );
    }
    let pod = "checkout-api-7d9f8c6b5-2xkqp";
    scenario.exec = BTreeMap::from([
        (
            ("checkout".to_owned(), pod.to_owned()),
            wget_script(pod, Some(2)),
        ),
        (
            (
                "payments".to_owned(),
                "payments-gateway-66b4d7c8f-lm5sd".to_owned(),
            ),
            wget_script("payments-gateway-66b4d7c8f-lm5sd", None),
        ),
    ]);
    scenario.leftover_node_shell_pods = vec![NodeShellPod {
        context: context.clone(),
        namespace: "kube-system".to_owned(),
        name: "lens-node-shell-ip-10-4-2-57".to_owned(),
        node: "ip-10-4-2-57.example.internal".to_owned(),
        created: Some(super::fixture_epoch()),
    }];
    // checkout-api: Service port 80 -> targetPort 8080 (the common mapping); metrics-relay: 9100.
    scenario.forward_service_ports = BTreeMap::from([
        (
            ("checkout".to_owned(), "checkout-api".to_owned()),
            BTreeMap::from([(80, 8080)]),
        ),
        (
            ("monitoring".to_owned(), "metrics-relay".to_owned()),
            BTreeMap::from([(80, 80), (9100, 9100)]),
        ),
    ]);
    scenario.forward_pods = BTreeMap::from([
        (
            ("checkout".to_owned(), "checkout-api".to_owned()),
            vec![pod.to_owned()],
        ),
        // The mock's Reconnecting row: the relay's pod restarted and none is ready yet.
        (
            ("monitoring".to_owned(), "metrics-relay".to_owned()),
            Vec::new(),
        ),
    ]);
}
