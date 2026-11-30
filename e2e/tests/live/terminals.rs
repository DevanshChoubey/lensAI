use crate::pod_with_prefix;
use lensai_api::{Confirmation, NodeShellCleanup, TerminalSession};
use lensai_core::{
    ObjectRef, QueryErrorKind, QueryResult, ResourceKind, TermSize, TermState, TerminalKind,
};
use lensai_e2e::scenario::{LEDGER, NODE, PAYMENTS};
use lensai_e2e::{Harness, WAIT, await_ticket, eventually, watch_rows};

fn ledger_pod(h: &Harness) -> ObjectRef {
    let watch = h.api.watch_pods(&h.context, Harness::ns(PAYMENTS));
    let rows = watch_rows(&watch, "ledger running", |rows| {
        pod_with_prefix(rows, LEDGER).is_some_and(|p| p.status == "Running" && p.ready.ready == 1)
    });
    ObjectRef {
        context: h.context.clone(),
        namespace: Some(PAYMENTS.to_owned()),
        kind: ResourceKind::Pod,
        name: pod_with_prefix(&rows, LEDGER).expect("ledger").name.clone(),
    }
}

fn output_of(session: &TerminalSession) -> String {
    String::from_utf8_lossy(&session.read_from(0).bytes).into_owned()
}

fn wait_for_text(session: &TerminalSession, needle: &str) -> String {
    eventually(&format!("terminal output {needle:?}"), WAIT, || {
        let text = output_of(session);
        if text.contains(needle) {
            Ok(text)
        } else {
            Err(format!("{text:?} / {:?}", session.state()))
        }
    })
}

#[test]
fn exec_runs_a_command_in_the_container_and_ends() {
    // derived: `sh -c 'echo e2e-$((6*7))'` prints e2e-42 (POSIX arithmetic expansion: 6*7 = 42)
    // and exits 0, so the session must show that text and end.
    let h = Harness::connect();
    let kind = TerminalKind::PodExec {
        target: ledger_pod(&h),
        container: "ledger".to_owned(),
        command: vec![
            "sh".to_owned(),
            "-c".to_owned(),
            "echo e2e-$((6*7))".to_owned(),
        ],
    };
    let session = h.api.open_terminal(&kind, TermSize::default());
    wait_for_text(&session, "e2e-42");
    eventually("the session to end", WAIT, || match session.state() {
        TermState::Ended { .. } => Ok(()),
        other => Err(format!("{other:?}")),
    });
}

#[test]
fn an_interactive_shell_takes_typed_input() {
    // derived: typing `echo typed-$((5*5))` into sh prints typed-25 (the tty echoes the typed
    // text with the literal `$((5*5))`, never the expansion, so `typed-25` can only come from sh
    // running the command). `exit` ends the shell.
    let h = Harness::connect();
    let kind = TerminalKind::PodExec {
        target: ledger_pod(&h),
        container: "ledger".to_owned(),
        command: vec!["sh".to_owned()],
    };
    let session = h.api.open_terminal(&kind, TermSize::new(100, 30));
    eventually("the session to open", WAIT, || match session.state() {
        TermState::Open => Ok(()),
        other => Err(format!("{other:?}")),
    });
    session.write(b"echo typed-$((5*5))\n").expect("write");
    wait_for_text(&session, "typed-25");
    session.write(b"exit\n").expect("write");
    eventually("the shell to end", WAIT, || match session.state() {
        TermState::Ended { .. } => Ok(()),
        other => Err(format!("{other:?}")),
    });
}

#[test]
fn exec_of_a_command_that_does_not_exist_is_not_a_quiet_clean_end() {
    // derived: rule A1 (never a wrong value). Running /no/such/binary fails in the container
    // runtime ("executable file not found"/"no such file"). The session must be Failed, or Ended
    // with a reason that is not an ordinary exit, and its output or reason must say so.
    let h = Harness::connect();
    let kind = TerminalKind::PodExec {
        target: ledger_pod(&h),
        container: "ledger".to_owned(),
        command: vec!["/no/such/binary".to_owned()],
    };
    let session = h.api.open_terminal(&kind, TermSize::default());
    let state = eventually("a final state", WAIT, || match session.state() {
        s @ (TermState::Ended { .. } | TermState::Failed(_)) => Ok(s),
        other => Err(format!("{other:?}")),
    });
    let shown = format!("{state:?} {}", output_of(&session)).to_lowercase();
    assert!(
        shown.contains("no such") || shown.contains("not found") || shown.contains("executable"),
        "the user is not told why: {shown}"
    );
}

