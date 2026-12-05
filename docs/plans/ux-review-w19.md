# KubeCortex AI mock: UX review (2026-12-01)

Reviewed: `design/mock/index.html` on main, after reading `design/mock/NOTES.md`, `docs/plans/ux-recheck.md` and `docs/plans/ux-review-w12.md` to avoid repeating findings already recorded there. An Opus reviewer worked from headless Chrome screenshots at 1440x900 and 1024x768, in light and dark (in `ux-review/shots/`). The real viewport is about 90 px shorter because of the browser chrome. Shots 45 and 46 came from a scratch copy of the mock; the repository was not edited.

Owner decisions this review keeps:
- The raspberry accent.
- Metrics as its own tab, with "Now" on it.
- The two metric sources are never merged.
- The pane goes full width under 1240 px.
- No bulk sync on protected contexts.
- The Wave 18 skeleton family.

## Top 10

### 1. Opening the Assistant hides or cuts figures in the list (M)

**What it looks like**
- At 1440 with the Assistant open (shots 16, 17):
  - Pods CPU shows bars with no figures.
  - Memory, Node and Age run off the edge with no hint.
  - "Live · 15 pods" wraps.
- At 1024 with no panel (shot 26): cells read "182r", "4r" and "3r". This is the same cut UXW12-6 called a wrong number.
- At 1024 with the Assistant open (shot 28): only the Name column is left, and the header takes three lines.

**Why it matters:** a cut figure reads as a different value, and a bar with no figure implies the value is known.

**The fix**
- One column-priority model, applied whenever a right-hand panel or the window narrows the list.
- Priority order: Name, Status, Ready, Restarts, CPU figure, Memory, Namespace, usage bar, Node, Age.
- Columns drop whole and are never cut.
- A "3 columns hidden" chip opens Columns.
- Under 1240 px, the Assistant overlays the list at full width.

### 2. Overview says "11 / 15 Pods running"; the data has 10 running (S, verified)

- `PODS` has 10 Running, 2 CrashLoopBackOff, 1 ImagePullBackOff, 1 Pending and 1 Completed.
- The card's breakdown "3 failing, 1 pending, 1 completed" adds up to 16.
- **The fix:** derive the card from the data, and add a check that each breakdown sums to its total. The app should have the same check, as a test.

### 3. The dock terminal can be on a different context than the screen (S/M)

- On protected prod-payments, the active dock tab is "kubectl: staging-eu", and a small coloured square is the only cue (shots 34, 46).
- **The fix**
  - A notice in the dock, in the context's colour: "This terminal is on staging-eu. You are viewing prod-payments.", with a Switch button.
  - A context chip on each dock tab.
  - Ctrl+J focuses the most recent tab that belongs to the current context.

### 4. A selected row and an error look the same colour (S)

- Measured contrast between them:
  - Light: accent-soft #FBEAF3 vs bad-soft #FCE8E6 is 1.02:1.
  - Dark: accent #F27AB9 vs bad #F08479 is 1.00:1.
- So selected rows, the Logs pod chips, the mesh-proxy chart series, the protected strip and Topology's borders in dark all read as errors.
- **The fix (raspberry stays)**
  - Use the accent only for focus, primary buttons, the tab underline and a 3 px selected-row bar.
  - The row fill becomes --sheet-3.
  - Pod chips become neutral, with a dot.
  - Charts use a categorical palette with no red or pink.
  - In dark, move --bad toward hue 10–15°.

### 5. Stale or disconnected rows look live (S/M)

- Only the header says "Stale since 14:02:10". The values and pills look the same as when live (shot 22).
- **The fix**
  - While stale or disconnected, point-in-time cells use --ink-3 and pills become outlines.
  - The CPU and Memory headers add "as of 14:02:10".
  - Names and ages stay at full strength.

### 6. The Assistant drawer spends its height on chrome (M)

- The conversation list and the six-line contract push the answer down to y≈500 of 750 (shot 16).
- **The fix**
  - Conversations move into a header menu.
  - The full contract shows in the empty state and the first time each session.
  - After that, one persistent line: "Reads only · proposes, you confirm · sends to api.example.com ⓘ". This keeps the host visible (D6).

### 7. The pod action bar (S/M)

**What it looks like** (shot 05)
- Seven equal buttons wrap onto three rows in a 380 px pane.
- Evict and Delete sit next to Edit.
- Evict uses the same "open externally" icon as Drain.
- The header says "1 restarts".

**The fix**
- The row becomes Logs, Shell, Forward, Edit, then More.
- More holds "Ask in your AI CLI", a divider, then Evict… and Delete… in red.
- In the expanded pane, Evict and Delete stay visible but are set apart on the right.
- Give Evict its own icon.
- "1 restart".

