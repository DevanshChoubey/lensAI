# Wave 36 (part): F7 sweep, no greyed-out "later" placeholders

> 2026-12-12: Settings > Git hosts, built here, was removed (owner decision: no pull-request flow,
> so no Git host token). The sections below on Git hosts are the record of this wave, not the app
> now; a token it kept is deleted from the keychain at start
> while `settings.toml` still has its `[git_hosts]` table.

Rule F7 (`docs/engineering-rules.md`, design `docs/plans/2026-12-09-sre-agent-design.md` section 9):
a control the app cannot perform yet is not shown; a control that cannot act right now says why next
to it. Contract: `design/mock/NOTES.md` "F7: no greyed-out "later" placeholders (2026-12-09)" and
`design/mock/index.html`. Waves table row 36 (`docs/plans/2026-12-09-sre-agent-waves.md`).

## What the sweep found (grep of `crates/kubecortex-app` for disabled controls and "later" words)

Verdict key: **built**, **removed**, **kept** (depends on state, says why), **mock only** (the
mock drew a greyed control the app never had).

| Control (file) | Verdict |
|---|---|
| Git hosts pane (no pane existed) | built: token in the OS keychain, Connect (verified against GitHub), connected state, Remove |
| Open pull request in the production dialog | not built, no control drawn: the production dialog itself is not in the app (`confirm::ops_view::pr_draft_slot` is an empty slot, nothing calls `Api::draft_pull_request`), and a pull request needs a branch, a file and a commit, none of which exist. See "Open pull request: what is wired" |
| Updates > Weekly (`settings/panes.rs`) | built: Off or Weekly, words as the mock, a check against the release feed |
| KEDA Pause on every ScaledObject (`ops/scaling_lists.rs`, `scaling_pane.rs`) | already built for every ScaledObject the read returns; the "Not drawn in the mock" greys were mock only. Test added that the dialog names a non-`orders-worker` object |
| Scaling chain / Promote placeholders "Not drawn" | mock only. Promote while a Rollout is not paused (`ops/rollouts.rs`) is kept: it says "Promote is offered while the rollout is paused." |
| CLI tools Detect with no tools (`settings/cli_pane.rs`) | built: clickable, the mock's hint under the buttons and the mock's message on click |
| CLI tools Remove (`settings/cli_pane.rs`, greyed "later wave") | built: two-step in the row (mock: "Remove asks for confirmation, then it leaves the list. Nothing is uninstalled") |
| "Choose a Service" | the none-found cards already offer "Use an External URL" (PR 68). "Choose a Service" stays on the Service-not-found card as in the mock, off with its reason only while there is nothing to choose; the reason no longer says "a later step" |
| Helm Install chart, Upgrade | removed, with `INSTALL_HOVER`/`UPGRADE_HOVER` and the test helper that exposed them |
| Helm "Toolbox" button on the no-`helm` notice | built (owner, 2026-12-09, "build before merging"): opens the Toolbox screen |
| Sidebar Toolbox and App log (drawn dimmed "Not built yet") | built: both screens exist and open from the sidebar (Toolbox: two panels from `Api::toolbox_report`, Install on a missing kubectl or helm with a SHA-256 check; App log: real `tracing` lines at INFO and above, masked, in memory). `Screen::NotBuilt` is gone. Differences from the mock: no kubelogin row (no installer for it), no "Session expired"/"Working" or Sign in (the app would have to run the plugin), a Check again button, the App log closing sentence says masking is a heuristic |
| Appearance > High contrast | removed from the choices; an existing `theme = "high-contrast"` still parses (see "Settings keys kept") |
| Clusters > Watch reconnect ("Not available") | removed from the pane; the key still parses |
| Security > Secret values "Reveal all keys" | removed; the row says the rule in words |
| Backup > Export to file, Import from file (greyed) | removed; the pane keeps its words and "Not built yet" (see open question) |
| Workspaces, Collections, Audit panes ("Not built yet", no controls) | kept as words only, nothing greyed (see open question) |
| Logs > Export (greyed, "Export arrives later") | removed (Copy visible stays) |
| Pod detail > Evict (greyed, "Not built yet") | built: `Action::EvictPod` (Eviction API, `dryRun=All` first, 429 shown as the PodDisruptionBudget refusal, pod UID as the confirmed identity), button and More-menu row open the normal confirmation; not offered on production (A11, `PROD_BLOCK.evict`) |
| MCP server > Contexts: tick on a protected context (greyed, "later wave") | built: ticking asks first, in the row, then exposes (mock: "Ticking it asks you to confirm") |
| Pod detail Shell/Forward/Logs etc. off while reading, protected, web mode; Helm Roll back / Uninstall; Flux Reconcile on a suspended object; Argo/Flux A11 buttons; bulk actions with nothing ticked; forwards Copy/Open without a URL; Use selected; Lock when no system sign-in; token Copy | kept: all state-dependent, all say why |

## Removals beyond the mock's F7 list (flag for the owner)

