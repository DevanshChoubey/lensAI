# UX review, Wave 12 (mock and app)

Review of `design/mock/index.html` on 2026-11-30. About 70 mock states, each in dark and light, at
1440x900 and 1024x700 (headless Chrome). The screenshots stay outside the repo. Measured checks: an
element cut on either axis, a horizontal scroll on the page, a control drawn off screen, WCAG contrast,
and dialog titles and buttons. Only issues a user would hit are listed. Things judged fine on review: a
table that scrolls sideways on purpose at 1024 (Pods narrow, Events, Logs, Argo CD, Findings, Scaling);
the short "AI CLI" label on Problems (it has a title); the low contrast of disabled controls (WCAG
exempts them); out-of-order timestamps in the sample logs.

Deep links take `#` plus the state and `&theme=dark&mockmin=1` for screenshots. Status columns: **Mock**
means fixed in the mock. **App** means fixed in `crates/kubecortex-app`, or "n/a" when the app does not
build that surface yet.

| Id | Severity | State | Mock | App |
| --- | --- | --- | --- | --- |
| UXW12-1 | High | `confirm=argo-sync-bulk`, `prodpr=scale` at 1024x700 | yes | see below |
| UXW12-2 | High | `screen=pods&ctx=prod-payments&chk=1,3` | yes | see below |
| UXW12-8 | High | `screen=incident&inc=i4` | yes | n/a (no Twin) |
| UXW12-3 | Medium | `screen=deployments` (and every non-pod list) | yes | n/a (only Pods has bulk delete) |
| UXW12-4 | Medium | `screen=events` | yes | already right |
| UXW12-5 | Medium | `screen=forwards`, `screen=nodes`, `screen=settings&setPane=clusters&prodpr=linked` at 1024 | yes | see below |
| UXW12-6 | Medium | `screen=pods&sel=5` at 1440 | yes | see below |
| UXW12-11 | Medium | `screen=helm&hsel=payments-gateway` | yes | see below |
| UXW12-12 | Low | `screen=deployments&gsel=deployments:2`, Karpenter panes | yes | see below |
| UXW12-7 | Low | `screen=twin`, sidebar incidents | yes | n/a (no Twin) |
| UXW12-10 | Low | `screen=settings&setPane=githosts` | yes | n/a (no Git hosts pane) |

UXW12-9 was withdrawn on a second look (not a real issue), so the number is not used.

## UXW12-1 (High): a tall dialog runs past the window

- **State:** `#confirm=argo-sync-bulk`, `#screen=deployments&ctx=prod-payments&gsel=deployments:2&prodpr=scale`,
  `#screen=settings&setPane=clusters&prodpr=protoff`, all at 1024x700.
- **What is wrong:** the scrim puts each dialog 12vh from the top and the dialog has no height limit. At
  700 px the bulk Argo CD sync, the production PR draft and the turn-off-production dialogs end below the
  window, so their Confirm, Push and Cancel buttons cannot be seen or clicked. Only the handoff dialog had
  its own limit.
- **Why it matters:** the confirm button is the one control the dialog exists for (A4). With it off screen
  the user cannot finish, or cannot see what Cancel is.
- **Fix:** every `.dialog` is a column limited to `88vh - 16px`. The header and footer stay fixed and the
  body scrolls (`.dialog-b`, the keymap columns, the palette list). The handoff dialog's own limit goes.

## UXW12-2 (High): "Delete selected" offered on production

- **State:** `#screen=pods&ctx=prod-payments&chk=1,3`.
- **What is wrong:** with pods ticked on a protected context, the Pods toolbar offered an active "Delete
  selected", and the hint bar offered `Del` and `S` (shell). A11 says delete and shell are not offered on
  production. The pod pane already hid them, so the list and the pane disagreed.
- **Why it matters:** it is a direct write offered where the product promises none. The backend refuses
  it, but the user only learns that after confirming.
- **Fix:** on production the button is drawn disabled, with the A11 reason on hover and a line under the
  toolbar: "Delete selected: not offered on production. Production changes go through a pull request."
  On production the hint bar drops `Del` and `S`.

## UXW12-8 (High): incident INC-0408 offered Approve on production

- **State:** `#screen=incident&inc=i4` (prod-payments).
- **What is wrong:** the PR draft panel only appeared with the mock selector `prodpr=twin`. With the plain
  link, the proposal showed Approve, which opened the direct confirmation with a typed name. The note also
  said a protected context needs the typed name. Under A11 there is no direct write on production.
- **Why it matters:** this is the default view of a production incident, and it showed a path A11 rules out.
- **Fix:** a proposal on a protected context is always the PR draft panel. The note now says so.

## UXW12-3 (Medium): "Delete selected" with no way to select