#[test]
fn the_node_shell_is_gated_lands_on_the_node_and_cleans_up_its_pod() {
    // derived: the debug pod is privileged with hostPID and runs `nsenter -t 1 -m -u -i -n -p
    // sh`, so the shell lives in the node's namespaces: `hostname` prints the node's name
    // (kind names the node container <cluster>-control-plane). The image is alpine:3.22, the one
    // image loaded into the cluster (the default busybox:1.36 is not, and nothing else is pulled).
    // The pod is created only on confirm, and is deleted when the session closes.
    let h = Harness::connect();
    h.api.set_node_shell_image("alpine:3.22");
    let plan =
        await_ticket(h.api.prepare_node_shell(h.context.clone(), NODE.to_owned())).expect("plan");
    assert_eq!(plan.image(), "alpine:3.22");
    assert!(
        matches!(plan.dry_run(), lensai_core::DryRun::Accepted { .. }),
        "{:?}",
        plan.dry_run()
    );
    let pods = || {
        h.kubectl(&[
            "-n",
            "kube-system",
            "get",
            "pods",
            "-l",
            "app.kubernetes.io/managed-by=lensai",
            "-o",
            "name",
        ])
    };
    assert!(
        String::from_utf8_lossy(&pods().stdout).trim().is_empty(),
        "prepare must create no pod"
    );

    // Gate: a protected context refuses without the node name.
    h.api
        .set_protected(&h.context, true)
        .expect("marking production");
    let gated =
        await_ticket(h.api.prepare_node_shell(h.context.clone(), NODE.to_owned())).expect("plan");
    match await_ticket(
        h.api
            .open_node_shell(gated, Confirmation::default(), TermSize::default()),
    ) {
        Err(error) => assert_eq!(error.kind, QueryErrorKind::Refused, "{error:?}"),
        Ok(_) => panic!("a node shell opened without the typed name on a protected context"),
    }
    assert!(
        String::from_utf8_lossy(&pods().stdout).trim().is_empty(),
        "a refusal must create no pod"
    );
    // provenance: A11 (rule A11 in docs/engineering-rules.md: turning production off needs the
    // context name typed). Was: `set_protected(.., false)` cleared the flag; now that is refused,
    // so the flag is cleared through `turn_off_production` with the name typed.
    h.api
        .turn_off_production(&h.context, h.context.as_str())
        .expect("turning production off with the name typed");

    let mut session = await_ticket(h.api.open_node_shell(
        plan,
        Confirmation::default(),
        TermSize::default(),
    ))
    .expect("session");
    eventually("the session to open", WAIT, || match session.state() {
        TermState::Open => Ok(()),
        other => Err(format!("{other:?}")),
    });
    session.write(b"echo host=$(hostname)\n").expect("write");
    wait_for_text(&session, &format!("host={NODE}"));
    assert!(
        !String::from_utf8_lossy(&pods().stdout).trim().is_empty(),
        "the debug pod exists while open"
    );

    session.close();
    eventually("the debug pod to be deleted", WAIT, || {
        let out = pods();
        let left = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!("{left}; cleanup {:?}", session.cleanup()))
        }
    });
    eventually("cleanup to report Deleted", WAIT, || {
        match session.cleanup() {
            NodeShellCleanup::Deleted => Ok(()),
            other => Err(format!("{other:?}")),
        }
    });
    match await_ticket(h.api.leftover_node_shells(&h.context)) {
        QueryResult::Value(s) => assert!(s.value.is_empty(), "{:?}", s.value),
        other => panic!("leftovers: {other:?}"),
    }
}