For each: the greyed text the app showed before, and whether the mock draws it as a working feature.
The mock's convention (NOTES "Limitations of the mock") is that buttons other than navigation,
confirmations, dialogs and toggles do nothing, so a drawn button is not proof of a plan.

| Removed | The app showed (greyed) | The mock draws it as |
|---|---|---|
| Backup > Export to file, Import from file | both off, hover "It is built in a later wave." | two buttons that do nothing (`SET_PANES.backup`). Working-looking, not a dialog |
| Logs > Export | off, hover "Export arrives later" | an `Export` button next to Previous instance (index.html:1477), no behaviour |

Evict, Toolbox and App log are no longer removed: the owner chose "build before merging" and they are built in this PR (see the sweep table).

## Open pull request: what is wired

- Wired: `Api::draft_pull_request` (a typed `PullRequestDraft` plus the Git source: Argo CD or Flux
  owner, a linked repository, or a list to pick from) and `LinkedRepo`. They contact nothing.
- Wired in this wave: the Git host token and its check (`kubecortex-api` `git_host`), shown in Settings
  > Git hosts.
- Not wired: a `Open pull request` button. The production dialog of the mock (`openProdPr`) is not in
  the app: `pr_draft_slot` is empty and nothing calls `draft_pull_request`. Making the pull request
  needs a branch, the file edited (the draft is a typed change, not a patched file) and a commit on
  the host. That is its own wave; no control is drawn for it.

## Tasks (tests first; one commit each where it can be)

1. This plan.
2. Two flaky tests (below).
3. Removals with their test changes (Helm Install/Upgrade, High contrast, Watch reconnect, Reveal
   all keys, Backup buttons, Logs Export). Evict, Toolbox and App log were removed first and then
   built (owner, 2026-12-09). Expectations that
   change go in their own commit (as `wave-36-url` did) with the mock/NOTES provenance.
4. CLI tools: Detect with no tools, Remove. MCP Contexts: confirm before exposing a protected context.
   KEDA: test that Pause names the picked ScaledObject.
5. Updates: `kubecortex-core` `UpdateCheck` setting; `kubecortex-api` `updates` (feed fetch over the
   existing reqwest stack, offline gate checked, loopback tests); Settings > Updates.
6. Git hosts: `kubecortex-api` `git_host` (keychain items over the existing `Items` trait, GitHub
   `GET /user` check on an injectable base URL, loopback tests); Settings > Git hosts.
7. Render: `examples/f7_sweep.rs`, mock renders, PNG pairs in the scratchpad.

## Flaky tests (causes confirmed by running them under CPU starvation, `taskset -c 0` plus six busy loops)

1. `app::tests_w15_bulk::on_a_protected_context_there_is_no_bulk_sync`. The test waits for the last
   row (`preview-7`) and clicks `catalog`. The click goes to where the row was in the last frame, and
   the list is still moving: extra lines ("Still reading ...") come and go above the table, so the
   row sat at y 1031 in one frame and 1017 in the next (printed from the accesskit rects), the click
   landed on another row or on nothing, and "Application in" never showed. Failed 4 of 15 runs before.
   Fix: wait until no "Still reading" line is drawn, then click. Same race as the `tests_w29_home` fix
   (the data arrives after the heading). Assertions and bound are unchanged.