### 8. Overview hierarchy (M)

- Four 170 px cards come before "Needs attention". At 1024 the cards wrap 3+1, and "Needs attention" starts at y≈455 (shots 01, 25).
- **The fix**
  - A strip of four tiles about 72 px tall.
  - "Needs attention" takes the left two-thirds, and Capacity sits on the right.
  - Under 1240 px: a 2x2 grid, then "Needs attention" at full width.

### 9. Sidebar count pills turn the whole total red (S)

- "Nodes 4" is red when 1 node is not ready.
- **The fix:** a neutral total plus a red count of what is bad, for example "Pods 15 ●4" and "Nodes 4 ●1".

### 10. Bulk controls that do nothing, or stay on when they shouldn't (S)

- Protected Pods still shows the tick column, against the Wave 17 Argo precedent (shot 34).
- The red "Delete selected" button stays visible during loading, empty and nothing-ticked states.
- The hint bar shows `Del` during loading and errors.
- **The fix**
  - No ticks on protected contexts.
  - The bulk bar appears only when something is ticked.
  - The hint bar lists only keys that act right now.

## By area

### Information hierarchy
- **Home and Settings:** both keep the cluster sidebar, so Settings has three navigation columns. Hide it on both.
- **Pane header:** it shows "Pod" and then "Pod in checkout on staging-eu". Drop the first.
- **Metrics tab:**
  - The sample line repeats under all five charts. Say it once, and repeat it on a chart only when that chart differs.
  - Put "Now" inline on one row, so the side pane shows a chart above the fold.
- **Error card:** put Reconnect, Connection details and Copy error inside the card.
- **Logs header:** it wraps at 1440. Move Follow/Paused, Previous instance and Export into the toolbar.

### Density and typography
- **Chart text:** chart ticks render at about 7 px and Topology labels at about 8–9 px at "100%". Lay text out in screen pixels: at least 11 px for ticks and 12 px for node names.
- **Topology:** the graph uses only the top 150 of 650 px. Open at Fit, capped at 1.0, and use a swatch legend.
- **Status bar:** show freshness there only when it differs from the header.
- **Row height:** prioritise the compact row setting (about 28 px).

### Navigation
- **Narrow pane:** add "← Pods (15)".
- **Sidebar:** let it collapse to icons with Ctrl+B. Today it takes about 30% of a 1024 window.
- **Settings:** rename "Context" to "This context", and use the app's own dropdown instead of the native `<select>`.

### States
- **Empty state:** make it scope-aware. "No pods in this cluster", "the namespace has no pods" and the "All namespaces" chip currently disagree.
- **Hint bar:** make it state-aware.
- **Wave 18 open questions:** the reviewer agrees with every recommendation except the crest colour, where it recommends a neutral crest because of finding 4.

### Copy
- "1 restarts" → "1 restart".
- "No pods are shown, because none of them would be current." → "Pods are hidden because the last read can't be trusted as current."
- Use one string for the AI CLI entry: "Ask in your AI CLI".
- "+ gateway pods" → "Add payments-gateway pods".
- The Metrics source helper text should follow the selected segment. Disabled segments get a "later" tag and a reason.
- Shorten the Topology warning box.

### Accessibility
- **Colour-only meaning:** the Logs histogram has no legend or axis, and chart series are told apart only by colour. Add a legend and axis, and give series end labels or dash patterns.
- **Hit targets:** give tab ×, Expand and Close 24 px hit areas.
- **Focus:** check that focus is trapped and restored in the pane, the drawer and dialogs.

### Dark mode
- Solid overall.
- The main fix is the accent/bad collision. Topology's bad border looks pink.

### Narrow widths
- See findings 1 and 8.
- Collapse the filter to an icon that opens on `/`.
- Shorten dock tab names from the middle, so the context name stays visible.

### Polish
- After a delete, show an inline note on the row until the watch confirms it.
- "Copy as kubectl" on fact rows.
- Remember the Metrics range per context.

## Quick wins (under an hour each)
1. Change "11 / 15" to 10 / 15, derived from the data.
2. "1 restart".
3. A scope-aware empty-state title.
4. Keep `Del`, `S` and `Enter` out of the hint bar during loading, error and empty states.
5. Hide "Delete selected" until a row is ticked, and remove the ticks on protected contexts.
6. Neutral pill totals plus a red count of what is bad.
7. Selected row: --sheet-3 fill plus a 3 px accent bar.
8. Recolour the mesh-proxy chart series.
9. A distinct icon for Evict.
10. Settings helper text that follows the selected segment, plus a "later" tag.
11. Topology opens at Fit, with a swatch legend.
12. Move the Logs header actions into the toolbar.
13. Show the chart sample line once.
14. Drop the duplicate "Pod" label.
