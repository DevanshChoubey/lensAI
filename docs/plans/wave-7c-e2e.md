# Wave 7c: live end-to-end suite on kind

`e2e/` is its own cargo workspace (excluded from the root one, so `cargo test --workspace` never
builds or runs it). `e2e/run.sh` creates the `kubecortex-e2e` kind cluster only if absent, loads
`alpine:3.22`, rebuilds the fictional scenario (`e2e/scenario/`, namespaces `payments` and
`billing`, a local Helm chart, no downloads), waits for the expected states and runs
`cargo test --manifest-path e2e/Cargo.toml --offline`. CI job: `e2e-kind`.

Safety: every harness runs a guard first (pinned kubeconfig only, never `~/.kube/config`, the
context must be `kind-<name>`, every context in the file must be a `kind-*` one, the server must be
loopback; ten tests in `e2e/src/tests.rs` prove it refuses everything else). Every `kubectl` and
`helm` child names the kubeconfig and the context.

## Findings from the first live run (2026-11-29, kind v1.30.0, Helm v4.3.2)

1. **Defect (failing test kept):** Helm 4.3.2 accepts rollback and uninstall of a release in
   `pending-upgrade`, so `HelmBlock::Pending::reason()` is false for those two buttons. Test:
   `helm::pending_block_reason_is_true_of_real_helm_for_rollback_and_uninstall`.
2. `Forward::stop()` returns with the state `Stopped` before the listener is closed (abort is
   asynchronous); the port accepted a connection briefly afterwards. The test waits for it.
3. The previous revision of a `pending-upgrade` release stays `deployed` (Helm marks `superseded`
   only on success). `previous_revision()` still finds it. My first derivation was wrong; the
   test says so.
4. The image-pull "BackOff" event is `Normal`, not `Warning`; the pull failure is the Warning
   `Failed` event. My first derivation was wrong.
5. A crash-looping pod's STATUS alternates between `Error` and `CrashLoopBackOff`, so Problems
   lists it only during the `CrashLoopBackOff` windows. Not a defect by the stated rules; a screen
   may flicker.
6. While a crash-looping container is being replaced, the kubelet answers a log request with the
   line `unable to retrieve container logs for containerd://<id>`. Fixed in the fixes branch:
   kubecortex-api no longer shows it as a log line; `LogStream::notice()` returns
   `LogNotice::ContainerRestarting` until a real line arrives (a one-shot tail with only that line
   is `Unsupported`). **Interface request for kubecortex-app (not built here):** the Logs screen should
   read `stream.notice()` and show "Container is restarting, no logs from the old instance yet"
   in the stream pill/summary. Until then the screen shows nothing for that moment.
7. The default node-shell image `busybox:1.36` was not pulled (only `alpine:3.22` is allowed).
8. A pod whose FailedScheduling event exists is a Pending problem at once, not after
   `PENDING_GRACE`; that is the stated rule. The `ProblemInputs` doc now says so.
9. Without `fixtures`, `kubecortex-api` has a dead-code warning (`SignInProof::new`, used by tests
   only). Fixed: `SignInProof::new` is cfg-gated and the `RUSTFLAGS` override is removed from
   the `e2e-kind` job.
