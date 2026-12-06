# UX recheck (2026-11-30)

The owner tried the app on a real cluster and asked: "where is the option to close the tabs ... how can you forget
something so simple?? let's do a recheck of all such ux issues and change mock then change app". This is that
recheck. The mock is changed first, in `design/mock/index.html`, and the app follows (rule F5, mock first).

Sources:
- the owner's screenshots of the real app (2026-11-29/30). Their cluster names are not repeated here.
- the app rendered from its own examples: `cargo run -p kubecortex-app --example polish|terminals|topology|side_pane --offline`.
- the mock in headless Chrome at 1440x900 and 900x700, dark and light.
- the app source, where it shows a behaviour: `shell/tabs.rs`, `dock/strip.rs`, `shell/rail.rs`, `keymap/`.

What we expect is what users of tabbed desktop tools and editors are used to. It is a clean-room
expectation (rule F5): nothing is taken from any Kubernetes desktop app's look, wording or icons.

Severity:
- **blocker**: the owner cannot do a basic thing, or the screen is unreadable with real data.
- **major**: it works, but a demanding user hits it within minutes, or it looks broken or stuck.
- **minor**: polish.

The "Mock" column is the deep link to the drawn state. Add `&theme=dark&mockmin=1` for screenshots. Open the link
in a fresh tab: deep links are read when the page loads.

Counts: 3 blockers, 14 majors and 16 minors (33 issues), plus 2 that are fixed on another branch.

## Tabs (main tab bar)

| Id | Sev | Screen | Problem | Fix | Mock | App task |
|---|---|---|---|---|---|---|
| UXR-T1 | blocker | Tab bar, every screen | The close cross is drawn only on the selected or hovered tab, at 18 px in the faintest ink. The owner could not find it. The last tab cannot be closed at all (`closable = tabs.len() > 1`). Closing the active tab jumps to the first tab, not a neighbour. The mock had the same hover-only cross. | Every tab has a cross, always visible: faint at rest, full ink on hover or when selected. Middle click closes a tab. Closing the active tab selects its right neighbour, or the left one when it was last. The last tab can be closed too. With no tabs open, the sheet shows "No open tabs", recently closed tabs and Ctrl+K. | `#screen=pods&tabs=many`, `#tabs=none` | `shell/tabs.rs` `tab_button`: the cross is painted *before* the selected tab's fill, so the fill covers it. That is why the owner saw no cross even on the selected tab (`target/polish/1440x900-dark-pods.png` shows none). Paint the fill first. Draw the cross on every tab (not only `selected \|\| hovered`), make middle click close, and drop the `tabs.len() > 1` gate. `shell/mod.rs` `apply_tab`: select the neighbour, not `first()`. Add an empty-sheet state when no tab is open. |
| UXR-T2 | blocker | Tab bar | With 12 or more tabs, the strip scrolls sideways with its bar hidden (`ScrollBarVisibility::AlwaysHidden`). Nothing shows that tabs are off screen, tabs never shrink, and the active tab can sit out of view. | Tabs shrink to 112 px, with an ellipsis and the full label in a tooltip. Past that, the strip scrolls, with left and right chevrons (only while it overflows) and an "All tabs (N)" button. That button opens a list you can filter, with a cross on each row. The mouse wheel scrolls the strip, and the active tab is always scrolled into view. | `#screen=pods&tabs=many`, `#screen=pods&tabs=many&tabmenu=list` | `shell/tabs.rs`: min/max tab width with truncation and a hover tooltip; chevrons and an All tabs popup when content is wider than the strip; `scroll_to_me` on the selected tab. |
| UXR-T3 | major | Anywhere | No keyboard way to close, reopen or cycle tabs. | Ctrl+W (and Ctrl+F4) closes the active tab, and Ctrl+Shift+T reopens the last closed one (a session stack of 20, kept per context). Ctrl+Tab and Ctrl+Shift+Tab move to the next and previous tab, as do Ctrl+PgDn and Ctrl+PgUp. Ctrl+1…8 picks tab N and Ctrl+9 the last tab. Ctrl+Shift+PgUp/PgDn moves the active tab. None of these fire while the terminal has focus: they go to the shell, where Ctrl+W deletes a word. In a browser the page cannot take Ctrl+W, Ctrl+Shift+T or Ctrl+Tab, so the mock offers the same actions in the tab menu. | `#keys=1` (keyboard map, Tabs group) | `keymap/`: add the entries, scoped to "not in terminal or text field". Add a closed-tab stack to `Shell`, with tests derived from this table. |
| UXR-T4 | major | Tab bar | Right-clicking a tab does nothing. | A context menu with Close (Ctrl+W), Close others, Close tabs to the right, Close all, Pin tab / Unpin tab, Reopen closed tab (Ctrl+Shift+T) and Copy name (object tabs). Close others, Close all and Close tabs to the right keep pinned tabs. | `#screen=pods&tabmenu=ctx` | `shell/tabs.rs`: `response.context_menu(...)` with these items, which report `TabAction`s the shell applies. |
| UXR-T5 | major | Tab bar | Every screen visited opens a tab of its own (`if !tabs.contains(item) push`). The owner had a dozen tabs after a few minutes, though they had opened none on purpose. | Navigating from the sidebar, the palette or a letter key reuses the active tab while it is a *preview* tab (italic label, not yet used). It becomes a kept tab once you filter, sort, select a row, double-click its label or pin it. Ctrl+click or middle click on a sidebar item always opens a new tab. Owner decision: on by default. | `#screen=pods&tabs=many` (the last tab, Events, is a preview tab) | `shell/mod.rs`: a `preview: bool` per tab, replace-or-push on navigation, and promote the tab on the events listed. |
| UXR-T6 | minor | Tab bar | No pinned tabs. | Pin tab from the menu. A pinned tab sits on the left and shows a pin instead of the cross. Close others and Close all keep it, and Ctrl+W on it says "Pinned: unpin to close". | `#screen=pods&tabs=many` (Overview is pinned) | `shell/mod.rs`: a `pinned` flag, kept first in order. |
| UXR-T7 | minor | Tab bar | Tabs cannot be reordered. | Drag a tab to move it, or press Ctrl+Shift+PgUp/PgDn. Pinned tabs stay in front of unpinned ones. | not drawn (drag), keys in `#keys=1` | `shell/tabs.rs`: drag and drop between tabs (egui `dnd_drag_source`). |
| UXR-T8 | minor | Tab bar | Long tab labels (object tabs, "Logs: …") are cut with no tooltip. A pod name cut at the end loses the hash, which is the part that tells pods apart. | Object names in tabs use a middle ellipsis (keep the start and the hash). Every tab has a tooltip with the full label and the full context name. | `#screen=pods&tabs=many` (the Logs tab) | `shell/tabs.rs`: a middle-ellipsis helper and `on_hover_text`. |
| UXR-T9 | minor | Tab bar, context switch | All tab marks repaint in the new context's colour on a switch, and the tab set is shared by every context. Coming back to a context does not restore what you had open there. | Each context keeps its own tab set for the session. Switching swaps the set, so tabs never show one context's work under another's colour. | not drawn (behaviour) | `shell/mod.rs`: `BTreeMap<ContextId, Tabs>`. |

