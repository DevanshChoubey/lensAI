#!/usr/bin/env bash
# Builds the fictional scenario on a local kind cluster and runs the live e2e suite against it.
# The only live-cluster test in the project (docs/engineering-rules.md E1, E4).
#
#   E2E_CLUSTER     kind cluster name (default kubecortex-e2e); the context is always kind-$E2E_CLUSTER
#   E2E_KUBECONFIG  the ONLY kubeconfig this script and the tests ever touch (never ~/.kube/config)
#
# Safe to run again: the scenario namespaces are deleted and rebuilt each time.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
NAME="${E2E_CLUSTER:-kubecortex-e2e}"
CONTEXT="kind-${NAME}"
E2E_KUBECONFIG="${E2E_KUBECONFIG:-$ROOT/e2e/.kube/config}"
IMAGE="alpine:3.22"
NODE_IMAGE="kindest/node:v1.30.0"
SCENARIO="$ROOT/e2e/scenario"

die() { echo "e2e: $*" >&2; exit 1; }

[[ "$NAME" =~ ^[a-z0-9][a-z0-9-]*$ ]] || die "bad cluster name '$NAME'"
case "$E2E_KUBECONFIG" in
  "$HOME/.kube/config" | "$HOME/.kube/config/") die "refusing to use the default kubeconfig" ;;
esac

# Every kubectl/helm call names the kubeconfig AND the context. KUBECONFIG is pinned for children.
export KUBECONFIG="$E2E_KUBECONFIG"
export E2E_KUBECONFIG
export E2E_CONTEXT="$CONTEXT"
unset HELM_KUBECONTEXT
k() { kubectl --kubeconfig "$E2E_KUBECONFIG" --context "$CONTEXT" "$@"; }
h() { helm --kubeconfig "$E2E_KUBECONFIG" --kube-context "$CONTEXT" "$@"; }

assert_context() {
  local current server
  current="$(kubectl --kubeconfig "$E2E_KUBECONFIG" config current-context)"
  [[ "$current" == "$CONTEXT" ]] || die "current context is '$current', expected '$CONTEXT'; aborting"
  server="$(kubectl --kubeconfig "$E2E_KUBECONFIG" config view --minify --context "$CONTEXT" -o jsonpath='{.clusters[0].cluster.server}')"
  case "$server" in
    https://127.0.0.1:* | https://localhost:* | https://\[::1\]:*) ;;
    *) die "server '$server' is not loopback; aborting" ;;
  esac
}

mkdir -p "$(dirname "$E2E_KUBECONFIG")"
if ! kind get clusters 2>/dev/null | grep -qx "$NAME"; then
  echo "e2e: creating kind cluster $NAME"
  kind create cluster --name "$NAME" --image "$NODE_IMAGE" --kubeconfig "$E2E_KUBECONFIG"
elif [[ ! -s "$E2E_KUBECONFIG" ]]; then
  kind export kubeconfig --name "$NAME" --kubeconfig "$E2E_KUBECONFIG"
fi
assert_context

docker image inspect "$IMAGE" >/dev/null 2>&1 || docker pull "$IMAGE"
kind load docker-image "$IMAGE" --name "$NAME"

k wait --for=condition=Ready node --all --timeout=120s

echo "e2e: resetting the scenario namespaces"
k delete namespace payments billing net-e2e delivery-e2e scale-e2e esync-e2e --ignore-not-found --wait=true --timeout=180s
# Wave 13 (13a): cluster-scoped net objects are not removed with their namespace. Delete them by
# explicit name (a file-based delete fails with "no matches for kind" when the CRDs are absent).
k delete validatingadmissionpolicybinding kubecortex-e2e-net-binding --ignore-not-found --wait=true --timeout=60s
k delete validatingadmissionpolicy kubecortex-e2e-net-policy --ignore-not-found --wait=true --timeout=60s
k delete validatingwebhookconfiguration kubecortex-e2e-net-hook --ignore-not-found --wait=true --timeout=60s
k delete crd gatewayclasses.gateway.networking.k8s.io gateways.gateway.networking.k8s.io httproutes.gateway.networking.k8s.io --ignore-not-found --wait=true --timeout=120s
k delete crd externalsecrets.external-secrets.io secretstores.external-secrets.io clustersecretstores.external-secrets.io clusterexternalsecrets.external-secrets.io --ignore-not-found --wait=true --timeout=120s
k apply -f "$SCENARIO/00-namespaces.yaml"
k apply -f "$SCENARIO/10-payments.yaml"
k apply -f "$SCENARIO/20-net-crds.yaml"
k wait --for=condition=Established --timeout=60s \
  crd/gatewayclasses.gateway.networking.k8s.io \
  crd/gateways.gateway.networking.k8s.io \
  crd/httproutes.gateway.networking.k8s.io