- **State:** `#screen=deployments`, and every list other than Pods.
- **What is wrong:** the shared toolbar drew "Delete selected" on every kind, but only Pods has a checkbox
  column. The button could never do anything.
- **Why it matters:** a destructive control that can never act makes the user wonder what it would delete.
- **Fix:** non-pod lists show only Columns.

## UXW12-4 (Medium): Events showed "Warnings" pressed but listed Normal events

- **State:** `#screen=events`.
- **What is wrong:** the All/Warnings switch had Warnings pressed while the table listed Normal events
  too. The Reasons panel was a fixed list that did not match the table (reasons missing, counts off).
- **Why it matters:** the filter state lies about the rows, and the counts are wrong numbers.
- **Fix:** All is pressed by default. The Reasons panel is built from the same events, sorted by count and
  then by name.

## UXW12-5 (Medium): rows cut at 1024 wide

- **State:** `#screen=forwards`, `#screen=nodes`, `#screen=settings&setPane=clusters&prodpr=linked`,
  freshness lines with a Refresh or Reconnect button, all at 1024x700.
- **What is wrong:** the row actions on Forwards and Nodes ran past the right edge. The Settings rows
  (label and control side by side) and the linked repositories table overflowed. A long freshness label
  pushed Refresh off the line.
- **Why it matters:** the cut controls are the ones that act (Stop, Open, Refresh).
- **Fix:** below 1240 px the Nodes Age column, and the Forwards Namespace and "Open for" columns, take
  `narrow-hide`. Usage bars go and the figures stay. Settings rows stack. The linked repositories table
  uses a fixed layout and wraps. The freshness label wraps and its line keeps 24 px.

## UXW12-6 (Medium): CPU figure cut beside the pane

- **State:** `#screen=pods&sel=5` at 1440x900.
- **What is wrong:** with the side pane open, the CPU cell kept its bar and the figure was cut to "182r".
- **Why it matters:** a cut number reads as a different value (the rule is never a wrong number).
- **Fix:** beside the pane the list drops the bar and keeps the figure.

## UXW12-11 (Medium): Helm release pane does not name the context, and the diff is cut

- **State:** `#screen=helm&hsel=payments-gateway`.
- **What is wrong:** the pane header said "Release in payments" with no context, though Roll back and
  Uninstall act on that context. In the 380 px pane, the Diff tab cut long image lines, so the changed tag
  at the end was hidden.
- **Why it matters:** a destructive action needs the context in view (A4). A diff that hides the change
  defeats the tab.
- **Fix:** the header reads "Release in payments on [colour] staging-eu". The diff (and the PR draft diff)
  wraps.

## UXW12-12 (Low): long values cut in detail facts

- **State:** `#screen=deployments&gsel=deployments:2` (image), Karpenter NodePool pane (nodeClassRef).
- **What is wrong:** `dl.facts` values were cut with an ellipsis and had no title, so the end of an image
  reference could not be read.
- **Why it matters:** the tag is usually the part the user needs.
- **Fix:** the values wrap (`overflow-wrap:anywhere`).

## UXW12-7 (Low): Twin sidebar incident titles cut with no full text

- **State:** `#screen=twin`.
- **Fix:** each label gets a title with the code, the title and the context.

## UXW12-10 (Low): Git hosts settings nav item had no icon

- **State:** `#screen=settings&setPane=githosts`.
- **Fix:** it uses the `git-pull-request` icon, like the other panes.

## App status

- **UXW12-1:** fixed. Every confirmation (delete, ops, apply, Helm, node shell, reveal) keeps its header
  and footer in view and scrolls the body once it would run past the window (`confirm/fit.rs`). Test
  `confirm::tests_fit::a_tall_confirmation_keeps_its_buttons_inside_a_short_window`.
- **UXW12-2:** fixed for "Delete selected". The app asks `Api::production_gate(context, DeletePod)` and
  the Pods list draws the button off with the gate's reason. Test
  `confirm::tests::delete_selected_is_not_offered_on_a_protected_context`. Not done here: the `Del`
  hint stays in the Pods hint bar on production, and the pod pane still offers Delete and Shell on
  production (the mock's prod-08 is not built in the app). The backend refuses both on its own.
- **UXW12-11:** the panel head is fixed ("Release in payments on staging-eu"). Test
  `screens::helm::tests::the_release_panel_names_its_context`. The app's diff scrolls sideways and is
  never cut (`screens/helm/code.rs`), so it needed no change.
- **UXW12-4:** the app already defaults to All.
- **UXW12-5, UXW12-6, UXW12-12:** not checked against app screenshots. The disk was full, so the wgpu
  examples were not run.
- **UXW12-3, UXW12-7, UXW12-8, UXW12-10:** the app has no such surface (no Delete selected outside
  Pods, no Twin, no Git hosts pane).
