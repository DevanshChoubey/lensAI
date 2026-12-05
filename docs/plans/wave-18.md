# Wave 18: skeleton shimmer for loading

Design: `design/mock/NOTES.md` section "Wave 18: loading (skeleton shimmer, 2026-12-01)", the mock's
"W18 skeleton shimmer" CSS and "Wave 18" JS blocks, and the shots in `design/mock-shots-w18/`.
The owner approved the design on 2026-12-01. This plan records the decisions, what is built, what
is kept, what waits, and the checks the build made.

## Owner decisions (2026-12-01, all approved)

1. **Sweep.** One diagonal (105 degrees) soft crest with a faint raspberry (accent) lead, period
   1.4 s, phase-locked across the whole window: the gradient is computed in screen space from one
   shared clock, so every skeleton shows the same continuous sweep.
2. **The header's freshness edge sweeps while connecting.**
3. **Reduce motion.** Settings > Appearance > "Reduce motion": Follow system, Reduce, Full motion.
   Reduced means no sweep and a slow opacity pulse at 10 fps; it also stops the live dot (the app
   has no spinners). "Follow system" is claimed only on platforms where egui/winit report the OS setting;
   where they do not, it behaves as Full motion and the hint says the OS setting is not reported
   (see "Follow system, per platform"). Persisted like the other Appearance settings
   (`appearance.reduce_motion` in `settings.toml`).
4. **Pane action buttons while reading** are real buttons drawn disabled, with the hover text
   "Available once the <kind> has been read". They are not bars, so nothing shifts when the read
   lands.
5. **Pod pane refresh keeps the shown data**, marked "Reading again", instead of replacing it
   with "reading". This changes `pod_detail/mod.rs` `refresh` (started with a failing test).
6. **Confirmation dry-run waits keep their text.**
7. **Table skeletons:** ten rows fading out, column-shaped bars matching each list's real columns
   (a long bar for names, a pill for status with no status colour, a short bar for numbers), real
   headers kept.
8. **Refresh marker:** "Reading again · N <things> as read at hh:mm:ss" on the snapshot edge.
9. **States kept as they are:** first detection, sign-in, lock, Twin investigating, terminal and
   AI CLI connecting, Connections, confirmations, port forward reconnecting.

## Rules from the design (rule A1)

- Skeletons only when nothing has been read yet. A view that has data and is read again keeps it.
- Bars only: never a fake number, name or chart line. Rows fade, so the bar count is not a count.
- A pane shows the real kind, namespace, context and name of what was clicked (that is the
  request, not a read).
- Sidebar counts show a shimmer pill, never 0.
- Each loading region has a label "Reading <what> from <context>... N s", its line reserved from
  the first frame, shown after 2 s, amber from 15 s (`SLOW_CONNECT`) with "No answer from the API
  server yet".
- Timeouts use the existing failure cards and wording. No new failure text.
- Repaint: `request_repaint_after(33 ms)` while a skeleton is visible, about 100 ms in the pulse,
  nothing when no skeleton is visible. The clock is injected, so tests are deterministic.

## Build

- One shared module, `crates/kubecortex-app/src/skeleton/`: the clock and phase, the screen-space
  gradient (`crest`), the bar shapes, the table, pane and label parts, the per-frame state and the
  single repaint decision. No new crates.
- `kubecortex-core`: `ReduceMotion` setting. `kubecortex-api`: read and write `appearance.reduce_motion`.

## Chart skeletons (built after Prometheus phase 2)

Done on `wave18/chart-skeletons`, on top of Prometheus phase 2, for the pod, node, workload and
PVC Metrics tabs (`screens/metrics/loading.rs` draws the region; `screens/charts` draws a chart in
the `Loading` body). A chart nothing has been read for draws its real title and unit, the axis
frame with its times, and `skeleton::area` in the plot (no line, no value tick), with a bar named
"reading" where the header figure goes. One label above the charts, "Reading history from
Prometheus... N s" (the mock's `skCap`, shots 10 and 11), uses the shared 2 s and 15 s rules and
counts from the call that sends the range query (`Api::now()` in `ask_history`, kept with the
pending ticket). The region is named "Loading history from Prometheus" from the first frame.
Reduce motion uses the shared pulse, and the shared repaint decision (33 ms, 100 ms in the pulse,
none once the data lands).

- A range change (or a new source) is a new question: the skeleton, and the count starts again.
- A Read again of the same range keeps the drawn charts, with their own "sampled" lines, until the
  new answer lands (decision 10, approved 2026-12-01). One marker sits under the History header:
  "Reading again - history as read at hh:mm:ss - N s", then "Charts stay as last read until the new
  answer arrives." N counts from the re-read request on the injected clock; from 15 s the marker is
  amber and adds ". No answer from the API server yet". Its region is named "Reading history
  again", the cached notice is hidden while it shows, and it repaints about once a second (not the
  skeleton's 33 ms). Built in `screens/metrics/reread.rs`; the pod, node, workload and claim tabs
  use it. Only an answer that says when it was read is kept (a no-volume, unsupported or unread
  answer has no read time, so its re-read shows the skeleton).
- A re-read that is lost keeps the charts (decision 11, approved 2026-12-01): a bad notice above
  them, "History was not read again" with "The request stopped before Prometheus answered. The
  charts below are as read at hh:mm:ss, not now." and a Read again button. The first read that is
  lost is unchanged ("History was not read", nothing drawn).
