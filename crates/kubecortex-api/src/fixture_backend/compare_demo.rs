//! The demo's YAML for Compare (Wave 40): cart-worker (checkout-api's YAML is the workload
//! actions'), two Pods, two Services and two
//! `ConfigMap`s of `staging-eu`, each pair differing in the few fields the mock draws. Every name and
//! value is fictional (rule E7); no Secret appears here, a Secret is never read as YAML (rule D7).

use super::Scenario;
use kubecortex_core::ResourceKind;

/// cart-worker, side B of the mock's Deployment pair. Side A, checkout-api, is the workload
/// actions' YAML (`workload::CHECKOUT_API`), so the demo has one checkout-api. The values follow the
/// mock's `W40_DEP` (revision 7, maxUnavailable 1, maxSurge 0, one `worker` container).
const CART_WORKER: &str = "apiVersion: apps/v1
kind: Deployment
metadata:
  name: cart-worker
  namespace: checkout
  resourceVersion: \"88245\"
  uid: d1a1-0002
  creationTimestamp: \"2026-08-16T09:00:00Z\"
  annotations:
    deployment.kubernetes.io/revision: \"7\"
  labels:
    app: cart-worker
    kustomize.toolkit.fluxcd.io/name: checkout
    kustomize.toolkit.fluxcd.io/namespace: flux-system
spec:
  replicas: 1
  selector:
    matchLabels:
      app: cart-worker
  strategy:
    type: RollingUpdate
    rollingUpdate:
      maxUnavailable: 1
      maxSurge: 0
  template:
    metadata:
      labels:
        app: cart-worker
    spec:
      containers:
        - name: worker
          image: registry.example.com/cart-worker:2.3.1
status:
  readyReplicas: 1
  availableReplicas: 1
";

fn pod(name: &str, node: &str, ip: &str, rv: &str, uid: &str) -> String {
    format!(
        "apiVersion: v1\nkind: Pod\nmetadata:\n  name: {name}\n  namespace: checkout\n  labels:\n    app: checkout-api\n  resourceVersion: \"{rv}\"\n  uid: {uid}\n  creationTimestamp: \"2026-12-12T06:00:00Z\"\nspec:\n  nodeName: {node}\n  containers:\n    - name: app\n      image: registry.example.com/checkout-api:4.12.0\nstatus:\n  phase: Running\n  podIP: {ip}\n"
    )
}

fn service(name: &str, port: u32, target: u32, rv: &str, uid: &str) -> String {
    format!(
        "apiVersion: v1\nkind: Service\nmetadata:\n  name: {name}\n  namespace: checkout\n  resourceVersion: \"{rv}\"\n  uid: {uid}\n  creationTimestamp: \"2026-08-16T09:00:00Z\"\nspec:\n  type: ClusterIP\n  selector:\n    app: {name}\n  ports:\n    - port: {port}\n      targetPort: {target}\n"
    )
}

fn config_map(name: &str, namespace: &str, retry: &str, flag: &str, rv: &str, uid: &str) -> String {
    format!(
        "apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: {name}\n  namespace: {namespace}\n  resourceVersion: \"{rv}\"\n  uid: {uid}\n  creationTimestamp: \"2026-03-20T09:00:00Z\"\ndata:\n  RETRY_MAX: \"{retry}\"\n  TIMEOUT_MS: \"3000\"\n  NEW_CART: \"{flag}\"\n"
    )
}

/// Adds the YAML to `scenario`; an object the scenario already has YAML for is left as it is.
pub(super) fn add(scenario: &mut Scenario) {
    let ns = Some("checkout".to_owned());
    let mut put = |kind: ResourceKind, ns: Option<String>, name: &str, yaml: String| {
        scenario
            .objects
            .entry((kind, ns, name.to_owned()))
            .or_insert(yaml);
    };
    put(
        ResourceKind::Deployment,
        ns.clone(),
        "cart-worker",
        CART_WORKER.to_owned(),
    );
    put(
        ResourceKind::Service,
        ns.clone(),
        "checkout-api",
        service("checkout-api", 80, 8080, "50110", "e5b2-0001"),
    );
    put(
        ResourceKind::Service,
        ns.clone(),
        "cart-worker",
        service("cart-worker", 9090, 9090, "50245", "e5b2-0002"),
    );
    put(
        ResourceKind::ConfigMap,
        Some("payments".to_owned()),
        "gateway-config",
        config_map(
            "gateway-config",
            "payments",
            "5",
            "false",
            "100",
            "c0f3-0001",
        ),
    );
    put(
        ResourceKind::ConfigMap,
        ns.clone(),
        "checkout-flags",
        config_map(
            "checkout-flags",
            "checkout",
            "3",
            "true",
            "200",
            "c0f3-0002",
        ),
    );
    add_pods(scenario);
}

fn add_pods(scenario: &mut Scenario) {
    let pods = [
        (
            "checkout-api-7d9f8c6b5-2xkqp",
            "ip-10-4-1-12.example.internal",
            "10.4.1.31",
            "71002",
            "f9a4-0001",
        ),
        (
            "checkout-api-7d9f8c6b5-9wq4m",
            "ip-10-4-2-57.example.internal",
            "10.4.2.44",
            "71010",
            "f9a4-0002",
        ),
    ];
    for (name, node, ip, rv, uid) in pods {
        scenario
            .yaml
            .entry(("checkout".to_owned(), name.to_owned()))
            .or_insert_with(|| pod(name, node, ip, rv, uid));
    }
}