k apply -f "$SCENARIO/21-net.yaml"
# Wave 11 (scaling): hand-written VPA, KEDA and Karpenter CRDs, then the scenario that uses them.
k delete crd verticalpodautoscalers.autoscaling.k8s.io scaledobjects.keda.sh triggerauthentications.keda.sh clustertriggerauthentications.keda.sh nodepools.karpenter.sh nodeclaims.karpenter.sh --ignore-not-found --wait=true --timeout=120s
k apply -f "$SCENARIO/30-scaling-crds.yaml"
k wait --for=condition=Established --timeout=60s \
  crd/verticalpodautoscalers.autoscaling.k8s.io \
  crd/scaledobjects.keda.sh \
  crd/triggerauthentications.keda.sh \
  crd/clustertriggerauthentications.keda.sh \
  crd/nodepools.karpenter.sh \
  crd/nodeclaims.karpenter.sh
k apply -f "$SCENARIO/31-scaling.yaml"
k apply -f "$SCENARIO/22-esync-crds.yaml"
k wait --for=condition=Established --timeout=60s \
  crd/externalsecrets.external-secrets.io \
  crd/secretstores.external-secrets.io \
  crd/clustersecretstores.external-secrets.io \
  crd/clusterexternalsecrets.external-secrets.io
k apply -f "$SCENARIO/23-esync.yaml"
# Wave 10: the hand-written delivery CRDs are cluster-scoped, so they go by explicit name.
k delete crd applications.argoproj.io rollouts.argoproj.io analysisruns.argoproj.io kustomizations.kustomize.toolkit.fluxcd.io --ignore-not-found --wait=true --timeout=120s
k apply -f "$SCENARIO/30-delivery-crds.yaml"
k wait --for=condition=Established --timeout=60s \
  crd/applications.argoproj.io crd/rollouts.argoproj.io crd/analysisruns.argoproj.io \
  crd/kustomizations.kustomize.toolkit.fluxcd.io
k apply -f "$SCENARIO/31-delivery.yaml"

CHART="$SCENARIO/charts/ledger-svc"
# ledger: revision 1 good, revision 2 broken (pods crash) but "deployed". The suite rolls it back.
h install ledger "$CHART" -n billing --wait --timeout 90s
h upgrade ledger "$CHART" -n billing --set crash=true
# settle: revision 2 fails Helm's own wait, so its status is "failed".
h install settle "$CHART" -n billing --wait --timeout 90s
h upgrade settle "$CHART" -n billing --set crash=true --wait --timeout 20s || true
# reports: revision 2 is left in pending-upgrade by killing helm while it waits.
h install reports "$CHART" -n billing --wait --timeout 90s
# Direct call, not the h() function, so $! is helm itself.
helm --kubeconfig "$E2E_KUBECONFIG" --kube-context "$CONTEXT" upgrade reports "$CHART" -n billing --set crash=true --wait --timeout 10m &
HELM_PID=$!
for _ in $(seq 1 30); do
  status="$(k -n billing get secret sh.helm.release.v1.reports.v2 -o jsonpath='{.metadata.labels.status}' 2>/dev/null || true)"
  [[ "$status" == "pending-upgrade" ]] && break
  sleep 1
done
kill -9 "$HELM_PID" 2>/dev/null || true
wait "$HELM_PID" 2>/dev/null || true
[[ "$status" == "pending-upgrade" ]] || die "reports v2 never reached pending-upgrade (status '$status')"

reason() { k -n "$1" get pods -l "$2" -o jsonpath='{.items[0].status.containerStatuses[0].state.waiting.reason}' 2>/dev/null || true; }
wait_for() { # description, command...
  local what="$1"; shift
  for _ in $(seq 1 120); do "$@" && return 0; sleep 2; done
  die "timed out waiting for: $what"
}
crashing() { [[ "$(reason "$1" "$2")" == CrashLoopBackOff ]]; }
pull_failing() { [[ "$(k -n payments get pod pull-fail -o jsonpath='{.status.containerStatuses[0].state.waiting.reason}' 2>/dev/null)" == ImagePullBackOff ]]; }
unschedulable() { [[ "$(k -n payments get pod pending-big -o jsonpath='{.status.conditions[?(@.type=="PodScheduled")].reason}' 2>/dev/null)" == Unschedulable ]]; }

echo "e2e: waiting for the expected states"
k -n payments rollout status deployment/payments-ledger --timeout=120s
k -n payments wait --for=condition=Ready pod/scratch-stale pod/scratch-victim pod/scratch-reader --timeout=120s
wait_for "payments-gateway CrashLoopBackOff" crashing payments app=payments-gateway
wait_for "ledger CrashLoopBackOff" crashing billing app=ledger
wait_for "pull-fail ImagePullBackOff" pull_failing
wait_for "pending-big Unschedulable" unschedulable

assert_context
echo "e2e: running the suite"
cd "$ROOT"
# Local runs are offline (no new crates); CI sets E2E_CARGO_FLAGS=--locked.
# shellcheck disable=SC2086
exec cargo test --manifest-path e2e/Cargo.toml ${E2E_CARGO_FLAGS:---offline} "$@"