- Kept as they are: the "Now" row, every error, Unsupported and forbidden state, first detection,
  and the Overview capacity rings.
- Tests: `screens/metrics/tests_reread.rs` (marker, slow, repaint, range change, lost),
  `screens/charts/tests_loading.rs` (frame, no line, area, pulse) and
  `screens/metrics/tests_w18.rs` (one per tab family, label timing, count from the query, range
  change, same-range read again, Reduce motion, repaint). Existing tests changed: n03, w02, v02
  and `loading_draws_axes_and_no_values` waited for the old line "Nothing is drawn until
  Prometheus answers. An empty chart here is not zero."; the design replaces it with the label
  and the region's name, so they wait for the region name instead and keep every other assertion.

## Follow system, per platform

Checked on 2026-12-01 against the pinned versions (egui 0.36.2, egui-winit 0.36.2, eframe 0.36.2,
winit 0.30.13): a search of their sources for any reduced-motion, prefers-reduced-motion,
client-area-animation or accessibility-display query finds nothing. egui exposes `Style::animation_time`
only, and winit reports the theme (`Window::theme`) but no motion preference.

| Platform | Reported by egui/winit | Follow system behaves as |
| --- | --- | --- |
| Linux (X11, Wayland) | no | Full motion |
| Windows | no | Full motion |
| macOS | no | Full motion |

The app keeps one seam, `skeleton::system_reduce_motion()`, which returns `None` (not reported).
When a platform starts reporting it, that one function changes and the pane's hint follows
(`None` produces the "not reported" hint). KubeCortex AI adds no crate and reads no system file to find
out.

## Kept as they are (owner decision 9)

First detection, sign-in, lock, Twin investigating, terminal and AI CLI connecting, Connections,
confirmations (including the dry-run waits, decision 6), port forward reconnecting.

## Tests

Provenance for every expected value is `derived` from the approved design (NOTES section above and
the mock's CSS stops) and the rules named in each test.

Kittests (all `derived` from the decisions above and rule A1):

- `screens/tests_w18.rs`: a first read is a skeleton under the real headers with no row text;
  the label is hidden under 2 s, shown at 2 s and amber at 15 s (injected `TestClock`); a failure
  is the existing card, not a skeleton; a refresh keeps the rows with "Reading again, N things as
  read at ..."; the sidebar count is a shimmer pill, never 0.
- `screens/pod_detail/tests.rs`: a refresh keeps the shown pod and the line says "reading again";
  while the pod is first read the pane buttons are disabled with the hover text and bars stand in
  for the status.
- `app/tests_w18_motion.rs`: the setting picks the motion (Follow system is Full where nothing is
  reported); choosing Reduce in Settings is saved and switches to the pulse; 33 ms repaint (100 ms
  in the pulse) while a skeleton is visible, none when none is.
- `screens/settings/tests.rs`, `kubecortex-core` and `kubecortex-api` settings tests: the three-way choice,
  its file spelling, read back, and an unknown value reported.
- `skeleton/tests.rs`, `skeleton/crest.rs`: label state and words, the repaint decision, the
  gradient numbers worked by hand, and one phase at one clock and one screen point.

Existing tests changed, each because of an approved decision (never to get green):

- `screens::tests::a_watch_that_has_not_answered_is_connecting_not_an_empty_table`: the old
  "Connecting to lab" card is replaced by the skeleton (decision 7); "Restarts" is now a real
  header (kept on purpose), so the "no Restarts" assertion was dropped and the no-rows and
  "No pods in" assertions stay.
- `screens::events::tests::connecting_forbidden_and_empty_are_their_own_states`,
  `screens::nodes::tests::an_empty_live_list_says_so_and_a_hanging_one_says_connecting`,
  `screens::problems::tests::no_answer_yet_is_connecting_not_no_problems`: the card's title is now
  the region's name "Loading <kind> from <context>" (decision 7).
- `app::tests_wave6::a_topology_still_connecting_...`, `screens::topology::tests::a_connecting_outcome_...`:
  the topology card is a skeleton named "Loading the topology from <context>"; the awaited kinds and
  "This is not an empty cluster." stay as the caption.
- `screens::logs::tests::a_stream_that_never_answers_stays_connecting`: the card is log-line bars
  named "Loading the log from <context>"; "Log stream: connecting" is unchanged.
- The pod refresh test `the_read_is_a_snapshot_that_says_how_old_it_is_and_refresh_reads_again`
  is unchanged and still passes (decision 5 keeps the data and then replaces it).

Not built (needs owner approval or waits): the YAML and Helm-tab regions use the shared block
skeleton only where listed in the report. Chart skeletons are built (see above).

Second pass (follow-up): a refresh keeps the rows of secrets, generic kinds, namespaces, problems,
CRDs, the ops screens and Helm, marked "Reading again" with the time they were read. Every list's
skeleton wears its own headers. The pod pane label counts from when the read was asked (injected
`Api::now`). Reduce motion pulses the header edge slowly. Changed existing test:
`screens::problems::tests::no_answer_yet_is_connecting_not_no_problems` asserted no `Severity`
header while loading, which decision 7 reverses; it now asserts the header shows and no row does.
Known gaps: `Running::show` keeps its `#[expect(clippy::too_many_lines)]`; ops rig, Wave11
bookkeeping and YAML, logs and kinds-detail request-time tests are not written.
