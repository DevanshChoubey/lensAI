//! Terminals and the node shell through `Api` over the fixture backend (rules A2, A4, D3, D4).
//!
//! Provenance: observed in `design/mock/index.html` (`SCREENS.terminals`: the wget transcript,
//! "the pod ... was deleted", `root@ip-10-4-3-08:/# systemctl is-active kubelet` answering
//! `active`, the leftover pod `lens-node-shell-ip-10-4-2-57`, `CONFIRMS.nodeshell`) or derived
//! from rules A4 (dangerous actions are gated) and D3 and D4 (bounded buffers, drop cancels) and
//! docs/plans/wave-5.md step 0. The fixture's cluster behaviour is invented.
#![cfg(feature = "fixtures")]

use super::test_support::{api_over_fixture, ctx};
use super::test_support_free::{wait_ticket, wait_until};
use crate::{
    Api, Confirmation, FixtureBackend, NodeShellCleanup, Scenario, TermWriteError, TerminalSession,
};
use kubecortex_core::{
    Action, ObjectRef, QueryErrorKind, QueryResult, ResourceKind, TermSize, TermState, TerminalKind,
};
use std::sync::atomic::Ordering;

const NODE: &str = "ip-10-4-3-08.example.internal";
const POD: &str = "checkout-api-7d9f8c6b5-2xkqp";

fn exec_kind() -> TerminalKind {
    TerminalKind::PodExec {
        target: ObjectRef {
            context: ctx("staging-eu"),
            namespace: Some("checkout".to_owned()),
            kind: ResourceKind::Pod,
            name: POD.to_owned(),
        },
        container: "app".to_owned(),
        command: Vec::new(),
    }
}

fn output_of(session: &TerminalSession) -> String {
    String::from_utf8_lossy(&session.read_from(0).bytes).into_owned()
}

fn wait_for_output(session: &TerminalSession, needle: &str) {
    wait_until(|| output_of(session).contains(needle));
}

#[test]
fn a_scripted_session_runs_the_mocks_wget_then_ends_saying_why() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let mut session = api.open_terminal(&exec_kind(), TermSize::default());
    wait_for_output(&session, "/app $ ");
    assert_eq!(session.state(), TermState::Open);
    session
        .write(b"wget -qO- localhost:8080/healthz\r")
        .unwrap();
    wait_for_output(
        &session,
        r#"{"status":"ok","db":"ok","payments":"degraded"}"#,
    );
    session.write(b"ls\r").unwrap();
    wait_until(|| !session.state().is_live());
    let TermState::Ended { reason, .. } = session.state() else {
        panic!("expected Ended, got {:?}", session.state());
    };
    assert_eq!(reason, format!("the pod {POD} was deleted"));
    // What was received stays, and input is refused visibly, not dropped.
    assert!(output_of(&session).contains("wget -qO-"));
    assert_eq!(session.write(b"x"), Err(TermWriteError::Closed));
    assert_eq!(spy.wave5.execs.load(Ordering::SeqCst), 1);
    session.close();
}

#[test]
fn a_node_shell_through_open_terminal_is_failed_not_opened() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    // A node shell cannot skip the gate by going through open_terminal.
    let shell = api.open_terminal(
        &TerminalKind::NodeShell { node: node_ref() },
        TermSize::default(),
    );
    assert!(matches!(shell.state(), TermState::Failed(_)));
    assert_eq!(spy.wave5.pod_creates.load(Ordering::SeqCst), 0);
    assert_eq!(spy.wave5.execs.load(Ordering::SeqCst), 0);
}

#[cfg(any(unix, windows))]
fn local_kind() -> TerminalKind {
    TerminalKind::Local {
        context: ctx("staging-eu"),
    }
}

/// The fixture kubeconfig of a scripted shell: a sibling file, not inside `dir`, so the runtime
/// directory holds only what the terminal itself makes. Holds `staging-eu` and a fixture token.
#[cfg(any(unix, windows))]
fn fixture_kubeconfig(dir: &std::path::Path) -> std::path::PathBuf {
    dir.with_extension("kube")
}