## Terminal dock

| Id | Sev | Screen | Problem | Fix | Mock | App task |
|---|---|---|---|---|---|---|
| UXR-K1 | major | Dock | The app draws a cross only on the selected dock tab. The mock had none at all, though its own text says "kept until you close the tab". There is no middle click and no menu. Closing a live session or a node shell gives no warning, and closing a node shell deletes a privileged pod. | A cross on every dock tab, middle click to close, and a context menu: Close, Close others, Close all, Reconnect (ended sessions) and Copy all text. Closing a live pod shell asks "End the shell in <pod>?". Closing a node shell asks, and says its privileged pod is deleted. Ended sessions close without asking. Ctrl+Shift+W closes the active dock tab while the dock has focus. | `#screen=pods&dock=1&dockmenu=1`, `#screen=pods&dock=1&dockclose=2` (node shell), `&dockclose=1` (live shell) | `dock/strip.rs`: a cross on every tab, middle click, `context_menu`, and a confirmation for live and node-shell sessions (node shell goes through the existing confirmation, `confirm/node_shell.rs`). |
| UXR-K2 | major | Dock | The dock has one fixed height. In the owner's shot it takes a quarter of the window, mostly empty, and it cannot be made taller to read a long output. | A drag handle on the dock's top edge (120 px to 75% of the window). Double-clicking the handle, or the Maximise button, toggles a maximised dock. The height is kept for the session. | `#screen=pods&dock=1&dockH=420`, `#screen=pods&dock=1&dockmax=1` | `dock/mod.rs`: a resizable top panel (`egui::TopBottomPanel::bottom(..).resizable(true)` with min/max) and a maximise toggle. |
| UXR-K3 | major | Dock, pod shell | An exec into an image with no shell ends as a raw runtime error in one several-hundred-character amber line ("executable file not found in $PATH"). The designed "This container has no shell" card is never shown. | Treat the runtime's "executable file not found" and "no such file or directory" answers for each shell tried as the NoShell state. Wrap long session-ended text. | `#screen=pods&term=noshell` (already in the mock) | `kubecortex-api` exec: classify that message as `NoShell`, with an `observed` fixture (the runtime's wording with ids removed). `dock/body.rs`: wrap the ended line. |
| UXR-K4 | minor | Dock | An ended session says what happened and nothing more. | Reconnect (a new session on the same target) and Close tab under the ended line. The tab gets a grey "ended" dot. | `#screen=pods&term=ended` | `dock/body.rs`: two buttons. `dock/tab.rs`: an ended mark. |
| UXR-K5 | minor | Dock (collapsed) | With no sessions, the collapsed dock bar is an empty strip with a lone "+" at its far left (owner's shot). | The bar reads "No terminal sessions" with a "New terminal" button. With sessions open, it shows "Terminal · N sessions". | `#screen=pods&dockclosed=0,1,2` | `dock/strip.rs`: empty-strip copy. |

## Contexts and rail

| Id | Sev | Screen | Problem | Fix | Mock | App task |
|---|---|---|---|---|---|---|
| UXR-C1 | blocker | Sidebar context card, rail, page scope chip, pod "on …" line, status bar | Cloud context names (whole ARNs) overflow. The card is cut mid-character, with a raw id on its second line. Rail labels ("arn:aws:") wrap over the badge, every badge reads "AA", and the scope chip, the pod line and the status bar print the whole ARN. Later builds use `ContextDisplay` in some places, but not all of them. | The display name (`ContextDisplay.name`) is used everywhere a context is named. The full name appears only in tooltips, in the context switcher (small mono line, middle ellipsis), on Connections and as a wrapped second line in confirmations, and is never cut without a tooltip. A name `ContextDisplay` does not recognise is shown as written, with a middle ellipsis. | `#screen=pods&ctxset=long&ctxcur=0` (cloud name is current), `#screen=pods&ctxset=long&ctxcur=7` (unparsed name), `#screen=pods&ctxset=long&ctxsw=1` | Find every `c.full` and context `name` drawn in `shell/`, `screens/pod_detail/`, `screens/*` header chips and `shell/status.rs`, and use the display name there. Add a middle-ellipsis label helper and a test per place, derived from this row. |
| UXR-C2 | major | Rail | Two contexts can look identical. The rail label is the first dash segment (`tile_label`), so `prod-a` and `prod-b` both read "prod". The same cluster name in three regions gets the same label three times, and colliding names share initials. | `kubecortex-api` gives each listed context a rail label and initials that no other listed context has. Rule: (1) the first segment, if no one else has it; else (2) the last segment, if unique; else (3) the first and last segments, "first·last", cut to 9 characters; else, when the names are equal, (4) the name plus a short region ("pay·euw1"), then the account's last 4 digits. Initials follow the same rule. The tooltip always has the full name. | `#screen=pods&ctxset=long` | `kubecortex-core/context_display.rs`: `assign_rail_labels(&[ContextDisplay])`, with `derived` tests written from the rule above. `shell/rail.rs`: draw the given label (retire `tile_label`). |
| UXR-C3 | major | Sidebar context card | The card's up-down caret looks like a switcher, but a click opens the Connections page. With a dozen contexts the only quick switch is hunting through the rail. | Clicking the card (or pressing C) opens a switcher popover. It has a search field, then rows with the badge, display name, where it runs, the full name (mono, middle ellipsis, tooltip), the last-seen state and Alt+N. Manage connections is at the foot. Enter switches and Esc closes. | `#screen=pods&ctxsw=1`, `#screen=pods&ctxset=long&ctxsw=1` | `shell/sidebar.rs`: the card opens a popup (`egui::Popup`) instead of navigating. Add `C` to the keymap. |
| UXR-C4 | minor | Rail | With a dozen or more contexts the rail runs out of height. Nothing says it scrolls, and the bottom items (Assistant, Theme, Settings) can be pushed off. | The context tiles scroll between Home/Twin and the bottom group, which stays pinned, with a fade at the scrolling edge. The current context is scrolled into view. | `#screen=pods&ctxset=long` | `shell/rail.rs`: a `ScrollArea` around the tiles only. |

## Freshness and feedback

| Id | Sev | Screen | Problem | Fix | Mock | App task |
|---|---|---|---|---|---|---|
| UXR-F1 | major | Every list and detail (freshness line) | "Snapshot, read 66m ago" next to a 16 px refresh icon looks stuck: nothing says what to do. A stale or disconnected line says "reconnecting" but gives no way to act. | The line always ends in an action with a label. Snapshot: "Refresh (F5)". Stale: "Reconnect now", with the attempt number and when the next try is due (from `kubecortex-api`). Disconnected: "Reconnect", with the reason. | `#screen=pods&fresh=snapshot`, `&fresh=stale`, `&fresh=down` | `shell/freshness.rs`: a labelled button per state that calls the existing refresh/reconnect. Show the next-retry time only when `kubecortex-api` reports it. |
| UXR-F2 | minor | Pod detail, Logs tab | The header says "Snapshot" while the Logs tab says "Streaming". Both are true, but neither says what it refers to. | Name the subject: "Pod: snapshot, read 14:05". The log toolbar says "Log stream: live". | not drawn (wording) | `screens/pod_detail/`: subject on both labels. |
| UXR-F3 | minor | Status bar | The freshness word at the bottom right is plain text. | Make it a button that opens the context's connection details. When stale or disconnected, it offers Reconnect. | `#screen=pods&fresh=stale` (status bar) | `shell/status.rs`: a clickable label. |

## Panels and Topology

| Id | Sev | Screen | Problem | Fix | Mock | App task |
|---|---|---|---|---|---|---|
| UXR-P1 | major | Topology | The details panel is always open, even with nothing selected ("Select a node to see…"), and has no Close. With the Assistant panel open as well, the canvas gets under half the window (owner's shot). | The details panel opens when a node is selected and has a Close button (Esc also closes it). With nothing selected, the canvas takes the full width. Resizing right-hand panels is done on another branch (UXR-E2). | `#screen=topology&tsel=none`, `#screen=topology` (selected, with Close) | `screens/topology/`: an `Option` selection, a panel shown only with `Some`, Close, and Esc. |
| UXR-P2 | minor | Topology | The "Showing N of M objects" banner takes a tall block above the canvas and cannot be collapsed. | One line ("Showing N of M · K hidden · Choose namespaces") with a Details disclosure. | not drawn | `screens/topology/`: a compact banner. |
| UXR-O1 | major | Topology | There is no pan, zoom or fit. A graph larger than the panel is cut at the bottom, and nothing says it scrolls (owner's shot). | Drag the background (or Space+drag) to pan, and use the wheel to scroll. Ctrl+wheel zooms toward the pointer. Bottom-left controls: zoom out, the zoom level (click for 100%), zoom in and Fit. Ctrl+= and Ctrl+- zoom, and Ctrl+0 fits, while the canvas has focus. Selecting a node scrolls it into view. | `#screen=topology`, `#screen=topology&tzoom=150` | `screens/topology/`: an `egui::Scene` (or a transform with a pan/zoom state) and the control cluster. |
| UXR-O2 | major | Topology | Node names are cut at the end ("checkout-api-canary-…"), and the ready count sits in the same text, so it gets cut too ("… 0…"). There is no tooltip. | The ready count is its own pill on the right and is never cut. The name gets a middle ellipsis, so the end that tells nodes apart stays. A tooltip gives the kind, namespace, full name and readiness. | `#screen=topology&names=long` | `screens/topology/`: draw readiness separately, use the middle-ellipsis helper, `on_hover_text`. |

## Lists and tables

| Id | Sev | Screen | Problem | Fix | Mock | App task |
|---|---|---|---|---|---|---|
| UXR-L1 | major | Problems, Pods and every list with object names | Long object names are cut at the end. Pods from one ReplicaSet then read identically, because the hash, the part that differs, is cut (owner's Problems shot). There is no tooltip. | Object names use a middle ellipsis (keep the start and the generated suffix). The full name is in a tooltip and Copy name is in the row menu. Columns can be resized (UXR-L2). | `#screen=problems&names=long` | `screens/table.rs`: a middle-ellipsis cell for name columns and `on_hover_text`. |
| UXR-L2 | major | Every table | Headers do not show what they are sorted by, cannot be clicked to sort, and columns cannot be resized. | Clicking a header sorts by it (a caret shows which column and which way; stable sort, rule A7). A second click reverses the order, and a third goes back to the order the backend gave. Drag a column divider to resize (min 48 px), and double-click it to fit. Sort and widths are kept per screen for the session. | `#screen=pods&sort=-rs` (restarts, descending), `#screen=pods&sort=name` | `screens/table.rs`: `TableBuilder` with resizable columns and a sort state. Sorting is display order only, applied to the rows `kubecortex-api` returned (rule C5). |
| UXR-L3 | minor | Logs | Long log lines run off the right edge, with no horizontal scrollbar and no Wrap button in sight (owner's shot). | A Wrap toggle in the log toolbar (W), and a horizontal scrollbar when lines are not wrapped. | already in the mock (`W`) | `screens/logs/`: a Wrap button and `ScrollArea::both` when not wrapped. |
| UXR-L4 | minor | Pod detail actions and every disabled button | Evict is greyed out with no reason (owner's shot). | Every disabled action has a tooltip with the reason `kubecortex-api` gave (the mock's rule "drawn disabled with the reason"). | not drawn | `screens/pod_detail/`: `on_disabled_hover_text`. |
| UXR-L5 | minor | Sidebar, lists | The sidebar's last group is cut at the bottom with no hint that it scrolls. The list scrollbar sits on the boundary between list and pane. | A fade at the scrolling edge of the sidebar. Scrollbars sit inside their own panel and never on the boundary or over text. | not drawn | `shell/sidebar.rs`, `screens/side_pane.rs`: scroll-area margins and a fade. |

## Keyboard and window

| Id | Sev | Screen | Problem | Fix | Mock | App task |
|---|---|---|---|---|---|---|
| UXR-G1 | minor | Mock only | The mock's single-letter keys ignore modifiers, so Ctrl+W went to Twin and Ctrl+T to Topology. The app checks modifiers (`keymap/wave5.rs`). | Single letters fire only with no modifier and never in a text field or the terminal. The mock now does the same. | any screen, press Ctrl+T | none (the app already does this). Keep the test. |
| UXR-G2 | minor | Window | The window title does not change, so the OS switcher cannot tell two windows apart. | Title: "<screen> · <context display name> — KubeCortex AI". | not drawn | `app.rs`: `ViewportCommand::Title` when the screen or context changes. |
| UXR-G3 | minor | Window | Tabs, pane width, dock height and collapsed groups are lost on restart. | Restore the last session's layout (tabs per context, panel sizes). Never cluster data. Owner decision. | not drawn | Settings store: a layout record, with no cluster data in it. |

## Areas checked with no separate id

- Empty states: no tabs (T1), empty dock (K5) and Topology with nothing selected (P1) are covered above. The
  other list empty states already in the mock were looked at and left alone.
- Error states: the raw exec error (K3) and the disconnected line (F1) are covered. Loading states were not
  re-audited in this pass; the existing mock states are unchanged.
- Focus and Esc: Esc closes menus, then the Topology details (P1), then the usual one-thing-per-press order.
  Menus take focus on open and return it on close.
- Confirmations: closing a live or node-shell dock tab confirms (K1); closing a main tab never does, since
  Ctrl+Shift+T brings it back (T3).
- Consistency: every closable tab, main or dock, has the same cross, middle click and menu (T1, K1).

## Fixed on another branch (listed so the mock stays consistent)

| Id | Sev | Screen | What | Where |
|---|---|---|---|---|
| UXR-E1 | major | Every list | Single click opens the right side pane, and double click expands it. | Already in the mock (`#screen=pods&sel=5`, `&pane=expanded`); the app change is underway. |
| UXR-E2 | major | Side pane, Assistant, Topology details | Every right-hand panel can be resized by dragging, up to 80% of the width. | Mock branch by another agent; not redrawn here, to avoid conflicts. |

## Keyboard map additions

| Keys | Action | Scope |
|---|---|---|
| `Ctrl+W`, `Ctrl+F4` | Close the active tab | Not in the terminal |
| `Ctrl+Shift+T` | Reopen the last closed tab | Not in the terminal |
| `Ctrl+Tab`, `Ctrl+Shift+Tab`, `Ctrl+PgDn`, `Ctrl+PgUp` | Next and previous tab | Not in the terminal |
| `Ctrl+1` … `Ctrl+8`, `Ctrl+9` | Tab N, last tab | Anywhere |
| `Ctrl+Shift+PgUp`, `Ctrl+Shift+PgDn` | Move the active tab | Not in the terminal |
| `Ctrl+Shift+W` | Close the active dock tab (confirms a live or node-shell session) | Dock focused |
| `C` | Context switcher | Outside text fields |
| `F5` | Refresh a snapshot, or reconnect now | Outside the terminal |
| `Ctrl+=`, `Ctrl+-`, `Ctrl+0` | Zoom in, zoom out, fit | Topology canvas focused |

## As built (branch wave10/ux-ctx)

| Id | State | Notes |
|---|---|---|
| UXR-C1 | done | `kubecortex_core::middle_ellipsis` (the mock's `mid`), `shell/fit.rs` (`mid_fit`, `mid_label`, `name_cut`, `name_tip`). Card, rail tooltip, scope chip, status bar, pod "on" line and detail chips. Terminals (`screens/terminals`), the palette and the dock strip still print the name as is. |
| UXR-C2 | done | `kubecortex_core::assign_rail_labels`. Follows the mock's drawn labels (`data·prod`), not the plan's extra "last segment alone" step, which the mock does not use. |
| UXR-C3 | done | `shell/switcher.rs`; `C` in `keymap/ux.rs`. "Manage connections" opens Settings (there is no Connections page). |
| UXR-C4 | done | Rail tiles in a `ScrollArea`, fades at the scrolling edge, current tile scrolled into view. |
| UXR-F1 | partly | Labelled action on every line, `F5`. Open: the attempt number and next-try time; `kubecortex-api` reports neither (interface request). |
| UXR-F2 | done | "Pod: snapshot, read …", "Log stream: live" / "Log stream: connecting". |
| UXR-F3 | done | Status bar connection word is a button with a popup and Reconnect. |
| UXR-P1 | done | Panel only with a selection, Close and Esc. With none, a one-line hint over the full-width canvas (kept so the existing hint tests stay valid; the mock draws no hint). |
| UXR-P2 | done | Cap banner is one line with a Details disclosure (closed by default). The partial banner is unchanged. |
| UXR-O1 | partly | Pan by drag and wheel, zoom by Ctrl+wheel, controls and Ctrl+= / Ctrl+- / Ctrl+0 (`Scope::Topology`). Open: Ctrl+wheel zooms toward the pointer (it zooms about the top left), Space+drag, and scrolling a selected node into view. |
| UXR-O2 | done | Ready count as its own pill, middle-ellipsis names, the card tooltip has kind, name, namespace and readiness. |
| UXR-L1 to L5 | open | Not started on this branch (time). L3's `W` already toggles wrap in the logs screen; the horizontal scroll is not built. L5 can reuse `shell/rail.rs` `scroll_edges` and `paint_fades`. |

## As built (tabs, dock and window title)

Done in the app: UXR-T1 to T9, K1, K2, K4, G2, and the tab and dock rows of the keyboard map. The
empty tab sheet's button rows are centred under "No open tabs", and the keyboard map's labels are cut short
before their key caps. The confirmation for a live shell opens near the top, as the mock's dialogs do.
Screens are rendered by `cargo run -p kubecortex-app --example ux_tabs --offline` to
`target/screens/uxr-<state>.png`, next to the mock's states.

Not done, or done differently, and why:

- UXR-K5, the collapsed bar with sessions open: the bar shows one tab per session, not the "Terminal · N
  sessions" summary the table asks for. The empty copy and the "New terminal" label are done.
- Middle click on a sidebar entry (open as a kept tab) needs `shell/sidebar.rs`, owned by another branch.
  Ctrl+click on a sidebar entry keeps the tab.
- Copy name is not in the tab menu: tabs are screens, not objects, so there is no name to copy.
- A preview tab is kept by a double-click, Ctrl+click, a click in its sheet, or the list keys (rows, open,
  filter). Typing in a text field alone does not keep it.
- UXR-K3 (no shell in the container) was already on main with an observed fixture; it is checked by the
  `term-noshell` shot, not rebuilt.
- A local terminal closes without asking, as the mock's `dockCloseReq` does; a live pod shell and every node
  shell ask first.
- `Ctrl+1` to `Ctrl+9` are tab keys outside the terminal (the mock's "Tabs (not in the terminal)" group),
  not "Anywhere" as the table above says: in the terminal they are the program's.
- The tab keys are their own small table (`keymap/tabs.rs`), read by both the dispatcher and the `?`
  overlay, so no list screen had to learn new actions. The dock section is titled "Terminal dock"; the
  Topology rows the mock puts beside it are another branch's.
- The window title is "<screen> · <context> — KubeCortex AI"; with no tab open it is "<context> — KubeCortex AI".
- The tab strip scrolls so the active tab is in view, which can leave a part of a tab at the left edge; the
  mock starts at a whole tab.
