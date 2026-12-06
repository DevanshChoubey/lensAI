//! What `e2e/scenario/*.yaml` and the chart declare, written down once. Every expected value in
//! the suite is derived from these manifests, never from what kubecortex-api printed.

/// Namespace of the plain manifests (`10-payments.yaml`).
pub const PAYMENTS: &str = "payments";
/// Namespace of the Helm releases.
pub const BILLING: &str = "billing";
/// The crash-looping deployment: its container logs one line and exits 1.
pub const GATEWAY: &str = "payments-gateway";
/// The line `payments-gateway` logs before it exits (command in `10-payments.yaml`).
pub const GATEWAY_LOG: &str =
    "payments-gateway: fatal: upstream ledger.payments.svc refused the connection";
/// The healthy deployment that also backs the service.
pub const LEDGER: &str = "payments-ledger";
/// The service, port 8080 to the ledger pods.
pub const SERVICE: &str = "payments-api";
/// The Secret and its two keys.
pub const SECRET: &str = "payments-db-credentials";
/// Secret values that must never appear anywhere kubecortex-api shows.
pub const CANARIES: [&str; 3] = ["CANARY-secret-7f3a91e2", "svc_payments", "CANARY-helm-rev-"];
/// The ConfigMap.
pub const CONFIG_MAP: &str = "payments-config";
/// The pod with a tag that does not exist.
pub const PULL_FAIL: &str = "pull-fail";
/// The pod that asks for 512 CPUs.
pub const PENDING_BIG: &str = "pending-big";
/// Namespace of the Wave 13 (13a) net scenario (`21-net.yaml`).
pub const NET: &str = "net-e2e";
/// Namespace of the Wave 11 Secret sync scenario (`23-esync.yaml`).
pub const ESYNC: &str = "esync-e2e";
/// Its canary: a Secret value that must never appear anywhere kubecortex-api shows.
pub const ESYNC_CANARY: &str = "CANARY-esync-9c41d7aa";
/// Namespace of the Wave 10 delivery scenario (`31-delivery.yaml`).
pub const DELIVERY: &str = "delivery-e2e";
/// The kind node (one node: `kind create cluster --name kubecortex-e2e`).
pub const NODE: &str = "kubecortex-e2e-control-plane";
/// Namespace of the Wave 11 scaling scenario (`31-scaling.yaml`).
pub const SCALE: &str = "scale-e2e";
