# SRE twin: desktop and in-cluster (design notes, not scheduled)

Status: discussion, 2026-11-29. Comes after the desktop assistant (Wave 2 or later) and the web /
EKS mode. Nothing here changes Wave 1.

## What it is

Two separate things:

- **Assistant (the minimum).** The chat panel already in the mock: you ask, it reads and
  proposes. Nothing runs unless you ask.
- **SRE twin (its own pillar).** A digital twin of an on-call SRE that works without being asked:
  it watches, notices, investigates, proposes, follows up and remembers. In desktop mode it runs
  while the app is open, on the contexts the user marks as watched; in EKS mode it runs all the
  time. It has its own engine, its own screens and its own state, and the assistant can talk
  *about* its work ("why did you flag payments-api?"), but neither depends on the other.

What makes it a twin and not a bot:

- **It owns work.** Each problem becomes an incident it carries from detection to resolution:
  it re-checks after a fix, closes it when the signal clears, reopens it if it comes back.
- **It knows this cluster.** Baselines per workload, the topology, past incidents and what fixed
  them, the team's runbooks, who owns what (labels, CODEOWNERS-style ownership files).
- **It does an SRE's routine, not only firefighting.** Daily health report, capacity and cost
  drift, certificates and versions nearing end of support, risky config (no limits, no PDB,
  single replica in prod), noisy alerts worth tuning.
- **It hands over.** A shift summary: what happened, what it did, what is still open and what
  needs a human.

Twin screens (to add to the mock, the design contract): Twin home (open incidents by severity,
what it is doing now, last shift summary), Incident (timeline, evidence with citations, diagnosis,
proposal with dry run, approve/decline), Findings (every detector's output with freshness),
Memory (baselines, learned facts, runbooks; editable, with sources), Policies (what it watches,
budgets, what it may do alone, per context and namespace), Activity log (everything it read,
proposed and did).

Inside, it works in three layers, so it is cheap, truthful and always on:

1. **Detect (always on, no model).** Deterministic detectors in `kubecortex-api` run over the same
   watches the UI uses: crash loops, OOM kills, pending pods with the scheduler's reason,
   failed or stuck rollouts, node pressure and NotReady, failing probes, certificate expiry,
   PVCs near full, warning-event spikes, Helm releases in a failed state, alerts arriving by
   webhook. Each detector emits a `Finding` with the objects it cites, worked out by the engine
   (rule C5), with freshness (A2). No model runs here, so detection costs nothing per minute
   and never invents a problem.
2. **Investigate (model, per finding).** A new or worsening finding starts an investigation:
   the agent loop reads logs, events, recent changes (rollouts, Helm revisions, config edits),
   metrics and the cluster's history, and writes a diagnosis that cites what it read. Budget per
   investigation (tokens, tool calls, time) and per hour, so a noisy cluster cannot run up a bill.
3. **Propose and remember.** The investigation ends in a proposal (rollback, scale, restart,
   cordon) with a dry run, or in "no action, here is why". It is filed as an incident with its
   timeline. What the twin learns is kept: baselines per workload (normal restarts, usual error
   rate), past incidents and what fixed them, and runbooks the team writes. That memory is what
   makes it a twin of *this* cluster rather than a generic model.

Desktop: findings show on Home and as rail health; investigations run in the background with the
user's key; nothing runs when the app is closed. EKS: the same three layers in a pod, with
findings and incidents in the web UI and in Slack or tickets, and a person approving changes.

## Shape

One agent core, two hosts. The agent reaches clusters only through `kubecortex-api`, like the UI.
Reads run freely. A change is a proposal that goes through the same confirmation as a human
click (rules A4, A10).

- The loop is `kubecortex-llm`'s `agent_loop::run`, which takes a `Provider` and a `ToolInvoker`
  (both traits, upstream rev e46211d0, `crates/llm/src/provider.rs`).
- `kubecortex-api` implements `ToolInvoker` over its own capabilities, applying
  `CapabilityInfo::needs_confirmation()` (so `helmRollback` is destructive here, as A4 says,
  even though upstream marks it a write).
- Rule C2: `kubecortex-llm` is imported by `kubecortex-api` only. The agent lives in `kubecortex-api`
  (`kubecortex_api::agent`), or C2 is changed with the owner's agreement.

| | Desktop | EKS |
|---|---|---|
| Runs | In the app, on `kubecortex-api`'s runtime, while it is open | A pod beside the lens server (same Helm chart) |
| Starts from | The user asking, or "Investigate" on a problem | Alert webhooks (Alertmanager, PagerDuty, CloudWatch), watches, schedules |
| Reads as | The user's kubeconfig identity | Its own ServiceAccount: read-only, no Secrets (D7) |
| Changes as | The user, after confirming | The approving person, through impersonation |
| Model | Key in the OS keychain, or a local OpenAI-compatible server | Key from a Secret, or an OpenAI-compatible gateway; Bedrock needs a new `Provider` (SigV4); upstream has none |
| Output | Assistant panel | Investigation queue in the web UI, Slack, tickets |

## Open problems (from review)

1. Impersonation is the dangerous permission. Only the server's ServiceAccount holds
   `impersonate`, limited by `resourceNames` to known users and groups. The agent's account
   never has it, and never has write verbs.
2. EKS identity mapping: RBAC subjects usually come from IAM access entries, not the web app's
   OIDC login. Mapping a signed-in user to a Kubernetes identity to impersonate needs its own
   design.
3. Findings can leak across RBAC: the agent reads cluster-wide, so each finding is shown only to
   viewers who can read what it cites (`SubjectAccessReview` per cited object).
4. Late approvals (A5): an approval hours after the proposal re-runs the dry run and checks the
   resource version; a conflict is reported, never applied with the newer version.
5. Prompt injection: logs, events and annotations are untrusted input to the model (D5). With
   propose-only the risk is a misleading proposal; with autonomy, a real change.
6. Rules to reword (the twin needs both), with the owner's agreement: D6 (always-on sends cluster data to a model with
   no user action) and A10 (opt-in autonomy, for example restarting a crash-looping pod in a
   non-prod namespace under a written policy).
7. `kubecortex-server` is a foundation: OIDC sessions and the capability registry over HTTP;
   streaming is not there yet. Watches, logs and exec over the web are our work.
8. Interface change for the web wave's freeze: `Api` and `ClusterBackend` calls carry no caller
   identity today; a multi-user server needs one on every call.
