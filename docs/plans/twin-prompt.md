# Twin investigation: trigger, prompt and reading (discussion, opened 2026-11-30)

The owner asked for a larger discussion on what the twin's prompt is and how it reads the cluster,
before the investigation is built for real clusters. This file holds the current design (Wave 8,
`wave-8.md` "Investigations") and the open questions. Decisions get recorded here and in
`decisions.md`.

## Decided

- **Trigger (D6, 2026-11-30):** Settings toggle "Investigate automatically on watched contexts", off by
  default. Off: an investigation starts only from Investigate, Investigate again or Retry. On: a new or
  worsening finding on a watched context starts one, within the budgets below.
- **A10 unchanged:** the investigation ends in a diagnosis and at most one proposal; the proposal goes
  through the same dry run and confirmation as a human's change.
- **Production is PR-only (A11, 2026-11-30):** on a production context the proposal is a pull request
  draft against the object's Git source, never an apply. No known source means no proposal, with a reason.

- **Working folder (owner, 2026-11-30):** the user picks a folder for the twin, a local clone of the team's
  infrastructure repo, the way a coding assistant works in a folder. The twin may list, search and read files
  there (bounded, cited as `[sN]` with path and lines, shown in the "what was sent" record). It never reads
  .gitignore'd files or the deny list (.env, keys, certificates, files that look like unencrypted Secrets;
  user-editable). It never writes: its proposal is a diff, which the engine checks (inside the folder, not
  denied, and for plain manifests the target object and field match; Helm or Kustomize show "Not verified").
  The user applies it to a new branch with their own git, then pushes and opens the PR (A11).

## How it works today (as designed in Wave 8)

1. **Detect, no model.** Detectors over the app's own watches (crash loop, image pull, pending pod, OOM,
   rollout stuck, node down or pressure, probe failing, Helm stuck, certificate expiry) emit findings
   with the objects they cite. No model runs, so detection costs nothing and invents nothing.
2. **Investigate, model.** One bounded agent loop:
   - **Input:** a fixed system instruction, the incident's findings, and the user's runbooks for that
     context (the start panel says they are sent).
   - **Tools (read only):** pods, pod, workload, nodes, events, bounded pod logs (only if Settings >
     Assistant "Logs to the model" is on), Helm releases and changes, network policies, topology,
     problems, Secret and ConfigMap key **names**, plus the twin's own store: incident findings,
     baselines, runbooks.
   - **Never sent:** Secret values, Helm values, terminal text, raw YAML documents (D7).
   - **One renderer** (`view::render`) turns every read into model text, each block starting with a source
     id `[sN]`.
   - **Untrusted text** (logs, events, annotations) is fenced as data; the prompt-injection test script
     from Wave 7 runs against it (D5).
3. **Output.** A diagnosis: claims ending in `[sN]` become cited claims; claims without a known source show
   "No source"; things it could not establish show "Not established". At most one proposal, accepted only
   if its kind is known and its target is named by the findings or cited sources, then dry run.
4. **Budgets.** Per investigation: 20 tool calls, 6 minutes, 16 KiB per tool result. Per context: per hour
   and per day; tokens per day only if the provider reports usage. No dollar figures without a typed price.
5. **Memory.** Baselines are computed by the engine, never by the model. A fact the model suggests is kept
   only when the user presses Remember outcome.

## Open questions for the discussion

1. **System instruction.** Who writes it, and can the user see and edit it? Options: fixed and shown
   read-only; fixed with a user "house rules" addendum per context; fully editable with a reset.
2. **First read.** Does the twin get a prepared incident pack up front (findings, owner chain, last
   events, recent changes, baseline for the workload), or does it start empty and call tools? A pack is
   cheaper and more predictable; tools are more flexible.
3. **Logs.** Off by default today. With automatic investigation on, should logs follow the assistant's
   setting, have their own twin setting, or be limited to the failing container's last N lines?
4. **Recent changes.** How far back: last rollout, last Helm revision, last N config edits, or a time
   window (for example 2 hours before the finding)? Is Git history (Argo CD or Flux source revision) in?
5. **Metrics.** Use metrics-server numbers only, or Prometheus through the service proxy when found
   (Wave 13 fixed queries, never typed by the model)?
6. **Runbooks.** Sent whole (up to 64 KiB), matched by finding kind, or the user tags which runbooks
   apply to which workloads?
7. **Output shape.** Free text with citations, or a fixed template: summary, likely cause, evidence,
   what was ruled out, proposal, confidence?
8. **Model and cost.** Same provider and key as the assistant (today), or a separate cheaper model for
   automatic runs and a stronger one for button runs?
9. **Automatic runs.** On which findings: all, or only high severity? Debounce: wait N minutes for a
   finding to settle before investigating? Re-investigate on worsening only?
11. **Folder reads with automatic runs.** May an automatic investigation read the working folder, or only
    button runs? Does non-production also default to a PR when a folder is linked?
12. **Rendering.** May KubeCortex AI run the user's own helm or kustomize to verify a diff against the target?
10. **Privacy view.** Should every investigation show "what was sent to the model" as a viewable record
    (the exact rendered text), stored with the incident?

## Next step

Agree the answers above, then draw the M8 additions in the mock (the trigger toggle, the system
instruction view, the "what was sent" record), then build.