#[cfg(any(unix, windows))]
fn scripted_shell(dir: &std::path::Path, script: &str) -> crate::LocalTerminalConfig {
    let kubeconfig = fixture_kubeconfig(dir);
    std::fs::write(&kubeconfig, crate::terminal::bench::KUBECONFIG).unwrap();
    crate::LocalTerminalConfig {
        shell: Some("/bin/sh".into()),
        shell_args: vec!["-c".into(), script.into()],
        runtime_dir: Some(dir.to_path_buf()),
        user_kubeconfigs: Some(vec![kubeconfig]),
        working_dir: Some(dir.to_path_buf()),
        environment: None,
    }
}

#[cfg(unix)]
#[test]
fn a_local_terminal_opens_runs_the_shell_and_ends_saying_how() {
    // Provenance: derived from docs/plans/wave-5.md (Terminals, Local): the tab runs a shell
    // and a finished shell is Ended with its exit code. The shell is a `/bin/sh -c` script, not
    // the user's own, and no cluster is contacted.
    let dir =
        std::env::temp_dir().join(format!("kubecortex-api-local-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    api.set_local_terminal(scripted_shell(&dir, "echo hello-local; exit 2"));
    let session = api.open_terminal(&local_kind(), TermSize::default());
    wait_for_output(&session, "hello-local");
    wait_until(|| !session.state().is_live());
    let TermState::Ended { reason, .. } = session.state() else {
        panic!("expected Ended, got {:?}", session.state());
    };
    assert_eq!(reason, "the shell exited with code 2");
    assert_eq!(spy.wave5.execs.load(Ordering::SeqCst), 0);
    assert_eq!(spy.wave5.pod_creates.load(Ordering::SeqCst), 0);
    wait_until(|| std::fs::read_dir(&dir).is_ok_and(|d| d.count() == 0));
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_file(fixture_kubeconfig(&dir)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_local_terminal_is_refused_on_a_production_context_and_no_shell_starts() {
    // derived: rule A11 ("Not offered: ... the AI CLI handoff"): a local shell has `kubectl` at
    // the context with the user's own rights, outside the app's gate, so it is refused on
    // production as the handoff is. The refusal names A11 and the shell is never started: the
    // script would write a marker file if it ran.
    let dir =
        std::env::temp_dir().join(format!("kubecortex-api-local-prod-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let marker = dir.join("started");
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    api.set_local_terminal(scripted_shell(&dir, &format!("touch {}", marker.display())));
    let session = api.open_terminal(&local_kind(), TermSize::default());
    wait_until(|| matches!(session.state(), TermState::Failed(_)));
    let TermState::Failed(error) = session.state() else {
        panic!("expected Failed, got {:?}", session.state());
    };
    assert!(error.message.contains("(A11)"), "{}", error.message);
    assert!(
        error.message.contains("a local terminal"),
        "{}",
        error.message
    );
    assert!(!marker.exists(), "the shell must not start");
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_file(fixture_kubeconfig(&dir)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_local_terminal_whose_shell_cannot_start_is_failed_and_says_why() {
    // Provenance: derived from rules A1 and A2: a tab that cannot start is Failed with a reason
    // and never looks open.
    let dir =
        std::env::temp_dir().join(format!("kubecortex-api-local-fail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let mut config = scripted_shell(&dir, "true");
    config.shell = Some("/nonexistent/lens-test-shell".into());
    api.set_local_terminal(config);
    let session = api.open_terminal(&local_kind(), TermSize::default());
    wait_until(|| matches!(session.state(), TermState::Failed(_)));
    let TermState::Failed(error) = session.state() else {
        panic!("expected Failed");
    };
    assert!(
        error.message.contains("/nonexistent/lens-test-shell"),
        "{}",
        error.message
    );
    assert_eq!(session.state().tone(), kubecortex_core::Tone::Bad);
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_file(fixture_kubeconfig(&dir)).unwrap();
}

fn node_ref() -> ObjectRef {
    ObjectRef {
        context: ctx("staging-eu"),
        namespace: None,
        kind: ResourceKind::Node,
        name: NODE.to_owned(),
    }
}

fn open_shell(api: &Api) -> TerminalSession {
    let plan = wait_ticket(api.prepare_node_shell(ctx("staging-eu"), NODE.to_owned())).unwrap();
    wait_ticket(api.open_node_shell(plan, Confirmation::default(), TermSize::default())).unwrap()
}

#[test]
fn the_node_shell_plan_names_the_image_and_is_destructive() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    api.set_node_shell_image("registry.example.com/debug:1.2");
    let plan = wait_ticket(api.prepare_node_shell(ctx("staging-eu"), NODE.to_owned())).unwrap();
    assert_eq!(plan.risk(), kubecortex_core::ActionRisk::Destructive);
    assert!(
        plan.effect().contains("registry.example.com/debug:1.2"),
        "{}",
        plan.effect()
    );
    assert_eq!(plan.pod().name, format!("lens-node-shell-{NODE}"));
    assert_eq!(plan.pod().namespace.as_deref(), Some("kube-system"));
    assert_eq!(plan.resource_version(), "52210");
    assert!(matches!(
        plan.dry_run(),
        kubecortex_core::DryRun::Accepted { .. }
    ));
    // Preparing created nothing.
    assert_eq!(spy.wave5.pod_creates.load(Ordering::SeqCst), 0);
}

#[test]
fn the_gate_stops_a_node_shell_before_any_pod_is_created() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    // A switch after prepare cancels it.
    let plan = wait_ticket(api.prepare_node_shell(ctx("staging-eu"), NODE.to_owned())).unwrap();
    api.cancel_pending(&ctx("staging-eu"));
    let error =
        wait_ticket(api.open_node_shell(plan, Confirmation::default(), TermSize::default()))
            .err()
            .unwrap();
    assert_eq!(error.kind, QueryErrorKind::Refused);
    // A protected context needs the node's name typed.
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: a plan needing the node's name, refused at open without it;
    // now a node shell on production is refused at prepare.
    let error = wait_ticket(api.prepare_node_shell(ctx("staging-eu"), NODE.to_owned()))
        .err()
        .unwrap();
    assert_eq!(error.kind, QueryErrorKind::Unsupported);
    assert!(error.message.contains("A11"), "{}", error.message);
    assert_eq!(spy.wave5.pod_creates.load(Ordering::SeqCst), 0);
    assert_eq!(spy.wave5.execs.load(Ordering::SeqCst), 0);
}

#[test]
fn a_node_shell_runs_the_mocks_command_and_close_deletes_the_pod_exactly_once() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let mut session = open_shell(&api);
    wait_for_output(&session, "root@ip-10-4-3-08:/# ");
    session.write(b"systemctl is-active kubelet\r").unwrap();
    wait_for_output(&session, "active\r\n");
    assert_eq!(session.cleanup(), NodeShellCleanup::OnClose);
    assert_eq!(spy.wave5.pod_creates.load(Ordering::SeqCst), 1);

    session.close();
    wait_until(|| session.cleanup() == NodeShellCleanup::Deleted);
    drop(session);
    // Close then drop: one delete, not two.
    assert_eq!(spy.wave5.pod_deletes.load(Ordering::SeqCst), 1);
}

#[test]
fn dropping_a_node_shell_deletes_the_pod() {
    let backend = FixtureBackend::demo();
    let (api, spy) = api_over_fixture(backend.clone());
    let session = open_shell(&api);
    wait_for_output(&session, "root@");
    let pods = backend.node_shell_pod_names(&ctx("staging-eu"));
    assert!(
        pods.contains(&format!("lens-node-shell-{NODE}")),
        "{pods:?}"
    );
    drop(session);
    wait_until(|| spy.wave5.pod_deletes.load(Ordering::SeqCst) == 1);
    wait_until(|| {
        !backend
            .node_shell_pod_names(&ctx("staging-eu"))
            .contains(&format!("lens-node-shell-{NODE}"))
    });
}

#[test]
fn a_shell_that_cannot_attach_deletes_its_pod_at_once() {
    let mut scenario = demo_scenario();
    scenario.node_shell_attach_failure = Some("the node is not reachable".to_owned());
    let (api, spy) = api_over_fixture(with_staging(&scenario));
    let session = open_shell(&api);
    wait_until(|| matches!(session.state(), TermState::Failed(_)));
    wait_until(|| session.cleanup() == NodeShellCleanup::Deleted);
    assert_eq!(spy.wave5.pod_deletes.load(Ordering::SeqCst), 1);
}

fn demo_scenario() -> Scenario {
    let backend = FixtureBackend::demo();
    backend.scenario_for_tests("staging-eu")
}

fn with_staging(scenario: &Scenario) -> FixtureBackend {
    FixtureBackend::demo().with_scenario_for_tests("staging-eu", scenario)
}

#[test]
fn leftover_pods_are_listed_leaving_out_live_sessions_and_delete_like_any_pod() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let QueryResult::Value(found) = wait_ticket(api.leftover_node_shells(&ctx("staging-eu")))
    else {
        panic!("expected the leftover list");
    };
    let names: Vec<&str> = found.value.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["lens-node-shell-ip-10-4-2-57"]);
    assert_eq!(found.value[0].namespace, "kube-system");

    // A live session's pod is not a leftover.
    let session = open_shell(&api);
    let QueryResult::Value(found) = wait_ticket(api.leftover_node_shells(&ctx("staging-eu")))
    else {
        panic!("expected the leftover list");
    };
    assert_eq!(found.value.len(), 1, "{:?}", found.value);

    // Deleting one goes through the same gate as any pod.
    let plan = wait_ticket(api.prepare(Action::DeletePod, found.value[0].object())).unwrap();
    assert!(
        plan.effect().contains("lens-node-shell-ip-10-4-2-57"),
        "{}",
        plan.effect()
    );
    drop(session);
    wait_until(|| spy.wave5.pod_deletes.load(Ordering::SeqCst) == 1);
}

#[test]
fn a_confirmed_delete_of_a_leftover_pod_removes_it_from_the_leftover_list() {
    // derived: rule A4 and the plan (an earlier run's debug pod is deleted through
    // `prepare(Action::DeletePod)` and `confirm`). A delete the cluster accepted means the pod is
    // gone, so a list read afterwards must not offer it again (the mock's `delete-shell-pod`:
    // "the leftover node-shell debug pod is deleted").
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let leftover = |api: &Api| {
        let QueryResult::Value(found) = wait_ticket(api.leftover_node_shells(&ctx("staging-eu")))
        else {
            panic!("expected the leftover list");
        };
        found.value
    };
    let before = leftover(&api);
    assert_eq!(before.len(), 1);
    let plan = wait_ticket(api.prepare(Action::DeletePod, before[0].object())).unwrap();
    let outcome = wait_ticket(api.confirm(plan, Confirmation::default()));
    assert!(
        matches!(outcome, kubecortex_core::ActionOutcome::Done { .. }),
        "{outcome:?}"
    );
    assert!(leftover(&api).is_empty(), "the deleted pod is still listed");
}

#[test]
fn deleting_an_unowned_pod_says_nothing_recreates_it_and_an_owned_one_says_its_controller_does() {
    // derived: the mock's CONFIRMS["delete-shell-pod"] effect ("Nothing owns it, so nothing
    // recreates it, and any shell still attached to it ends.") for the leftover node-shell pod,
    // which has no controller; and CONFIRMS.delete ("Its ReplicaSet creates a replacement") for a
    // pod a ReplicaSet controls (the demo's payments-gateway pod, detail owner ReplicaSet).
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let leftover = ObjectRef {
        context: ctx("staging-eu"),
        namespace: Some("kube-system".to_owned()),
        kind: ResourceKind::Pod,
        name: "lens-node-shell-ip-10-4-2-57".to_owned(),
    };
    let plan = wait_ticket(api.prepare(Action::DeletePod, leftover)).unwrap();
    assert_eq!(
        plan.effect(),
        "Deletes pod lens-node-shell-ip-10-4-2-57 in kube-system on staging-eu. Nothing owns it, \
         so nothing recreates it, and any shell still attached to it ends."
    );
    let owned = ObjectRef {
        context: ctx("staging-eu"),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Pod,
        name: "payments-gateway-66b4d7c8f-lm5sd".to_owned(),
    };
    let plan = wait_ticket(api.prepare(Action::DeletePod, owned)).unwrap();
    assert!(
        plan.effect().contains("creates a replacement"),
        "{}",
        plan.effect()
    );
    assert!(
        !plan.effect().contains("Nothing owns it"),
        "{}",
        plan.effect()
    );
}

fn script_with(shells: Option<&[&str]>, start_error: Option<&str>) -> crate::ExecScript {
    crate::ExecScript {
        greeting: "/ $ ".to_owned(),
        prompt: "/ $ ".to_owned(),
        installed_shells: shells.map(|list| list.iter().map(|s| (*s).to_owned()).collect()),
        start_error: start_error.map(str::to_owned),
        ..crate::ExecScript::default()
    }
}

fn programs(spy: &super::test_support::Spy) -> Vec<String> {
    spy.exec_attempts().into_iter().map(|(_, p)| p).collect()
}

#[test]
fn a_shell_exec_moves_past_missing_shells_to_the_first_that_exists() {
    // observed: on a kind node (containerd 1.7.15, runc, Kubernetes 1.30.0, 2026-11-29) the
    // runtime answers a missing absolute path with `exec: "<path>": stat <path>: no such file or
    // directory`. derived: the order is /bin/sh, /bin/bash, /busybox/sh, /bin/ash, so a
    // container with only /busybox/sh is asked three times and the third runs.
    let script = script_with(Some(&["/busybox/sh"]), None);
    let (api, spy) = api_over_fixture(FixtureBackend::demo_with_exec("checkout", POD, &script));
    let mut session = api.open_terminal(&exec_kind(), TermSize::default());
    wait_for_output(&session, "/ $ ");
    assert_eq!(session.state(), TermState::Open);
    assert_eq!(programs(&spy), ["/bin/sh", "/bin/bash", "/busybox/sh"]);
    session.close();
}

#[test]
fn a_container_with_no_shell_is_a_typed_state_naming_every_shell_tried() {
    // observed: the same kind-node wording for all four shells (2026-11-29), and the owner's
    // report of a distroless pod. derived from rule A1 and the brief: no shell is a state of its
    // own, not "Session ended"; it lists the four shells in order, and offers a copyable
    // `kubectl debug` command with the context, namespace, pod and `--target=<container>`.
    let script = script_with(Some(&[]), None);
    let (api, spy) = api_over_fixture(FixtureBackend::demo_with_exec("checkout", POD, &script));
    let session = api.open_terminal(&exec_kind(), TermSize::default());
    wait_until(|| !session.state().is_live());
    let TermState::NoShell(none) = session.state() else {
        panic!("expected NoShell, got {:?}", session.state());
    };
    assert_eq!(none.container, "app");
    assert_eq!(
        none.tried,
        ["/bin/sh", "/bin/bash", "/busybox/sh", "/bin/ash"]
    );
    assert_eq!(
        none.debug_command,
        format!(
            "kubectl --context staging-eu -n checkout debug -it {POD} --image=busybox:1.36 --target=app"
        )
    );
    assert_eq!(programs(&spy), none.tried);
    assert_eq!(output_of(&session), "");
}

#[test]
fn another_failure_stops_the_walk_and_is_shown_with_one_prefix() {
    // derived from rule A1: only "executable not found" moves to the next shell. A permission
    // error on /bin/sh ends the session with the runtime's words and /bin/bash is never asked.
    // The doubled "Internal error occurred: " prefix (observed 2026-11-29) is collapsed.
    let denied = "Internal error occurred: Internal error occurred: error executing command in container: exec: \"/bin/sh\": permission denied";
    let script = script_with(None, Some(denied));
    let (api, spy) = api_over_fixture(FixtureBackend::demo_with_exec("checkout", POD, &script));
    let session = api.open_terminal(&exec_kind(), TermSize::default());
    wait_until(|| !session.state().is_live());
    let TermState::Ended { reason, .. } = session.state() else {
        panic!("expected Ended, got {:?}", session.state());
    };
    assert_eq!(
        reason,
        "Internal error occurred: error executing command in container: exec: \"/bin/sh\": permission denied"
    );
    assert_eq!(programs(&spy), ["/bin/sh"]);
}

#[test]
fn an_explicit_command_never_falls_back_to_a_shell() {
    // derived from the brief: only a shell request walks the list; a node shell's exact command
    // is run as given, so the fixture is asked for no shell at all.
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let TerminalKind::PodExec {
        target, container, ..
    } = exec_kind()
    else {
        panic!("exec_kind is a pod exec");
    };
    let kind = TerminalKind::PodExec {
        target,
        container,
        command: vec!["env".to_owned()],
    };
    let mut session = api.open_terminal(&kind, TermSize::default());
    wait_for_output(&session, "/app $ ");
    assert_eq!(spy.exec_attempts().len(), 0);
    session.close();
}

#[cfg(unix)]
#[test]
fn a_kubectl_aimed_at_another_context_typed_in_a_local_terminal_is_refused_through_open_terminal() {
    // provenance: derived from the guards' rules (terminal_scope): a `--context` naming another
    // cluster is refused with the bound context named. Through `open_terminal`, the path the app
    // takes; the shell is bash from a temporary HOME and the tools are stand-ins.
    use crate::terminal::bench::{Bench, Replies, refusal, run_typed, text};
    let bench = Bench::new("api-refused");
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    api.set_local_terminal(bench.config(Some("/bin/bash")));
    let mut session = api.open_terminal(&local_kind(), TermSize::default());
    wait_until(|| matches!(session.state(), TermState::Open));
    let mut replies = Replies::default();
    run_typed(&session, &mut replies, "", 0);
    run_typed(
        &session,
        &mut replies,
        "kubectl --context elsewhere get pods",
        1,
    );
    let said = text(&session);
    assert!(refusal(&said, "--context"), "{said}");
    assert!(!said.contains("REAL-"), "{said}");
    assert_eq!(spy.wave5.execs.load(Ordering::SeqCst), 0);
    session.close();
}

#[cfg(windows)]
#[test]
fn a_local_terminal_on_windows_refuses_a_shell_other_than_powershell() {
    // derived: rule A1 and the Windows guard rule: only PowerShell has the cluster guards, so a
    // configured cmd.exe is refused with its reason and never started.
    let dir = std::env::temp_dir().join(format!("kubecortex-api-local-cmd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = scripted_shell(&dir, "exit 0");
    config.shell = Some("cmd.exe".into());
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    api.set_local_terminal(config);
    let session = api.open_terminal(&local_kind(), TermSize::default());
    wait_until(|| matches!(session.state(), TermState::Failed(_)));
    let TermState::Failed(error) = session.state() else {
        panic!("expected Failed, got {:?}", session.state());
    };
    assert!(
        error.message.contains("is not a PowerShell"),
        "{}",
        error.message
    );
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_file(fixture_kubeconfig(&dir)).unwrap();
}
