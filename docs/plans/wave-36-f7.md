# Wave 36 (part): F7 sweep, no greyed-out "later" placeholders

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
| Helm "Toolbox" button on the no-`helm` notice | removed (no Toolbox screen) |
| Sidebar Toolbox and App log (drawn dimmed "Not built yet") | removed from the sidebar, `NavItem`, palette; `Screen::NotBuilt` goes with them |
| Appearance > High contrast | removed from the choices; an existing `theme = "high-contrast"` still parses (see "Settings keys kept") |
| Clusters > Watch reconnect ("Not available") | removed from the pane; the key still parses |
| Security > Secret values "Reveal all keys" | removed; the row says the rule in words |
| Backup > Export to file, Import from file (greyed) | removed; the pane keeps its words and "Not built yet" (see open question) |
| Workspaces, Collections, Audit panes ("Not built yet", no controls) | kept as words only, nothing greyed (see open question) |
| Logs > Export (greyed, "Export arrives later") | removed (Copy visible stays) |
| Pod detail > Evict (greyed, "Not built yet") | removed (button and More-menu row) |
| MCP server > Contexts: tick on a protected context (greyed, "later wave") | built: ticking asks first, in the row, then exposes (mock: "Ticking it asks you to confirm") |
| Pod detail Shell/Forward/Logs etc. off while reading, protected, web mode; Helm Roll back / Uninstall; Flux Reconcile on a suspended object; Argo/Flux A11 buttons; bulk actions with nothing ticked; forwards Copy/Open without a URL; Use selected; Lock when no system sign-in; token Copy | kept: all state-dependent, all say why |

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
3. Removals with their test changes (Helm Install/Upgrade/Toolbox, sidebar Toolbox and App log, High
   contrast, Watch reconnect, Reveal all keys, Backup buttons, Logs Export, Evict). Expectations that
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

## Settings keys kept

`appearance.theme = "high-contrast"` and `clusters.watch_reconnect` still parse and write back
unchanged (a settings file from an earlier build keeps working); only the controls are gone. A user who
had chosen high contrast keeps what they chose until they pick another theme; the app draws it as it
did (`app/wave7.rs` maps it to the same palette as before).

## Network code for Updates and Git hosts (rule E4: tests use a loopback server only)

- Updates: `GET <feed>` with the app's client (no redirects, 10 s, body cap, offline gate). The feed
  URL is a constant, `RELEASE_FEED_URL`; an owner decision is open (see report). The reply is parsed as
  GitHub release JSON (`tag_name`, `html_url`, `draft`, `prerelease`); anything else is a typed error,
  never "up to date". Weekly means: at launch, if the last check is older than seven days; the time is
  kept in `[updates] last_checked` in `settings.toml`. Nothing is sent while Off or while Offline.
- Git hosts: `GET https://api.github.com/user` with `Authorization: Bearer <token>`; the base URL is
  injectable. The token is stored only after GitHub answers 200 with a login; 401/403 is "GitHub
  refused the token". The login and the time are kept in `settings.toml` (`[git_hosts.github]`), the
  token only in the keychain (`kubecortex-ai-git-host` service). Remove deletes the keychain item
  first, then the setting.

## Removed tests ledger

Filled in as tests go (see the end of this file once the removals land).
