# SRE agent and survey features: wave plan

Implements `docs/plans/2026-12-09-sre-agent-design.md` (approved with the mock, 2026-12-09) and the
ten survey features in the mock's NOTES.md section "Feature gaps". The mock (`design/mock`) is the
UI contract; every UI wave renders the app headlessly (`crates/kubecortex-app/examples/`) and
compares side by side with mock renders (rule F6) before it merges.

Each wave gets its own detailed plan (`docs/plans/wave-N.md`), written when the wave starts,
against the code as it is then. Wave 31 is detailed now (`wave-31.md`).

| Wave | Scope | Depends on | Runs alongside |
|---|---|---|---|
| 31 | **Remove and keep.** Move the assistant's masking and reads (used by MCP and the handoff) to a neutral `kubecortex_api::reads` module; delete the assistant (api, app panel, Ctrl+I, settings panes, API-key storage), the `kubecortex-llm` crate, and the twin (api engine, app screens, core types it alone uses); move the twin's `Finding`/`DetectorKind`/severity/readings to `kubecortex_core::sre`. | – | 36 |
| 32 | **Engine.** `kubecortex_api::sre`: detectors (the twin's 15 + BrokenReference, StuckDeleting, LoadBalancerNoAddress, VolumeLost, DisruptionBudgetBlocking, OperatorConditionFalse, AdmissionRefused, StuckAfterScheduling, KubeletSkew), grouping with the design's precedence, What changed before (`kubecortex-kube` `changed.rs`), the issue store and lifecycle (open, cleared, reopened, dismissed, snoozed, muted, sent), auto-resume at launch, MCP outbox (`kubecortex_issues`, `kubecortex_issue`, prompts `issue`/`issues`, resources). Headless; fixtures with provenance. | 31 | 36, 38 |
| 33 | **Triage and explain.** Brief builder (allowlist and mask from the design, with the "nothing forbidden appears" test), command runner (presets Claude Code, Codex, Gemini CLI, ollama; Custom; empty temp dir, no kubeconfig/MCP env, timeout, cancel, one at a time, hourly limit, queue), verdict parser into the closed `TriageVerdict`, Triage now, Explain more, Test command. | 32 | 37 |
| 34 | **SRE agent screens** per the mock: rail item and badge, issues list, issue page and side pane, Home card, Settings > SRE agent, MCP > Connect your AI tool, Send to AI, status-bar MCP auto state. Render-compare with the mock. | 32, 33 | 37 |
| 35 | **Push.** Claude Code channel capability on the MCP server (`notifications/claude/channel` per code.claude.com/docs/en/channels-reference, read again when the wave starts); Windows transport (named pipe) or an honest `Unsupported`. | 32 | 37, 38 |
| 36 | **Prometheus External URL** (none, bearer, basic, SigV4; keychain; Test; Offline blocks), **F7 sweep in the app** (every greyed "later" control built or removed, as the mock's F7 list says), **field manager rename** `lensai` to `kubecortex` with ownership handling and a test. | – | 31, 32 |
| 37 | **Survey features 1 to 4:** History tab, References, new detectors in Problems, Problems grouped by cause (shares 32's detectors and grouping). | 32 | 33, 34, 35 |
| 38 | **Survey features 5 and 6:** network Path tab with click-only live checks; Traffic section (rate, errors, p50/p95, throttling, odd pod out) over in-cluster or External URL Prometheus. | 36 for External URL | 32, 35 |
| 39 | **Survey features 7 to 10:** Upgrade check (deprecated API table with provenance per release), Certificates from TLS Secrets (`tls.crt` only, D7 line), Best practice with per-object skip, Helm Hooks tab. | 37 | – |

Rules every wave keeps: engineering rules A to G; fictional data only; clean room; no new crate
without asking first (downloads); one Opus agent per build wave; merge only with green CI.
