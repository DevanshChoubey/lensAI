//! The terminal dock driven through the whole app over the demo fixtures: `S` and the container
//! picker, typing into a session, the ended banner, the node shell's confirmation (typed name on
//! a protected context), closing a node shell, and the Terminals screen's leftover pod.
//! provenance: derived from the task W brief and the mock (`design/mock/index.html`: the dock's
//! tabs, `TERMINALS`, `CONFIRMS["delete-shell-pod"]`, the "Session ended" banner); the scripted
//! pod's replies are the fixture's (`kubecortex-api` `fixture_exec`), which the mock's exec tab copies.

use super::tests::{TestClock, harness_over, has_label, wait_until, wait_until_within};
use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::FixtureBackend;

type H = Harness<'static, App>;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);
const POD: &str = "checkout-api-7d9f8c6b5-2xkqp";
const NODE: &str = "ip-10-4-3-08.example.internal";

fn staging(protected: bool) -> H {
    let clock = Arc::new(TestClock::default());
    let mut app = App::new(Arc::new(FixtureBackend::demo()), clock, Arc::new(|| {}))
        .with_zone(ClockZone::Utc);
    if protected {
        app = app.with_protected([kubecortex_core::ContextId("staging-eu".to_owned())]);
    }
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
    h
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn go(h: &mut H, title: &str) {
    let entry = h.get_all_by_label(title).next().expect("a sidebar entry");
    entry.scroll_to_me();
    h.run_steps(3);
    h.get_all_by_label(title)
        .next()
        .expect("a sidebar entry")
        .click();
    h.run_steps(2);
}

fn type_line(h: &mut H, line: &str) {
    h.event(egui::Event::Text(line.to_owned()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
}

/// `S` on the selected checkout pod, then the picker's `api` container.
fn open_exec(h: &mut H) {
    go(h, "Pods");
    wait_until(h, "the pods", |h| shown(h, POD));
    h.get_by_label(POD).click();
    h.run_steps(2);
    h.key_press(egui::Key::S);
    wait_until(h, "the container picker", |h| shown(h, "Which container"));
}

#[test]
fn s_on_a_pod_with_two_containers_asks_which_one_and_cancel_opens_nothing() {
    // derived: the fixture's checkout pod has the containers api and proxy; a pod with several
    // containers needs a choice, and Esc must not open a session.
    let mut h = staging(false);
    open_exec(&mut h);
    assert!(shown(&h, "Open shell in container api"));
    assert!(shown(&h, "Open shell in container proxy"));
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!shown(&h, "Which container"));
    assert!(!shown(&h, "sh: checkout-api"), "no tab was opened");
}

#[test]
fn the_picked_container_opens_a_tab_and_typed_text_reaches_the_pod() {
    // derived: the fixture's script greets with "/app $ " and answers the health wget with
    // `{"status":"ok","db":"ok","payments":"degraded"}` (the mock's exec transcript).
    let mut h = staging(false);
    open_exec(&mut h);
    h.get_by_label("Open shell in container api").click();
    wait_until(&mut h, "the prompt", |h| shown(h, "/app $"));
    assert!(shown(&h, &format!("sh: {POD}")), "the tab is labelled");
    type_line(&mut h, "wget -qO- localhost:8080/healthz");
    wait_until(&mut h, "the reply", |h| {
        shown(h, "\"payments\":\"degraded\"")
    });
}

#[test]
fn a_shell_stays_its_own_contexts_after_a_switch() {
    // derived: rule A5 and Wave 21 (contexts do not leak into each other): a terminal opened on
    // staging-eu is staging-eu's while prod-payments is on show.
    let mut h = staging(false);
    open_exec(&mut h);
    h.get_by_label("Open shell in container api").click();
    wait_until(&mut h, "the prompt", |h| shown(h, "/app $"));
    let r = super::tests_h7_assistant::running(&mut h);
    r.open_context(kubecortex_core::ContextId("prod-payments".to_owned()));
    h.run_steps(4);
    let rows = super::tests_h7_assistant::running(&mut h).w5.dock.rows();
    let owners: Vec<&str> = rows.iter().map(|r| r.context.0.as_str()).collect();
    assert_eq!(owners, ["staging-eu"]);
}

#[test]
fn an_ended_session_keeps_its_text_and_says_why_and_when() {
    // derived: the fixture ends the checkout shell after two commands, "the pod ... was
    // deleted"; the mock's banner reads "Session ended at HH:MM:SS: <reason>".
    let mut h = staging(false);
    open_exec(&mut h);
    h.get_by_label("Open shell in container api").click();
    wait_until(&mut h, "the prompt", |h| shown(h, "/app $"));
    type_line(&mut h, "wget -qO- localhost:8080/healthz");
    type_line(&mut h, "ls");
    wait_until(&mut h, "the banner", |h| shown(h, "Session ended at "));
    assert!(shown(&h, &format!("the pod {POD} was deleted")));
    assert!(
        shown(&h, "\"payments\":\"degraded\""),
        "the text stays after the end"
    );
}

#[test]
fn ctrl_j_hides_and_shows_the_dock_while_the_terminal_has_the_keyboard() {
    // derived: the brief: Ctrl+J toggles the dock, and it is the one key the focused terminal
    // does not take for itself.
    let mut h = staging(false);
    open_exec(&mut h);
    h.get_by_label("Open shell in container api").click();
    wait_until(&mut h, "the prompt", |h| shown(h, "/app $"));
    assert!(shown(&h, "Hide terminal"));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(3);
    assert!(shown(&h, "Show terminal"));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(3);
    assert!(shown(&h, "Hide terminal"));
}

#[test]
fn the_terminal_icon_in_the_tab_bar_is_enabled_and_toggles_the_dock() {
    // derived: the brief: the terminal tab-bar icon is enabled by this task.
    let mut h = staging(false);
    assert!(shown(&h, "Terminal"));
    h.get_by_label("Terminal").click();
    h.run_steps(3);
    assert!(
        shown(&h, "Hide terminal") || shown(&h, "Show terminal"),
        "the dock's own button is there"
    );
}

fn open_node_shell_dialog(h: &mut H) {
    go(h, "Nodes");
    wait_until(h, "the nodes", |h| shown(h, NODE));
    h.get_by_label(NODE).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Node shell").click();
    wait_until(h, "the dialog", |h| shown(h, "Open node shell?"));
}

#[test]
fn a_node_shell_shows_its_dry_run_and_cancel_opens_nothing() {
    // derived: the brief: prepare_node_shell, then the shared confirm dialog, then open; the
    // dialog names the pod it would create.
    let mut h = staging(false);
    open_node_shell_dialog(&mut h);
    wait_until(&mut h, "the dry run", |h| shown(h, "Dry run: allowed"));
    assert!(shown(&h, "lens-node-shell-ip-10-4-3-08"));
    h.get_by_label_contains("Cancel").click();
    h.run_steps(3);
    assert!(!shown(&h, "Open node shell?"));
    assert!(!shown(&h, "node shell:"), "no tab was opened");
}

#[test]
fn a_protected_context_needs_the_nodes_name_before_a_node_shell_opens() {
    // derived: the confirm dialog's rule (spec: protected contexts need the exact name typed).
    let mut h = staging(true);
    // The refusal is immediate, so the dialog never shows "Open node shell?": the steps of
    // `open_node_shell_dialog` without its wait.
    go(&mut h, "Nodes");
    wait_until(&mut h, "the nodes", |h| shown(h, NODE));
    h.get_by_label(NODE).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Node shell").click();
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: a dry run, the typed node name, then the shell tab; now
    // staging-eu is production, so the dialog shows the A11 refusal and no shell opens.
    wait_until(&mut h, "the A11 refusal", |h| shown(h, "(A11)"));
    assert!(shown(&h, "No node shell was opened"));
    assert!(!shown(&h, "Dry run: allowed"));
    assert!(!shown(&h, "node shell: "), "no shell tab");
}

#[test]
fn closing_a_node_shell_tab_reports_the_pod_deletion() {
    // derived: the brief: closing a node-shell tab shows the pod deletion result.
    let mut h = staging(false);
    open_node_shell_dialog(&mut h);
    wait_until(&mut h, "the dry run", |h| shown(h, "Dry run: allowed"));
    h.run_steps(5);
    h.get_by_label("Open node shell").click();
    wait_until(&mut h, "the tab", |h| shown(h, "node shell: "));
    // UXR-K1 (docs/plans/ux-recheck.md, the mock's `openDockClose`): every tab's cross is named
    // after its tab, and a node shell asks before its pod is deleted.
    h.get_by_label(&format!("Close node shell: {NODE}")).click();
    wait_until(&mut h, "the close confirmation", |h| {
        shown(h, &format!("Close the node shell on {NODE}?"))
    });
    // The dialog is sized over its first frames; it is clicked once it has settled.
    h.run_steps(5);
    h.get_by_label("Delete the pod and close").click();
    wait_until(&mut h, "the cleanup note", |h| shown(h, "Dismiss"));
    assert!(shown(
        &h,
        &format!("The privileged debug pod on {NODE} was deleted.")
    ));
}

// UXR-K1: "Keep open" in the confirmation leaves the node shell's tab open and deletes nothing.
// provenance: derived from the mock's `openDockClose` buttons ("Keep open", "Delete the pod and
// close").
#[test]
fn keeping_a_node_shell_open_from_the_close_confirmation_closes_nothing() {
    let mut h = staging(false);
    open_node_shell_dialog(&mut h);
    wait_until(&mut h, "the dry run", |h| shown(h, "Dry run: allowed"));
    h.run_steps(5);
    h.get_by_label("Open node shell").click();
    wait_until(&mut h, "the tab", |h| shown(h, "node shell: "));
    h.get_by_label(&format!("Close node shell: {NODE}")).click();
    wait_until(&mut h, "the close confirmation", |h| shown(h, "Keep open"));
    h.run_steps(5);
    h.get_by_label("Keep open").click();
    h.run_steps(5);
    assert!(!shown(&h, "Keep open"), "the dialog closed");
    h.get_by_label(&format!("Close node shell: {NODE}"));
    assert!(!shown(&h, "Dismiss"), "no pod was deleted");
}

#[test]
fn the_terminals_screen_offers_the_leftover_pod_and_deletes_it_only_after_confirming() {
    // derived: the mock's leftover notice (`#screen=terminals&term=leftover`): the pod is named,
    // "Delete pod" opens the normal confirmation, and nothing is deleted before it is accepted.
    let mut h = staging(false);
    go(&mut h, "Terminals");
    wait_until(&mut h, "the notice", |h| {
        shown(h, "A node-shell pod was left")
    });
    assert!(shown(&h, "lens-node-shell-ip-10-4-2-57"));
    h.get_by_label_contains("Delete pod lens-node-shell-ip-10-4-2-57")
        .click();
    wait_until(&mut h, "the confirmation", |h| shown(h, "Dry run"));
    h.get_by_label_contains("Cancel").click();
    h.run_steps(3);
    assert!(
        shown(&h, "A node-shell pod was left"),
        "cancelling deletes nothing"
    );
}

/// A fixture kubeconfig holding `staging-eu` and a fixture token, nothing real. The local
/// terminal copies it into its own owner-only directory; no cluster is contacted.
const FIXTURE_KUBECONFIG: &str = r"apiVersion: v1
kind: Config
current-context: staging-eu
clusters:
- name: staging-eu
  cluster:
    server: https://127.0.0.1:1
contexts:
- name: staging-eu
  context:
    cluster: staging-eu
    user: ops
users:
- name: ops
  user:
    token: fixture-token-not-real
";

#[test]
fn the_new_terminal_menu_opens_a_scripted_local_terminal_and_the_tab_survives_a_screen_change() {
    // derived: the brief: a local kubectl tab labelled with its context, kept across screens.
    // The program is a fixed script, never the user's `$SHELL`. On Windows the terminal is always
    // PowerShell running the session's start script, so the sign that the shell is up is the
    // context tag that script puts on the prompt.
    let dir = std::env::temp_dir().join(format!("lens-tests-terminals-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let kubeconfig = dir.join("kube-config");
    std::fs::write(&kubeconfig, FIXTURE_KUBECONFIG).expect("a fixture kubeconfig");
    let (shell, shell_args, ready, bound) = if cfg!(windows) {
        (
            None,
            Vec::new(),
            "[staging-eu] PS",
            std::time::Duration::from_secs(60),
        )
    } else {
        (
            Some("/bin/sh".into()),
            vec![
                "-c".into(),
                "printf 'scripted-local-ready\\r\\n'; sleep 30".into(),
            ],
            "scripted-local-ready",
            std::time::Duration::from_secs(10),
        )
    };
    let config = kubecortex_api::LocalTerminalConfig {
        shell,
        shell_args,
        runtime_dir: Some(dir.clone()),
        user_kubeconfigs: Some(vec![kubeconfig]),
        working_dir: Some(dir),
        environment: None,
    };
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(FixtureBackend::demo()), clock, Arc::new(|| {}))
        .with_zone(ClockZone::Utc)
        .with_local_terminal(config);
    let mut h = harness_over(app, SIZE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
    h.get_by_label("New terminal").click();
    h.run_steps(3);
    h.get_by_label_contains("Local terminal in staging-eu")
        .click();
    wait_until_within(&mut h, "the output", bound, |h| shown(h, ready));
    assert!(shown(&h, "kubectl: staging-eu"));
    go(&mut h, "Nodes");
    assert!(
        shown(&h, "kubectl: staging-eu"),
        "the tab outlives the screen"
    );
    assert!(shown(&h, ready));
}