2. `screens::logs::tests::a_burst_that_overflows_the_ring_shows_a_marker_with_the_exact_count`. The
   harness draws a frame while it is built, so the view's first read could land in the middle of the
   script when the stream's thread starts late. The old `settle` helper then polled `LogsView::state`,
   a copy that only a frame refreshes, and waited for an end it could not see (10 s, "the script did
   not end"). `a_script_that_is_still_running_at_the_first_frame_is_waited_for` reproduces it on any
   machine (a 100 ms wait in the script); it failed before the fix. Fix: `probe_ended` builds the view,
   waits on the stream's own state, then builds the harness, so the first frame reads the whole script
   in one pull. The five burst tests use it. No assertion changed.

## Settings keys

`clusters.watch_reconnect` still parses and writes back unchanged (an older file keeps working); only
the control is gone. `Theme::HighContrast` is removed with its control: a file that says
`theme = "high-contrast"` now reads as an unknown value, so Settings shows its one-line "set to ...,
which this build does not know" notice and the default theme is used, the file left as it is
(`settings/mod.rs` `read_enum`). New keys: `[updates] check` ("off" default, "weekly") and
`last_checked`; `[git_hosts.github] login`, `connected_at`. The token is in no setting.

## Network code for Updates and Git hosts (rule E4: tests use a loopback server only)

`kubecortex-api/src/web/` holds one GET helper (`HttpClient`: no redirects, 10 s, 4 MiB body cap, the
Offline gate checked first, the `reqwest` client built per request so the app's TLS provider is
installed), the `WebClient` trait (the injection point), `updates.rs` and `git_host.rs`. No new
dependency.

- Updates: `GET RELEASE_FEED_URL` (one documented constant; the repository will be renamed later).
  The request carries no version, no identifier and no body. The reply is read as GitHub release JSON
  (`tag_name`, `html_url`, `draft`, `prerelease`); a draft, a missing tag, a non-version tag, a status
  other than 200 or a transport error is a typed `UpdateFailure`, never "up to date". Versions compare
  by semver 2.0.0 precedence. A link not on this repository's releases page becomes the releases page.
  Weekly asks when the user turns it on and then at start-up when `last_checked` is older than seven
  days or missing (`update_due`); a failed check does not retry until the next start. The time is
  kept in `[updates] last_checked`. Nothing is sent while Off.
- Git hosts: `GET <api>/user` with `Authorization: Bearer <token>` (marked sensitive; no redirects, so
  the token goes only to the host asked). The token is kept only after GitHub answers 200 with a
  login; 401/403 is "GitHub refused the token". The token goes to the OS keychain (service
  `kubecortex-ai-git-host`, `OsTokenStore`), the login and time to `[git_hosts.github]`. Remove deletes
  the keychain item first, then the setting; if the keychain cannot delete, the link stays. Errors
  scrub the token from transport text.
- `Api::with_web` / `Api::set_web` replace the client, token store, feed and GitHub base: the
  injection point for tests and headless renders (loopback server, in-memory keychain).
- The Offline gate is wired but never on: no app-level Offline switch exists yet (owner: follow-up,
  out of scope here).

## Mock differences kept (see the render comparison in the report)

- The mock's Git hosts pane has a "Branch prefix" row (`lens/`) and a "Repositories a pull request may
  target" row. The app draws neither: no code uses a branch prefix and the linked-repositories list
  is not in Settings. The mock's `lens/` must read `kubecortex/` (mock fix, not made in this PR).
- The mock's intro sentence about Copy patch / Create branch / Open pull request is replaced by one
  line saying opening a pull request from a production change is not in this build.
- The mock says "Connected as you"; the app shows the login GitHub named.

## Removed tests ledger

Every test that went, with the test that replaces it. Each removed test asserted that a control we
removed is drawn greyed with a reason; the replacement asserts it is not drawn. No assertion about a
control that still exists was removed or loosened.

| Removed test | File | Why | Replaced by |
|---|---|---|---|
| `high_contrast_is_disabled_with_the_later_wave_reason` | `screens/settings/tests.rs` | pinned the greyed High contrast | `appearance_offers_system_light_and_dark_and_no_high_contrast` |
| `watch_reconnect_is_disabled_because_the_engine_cannot_apply_it` | `screens/settings/tests.rs` | pinned the greyed Watch reconnect | `the_clusters_pane_has_no_watch_reconnect` |
| `watch_reconnect_shows_the_engines_reason_and_is_disabled` | `screens/settings/tests.rs` | same control, second wording | same test |
| `a_pane_that_is_not_built_shows_the_mocks_words_with_disabled_controls` | `screens/settings/tests.rs` | pinned greyed Backup buttons and the "later wave" reasons | `a_pane_that_is_not_built_shows_the_mocks_words_and_no_controls` |
| `install_and_upgrade_stay_disabled` | `screens/helm/tests.rs` | pinned greyed Install chart and Upgrade | `no_install_chart_upgrade_or_toolbox_control_is_drawn` |
| `install_and_upgrade_are_drawn_disabled` | `app/tests_wave6.rs` | same, through the app | `the_helm_screen_draws_no_install_chart_or_upgrade` |
| `export_is_dimmed_and_says_when_it_arrives` | `screens/logs/tests.rs` | pinned greyed Export | `no_export_control_is_drawn` |
| `follow_previous_instance_and_export_are_part_of_the_toolbar` | `screens/logs/tests.rs` | named Export | `follow_and_previous_instance_are_part_of_the_toolbar` |

Edited (expectation changed, same intent, in the F7 commit with the NOTES provenance in a comment):
`shell::sidebar::tests::the_built_entries_are_the_wave_1_3_4_5_6_10_and_11_screens_in_the_mocks_order`
(38 entries again: Toolbox and App log are built), `shell/tests.rs`, `app/tests_w22_menus.rs`,
`app/tests_w26.rs`, `app/tests_wave7.rs`, `pod_detail/tests.rs`, `kubecortex-api/src/settings/tests.rs`
(High contrast replaced by Dark in a round-trip), and the CLI and MCP pane tests that pinned the greyed
Detect, Remove and expose tick (now built, tested in `app/tests_w36_f7.rs`).


## Left for a follow-up (said plainly)

- KEDA Pause dialog panels ("managed by Flux", "What happens next is up to KEDA") are not drawn.
- Toolbox: no kubelogin row, no Sign in, no session state for auth plugins (needs running them).
- Evict: kube-core 4.2.1 cannot send preconditions on an eviction, so the confirmed identity is
  the pod UID re-read just before; the real 429 wording of a refusal is pending (shown as the
  server says it).
- The mock's pod buttons for Evict on a rejected dry run were tested, not rendered.
