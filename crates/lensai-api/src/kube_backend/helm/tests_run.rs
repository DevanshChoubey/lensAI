//! Tests for the helm arguments, `helm_info`, the runner and the dry run and run (rules A4, A5,
//! D7, D8). Fictional names (rule E7). No real `helm` is run and no cluster is used: the fake
//! `helm` is a shell script written into a temp directory.
//!
//! Provenance (rule A6): the flags are `derived` from the Helm documentation, read 2026-11-29:
//! - Helm 3 `https://helm.sh/docs/v3/helm/helm_rollback/`: `helm rollback <RELEASE> [REVISION]`,
//!   `--dry-run` "simulate a rollback"; `https://helm.sh/docs/v3/helm/helm_uninstall/`:
//!   `--dry-run` "simulate a uninstall".
//! - Helm 4 `https://helm.sh/docs/helm/helm_rollback/`: `--dry-run string[="unset"]` with the
//!   values `none`, `client`, `server`, so a bare `--dry-run` would be `unset` and the mode is
//!   given in one argument; `https://helm.sh/docs/helm/helm_uninstall/`: `--dry-run` is a switch.
//! - Both: `--namespace` / `-n` is a global flag (`helm help`). `helm version --short` prints
//!   `v3.19.0+g...` (Helm 3) and `v4.0.0+g...` (Helm 4).
//!
//! `observed`: none yet. Recorded real helm output is a follow-up for the owner.

use super::args::{Major, build, dry_run_flag, dry_run_summary, validate};
use super::info::parse_version;
use super::runner::{SHOWN_BYTES, cut, retargets};
use lensai_core::{ContextId, HelmOp, ReleaseRef};
// The runner tests below run a shell script as `helm`, so they and what only they use are Unix.
#[cfg(unix)]
use {
    super::info::find,
    super::run::{dry_run, run},
    super::runner::{Finished, Invocation, start},
    lensai_core::HelmBlock,
    std::ffi::OsString,
    std::future::Future,
    std::path::{Path, PathBuf},
    std::sync::Mutex,
    std::time::Duration,
};

fn release(name: &str, namespace: &str) -> ReleaseRef {
    ReleaseRef {
        context: ContextId("c".to_owned()),
        namespace: namespace.to_owned(),
        name: name.to_owned(),
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

const ROLLBACK: HelmOp = HelmOp::Rollback { to: 3 };

#[test]
fn helm_3_dry_run_flags() {
    let r = release("web", "shop");
    assert_eq!(
        build(&r, ROLLBACK, Major::Three, true),
        strings(&["rollback", "web", "3", "--namespace", "shop", "--dry-run"])
    );
    assert_eq!(
        build(&r, HelmOp::Uninstall, Major::Three, true),
        strings(&["uninstall", "web", "--namespace", "shop", "--dry-run"])
    );
}

#[test]
fn helm_4_rollback_dry_run_gives_the_mode_in_one_argument() {
    let r = release("web", "shop");
    let args = build(&r, ROLLBACK, Major::Four, true);
    assert_eq!(
        args,
        strings(&[
            "rollback",
            "web",
            "3",
            "--namespace",
            "shop",
            "--dry-run=server"
        ])
    );
    assert!(
        !args.iter().any(|a| a == "--dry-run"),
        "a bare --dry-run would mean unset"
    );
}

#[test]
fn helm_4_uninstall_dry_run_is_the_switch() {
    assert_eq!(
        build(
            &release("web", "shop"),
            HelmOp::Uninstall,
            Major::Four,
            true
        ),
        strings(&["uninstall", "web", "--namespace", "shop", "--dry-run"])
    );
}

#[test]
fn a_real_run_has_no_dry_run_flag_and_no_extra_flags() {
    let r = release("web", "shop");
    for major in [Major::Three, Major::Four] {
        assert_eq!(
            build(&r, ROLLBACK, major, false),
            strings(&["rollback", "web", "3", "--namespace", "shop"])
        );
        assert_eq!(
            build(&r, HelmOp::Uninstall, major, false),
            strings(&["uninstall", "web", "--namespace", "shop"])
        );
        for flag in [
            "--wait",
            "--force",
            "--keep-history",
            "--timeout",
            "--no-hooks",
        ] {
            assert!(!build(&r, ROLLBACK, major, true).iter().any(|a| a == flag));
        }
    }
}

#[test]
fn names_that_could_be_read_as_flags_are_refused() {
    let ok = release("web", "shop");
    assert!(validate(&ok, ROLLBACK).is_ok());
    assert!(validate(&release("--evil", "shop"), ROLLBACK).is_err());
    assert!(validate(&release("web", "--all-namespaces"), HelmOp::Uninstall).is_err());
    assert!(validate(&release("", "shop"), HelmOp::Uninstall).is_err());
    assert!(validate(&release("Web", "shop"), HelmOp::Uninstall).is_err());
    assert!(validate(&release("web", "a.b"), HelmOp::Uninstall).is_err());
    assert!(validate(&release("web", "shop"), HelmOp::Rollback { to: 0 }).is_err());
    assert!(validate(&release("web", "shop"), HelmOp::Rollback { to: -1 }).is_err());
    assert!(validate(&release(&"a".repeat(53), "shop"), HelmOp::Uninstall).is_ok());
    assert!(validate(&release(&"a".repeat(54), "shop"), HelmOp::Uninstall).is_err());
    assert!(validate(&release("web", &"a".repeat(64)), HelmOp::Uninstall).is_err());
}

#[test]
fn the_dry_run_summary_names_the_flag_and_claims_nothing_else() {
    let r = release("web", "shop");
    let three = dry_run_summary(&r, ROLLBACK, Major::Three);
    assert!(three.starts_with("Helm 3 accepted a dry run"));
    assert!(three.contains("helm rollback web 3 --dry-run"));
    let four = dry_run_summary(&r, ROLLBACK, Major::Four);
    assert!(four.contains("a server-side dry run") && four.contains("--dry-run=server"));
    assert_eq!(dry_run_flag(HelmOp::Uninstall, Major::Four), "--dry-run");
}

#[test]
fn versions_parse_as_helm_prints_them() {
    // provenance: derived from `helm version --short` in the docs listed in the module comment.
    let table: [(&str, Option<(&str, u64)>); 8] = [
        ("v3.19.0+g1234567\n", Some(("v3.19.0", 3))),
        ("v4.0.0+gabcdef0", Some(("v4.0.0", 4))),
        ("v2.17.0+ga690bad", Some(("v2.17.0", 2))),
        ("v3.20.0-rc.1+g1", Some(("v3.20.0-rc.1", 3))),
        ("", None),
        ("helm", None),
        ("3.19.0", None),
        ("vx.1.0", None),
    ];
    for (text, want) in table {
        let got = parse_version(text);
        assert_eq!(
            got.as_ref().map(|(v, m)| (v.as_str(), *m)),
            want,
            "{text:?}"
        );
    }
}

#[cfg(unix)]
fn block<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(f)
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// Writing an executable and running it at once can fail with ETXTBSY while another test's
    /// fork holds the write handle; scripts are made one at a time.
    static MAKING: Mutex<()> = Mutex::new(());

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lens-h1-test-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    /// A `helm` that is a shell script.
    fn fake_helm(dir: &Path, body: &str) -> PathBuf {
        let _guard = MAKING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = dir.join("helm");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        path
    }

    /// One `ps` column for `pid`, or `None` when no such process exists. macOS has no /proc, so
    /// the helpers ask `ps -o <keyword>= -p <pid>` (POSIX ps; procps behaviour checked on Linux
    /// 2026-11-30, macOS `ps` takes the same options). `ps` exits non-zero and prints nothing for
    /// a pid that is gone; a missing `ps` fails the test rather than reading as "not running".
    fn ps_column(pid: u32, keyword: &str) -> Option<String> {
        let out = std::process::Command::new("ps")
            .args(["-o", &format!("{keyword}="), "-p", &pid.to_string()])
            .output()
            .expect("ps runs");
        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (out.status.success() && !text.is_empty()).then_some(text)
    }

    /// Whether `pid` runs: it exists and is not a zombie (state starting with `Z`).
    fn running(pid: u32) -> bool {
        ps_column(pid, "stat").is_some_and(|state| !state.starts_with('Z'))
    }

    fn pgid(pid: u32) -> Option<u32> {
        ps_column(pid, "pgid")?.parse().ok()
    }

    fn kill(pid: u32) {
        let _ = std::process::Command::new("kill")
            .arg(pid.to_string())
            .status();
    }

    fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
        for _ in 0..100 {
            if condition() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn invocation<'a>(program: &'a Path, args: &'a [String], detached: bool) -> Invocation<'a> {
        Invocation {
            program,
            args,
            kubeconfig: None,
            detached,
        }
    }

    #[test]
    fn dropping_a_detached_runner_leaves_the_child_running_in_its_own_process_group() {
        // provenance: derived from the owner decision (docs/plans/decisions.md, Wave 6, "Quit
        // while a Helm rollback or uninstall runs"): the app quitting must not stop helm. `sleep`
        // stands in for helm; `ps -o pgid=` prints the process group (POSIX ps).
        let dir = scratch_dir("detached");
        let sleep = fake_helm(&dir, "exec sleep 30");
        let args: Vec<String> = Vec::new();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let runner = rt
            .block_on(async { start(&invocation(&sleep, &args, true)) })
            .expect("started");
        let pid = runner.pid().expect("pid");
        drop(runner);
        drop(rt);
        std::thread::sleep(Duration::from_millis(300));
        let alive = running(pid);
        let group = pgid(pid);
        kill(pid);
        assert!(alive, "the child outlived the runner and the runtime");
        assert_eq!(
            group,
            Some(pid),
            "its own process group, so a signal to the app's group misses it"
        );
        assert_ne!(group, Some(std::process::id()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_detached_child_that_writes_after_the_runner_is_gone_is_not_killed_by_sigpipe() {
        // provenance: derived from the runner's design: stdout and stderr are files, not pipes,
        // so a write after the reader is gone cannot raise SIGPIPE. The marker is touched after
        // both writes; if the child died on the first write it would never appear.
        let dir = scratch_dir("pipe");
        let marker = dir.join("done");
        let helm = fake_helm(
            &dir,
            &format!(
                "sleep 0.5; echo out; echo err >&2; touch '{}'",
                marker.display()
            ),
        );
        let args: Vec<String> = Vec::new();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let runner = rt
            .block_on(async { start(&invocation(&helm, &args, true)) })
            .expect("started");
        drop(runner);
        drop(rt);
        assert!(wait_for(|| marker.exists()), "the child ran to the end");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_dry_run_child_is_killed_when_its_runner_is_dropped() {
        // provenance: derived from the cancel rule: a dry run changes nothing and can be
        // abandoned, so `kill_on_drop(true)`.
        let dir = scratch_dir("dry");
        let sleep = fake_helm(&dir, "exec sleep 30");
        let args: Vec<String> = Vec::new();
        block(async {
            let runner = start(&invocation(&sleep, &args, false)).expect("started");
            let pid = runner.pid().expect("pid");
            assert!(running(pid));
            drop(runner);
            assert!(wait_for(|| !running(pid)), "killed on drop");
        });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn finish_returns_the_exit_code_and_stderr_removes_the_kubeconfig_and_never_reads_stdout() {
        let dir = scratch_dir("finish");
        let kubeconfig = dir.join("kubeconfig");
        std::fs::write(&kubeconfig, "k").expect("kubeconfig");
        let helm = fake_helm(&dir, "echo STDOUT-SENTINEL; echo 'Error: boom' >&2; exit 3");
        let args: Vec<String> = Vec::new();
        let finished = block(async {
            let runner = start(&Invocation {
                program: &helm,
                args: &args,
                kubeconfig: Some(&kubeconfig),
                detached: true,
            })
            .expect("started");
            runner.finish(Duration::from_secs(20)).await
        });
        assert_eq!(
            finished,
            Finished::Exited {
                code: Some(3),
                stderr: "Error: boom".to_owned()
            }
        );
        assert!(!format!("{finished:?}").contains("STDOUT-SENTINEL"));
        assert!(
            !kubeconfig.exists(),
            "the credential file is removed once the child has exited"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_timeout_leaves_the_child_running_and_says_so() {
        // provenance: derived from the owner decision: helm is never stopped half way.
        let dir = scratch_dir("slow");
        let sleep = fake_helm(&dir, "exec sleep 30");
        let args: Vec<String> = Vec::new();
        let (finished, pid) = block(async {
            let runner = start(&invocation(&sleep, &args, true)).expect("started");
            let pid = runner.pid().expect("pid");
            (runner.finish(Duration::from_millis(150)).await, pid)
        });
        let alive = running(pid);
        kill(pid);
        assert_eq!(finished, Finished::StillRunning);
        assert!(alive);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_child_gets_the_scoped_kubeconfig() {
        let dir = scratch_dir("env");
        let out = dir.join("env.txt");
        let helm = fake_helm(
            &dir,
            &format!("echo \"kc=$KUBECONFIG\" > '{}'", out.display()),
        );
        let scoped = dir.join("scoped");
        let args: Vec<String> = Vec::new();
        let finished = block(async {
            let runner = start(&Invocation {
                program: &helm,
                args: &args,
                kubeconfig: Some(&scoped),
                detached: true,
            })
            .expect("started");
            runner.finish(Duration::from_secs(20)).await
        });
        assert!(matches!(finished, Finished::Exited { code: Some(0), .. }));
        let written = std::fs::read_to_string(&out).expect("written");
        assert_eq!(written.trim(), format!("kc={}", scoped.display()));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn recording_helm(dir: &Path, exit: i32, stderr: &str) -> PathBuf {
        let record = dir.join("record");
        fake_helm(
            dir,
            &format!(
                "printf '%s\\n' \"$@\" > '{}.args'; echo \"$KUBECONFIG\" > '{}.kc'; \
                 echo STDOUT-SENTINEL; echo '{stderr}' >&2; exit {exit}",
                record.display(),
                record.display()
            ),
        )
    }

    fn tool(path: PathBuf, major: Major) -> super::super::info::Tool {
        super::super::info::Tool { path, major }
    }

    fn recorded_args(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("record.args"))
            .expect("recorded")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn a_dry_run_starts_helm_with_the_right_flags_and_reports_acceptance() {
        for (major, want_flag) in [
            (Major::Three, "--dry-run"),
            (Major::Four, "--dry-run=server"),
        ] {
            let dir = scratch_dir("dryrun");
            let kubeconfig = dir.join("scoped");
            std::fs::write(&kubeconfig, "k").expect("kubeconfig");
            let helm = tool(recording_helm(&dir, 0, ""), major);
            let summary = block(dry_run(
                &helm,
                &release("web", "shop"),
                ROLLBACK,
                &kubeconfig,
            ))
            .expect("accepted");
            assert!(summary.contains(want_flag), "{summary}");
            assert!(!summary.contains("STDOUT-SENTINEL"));
            assert_eq!(
                recorded_args(&dir),
                strings(&["rollback", "web", "3", "--namespace", "shop", want_flag])
            );
            let kc = std::fs::read_to_string(dir.join("record.kc")).expect("kc");
            assert_eq!(kc.trim(), kubeconfig.display().to_string());
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_real_run_has_no_dry_run_flag_and_a_failure_carries_stderr_once() {
        let dir = scratch_dir("realrun");
        let kubeconfig = dir.join("scoped");
        std::fs::write(&kubeconfig, "k").expect("kubeconfig");
        let helm = tool(
            recording_helm(&dir, 1, "Error: release not found"),
            Major::Four,
        );
        let error = block(run(
            &helm,
            &release("web", "shop"),
            HelmOp::Uninstall,
            &kubeconfig,
        ))
        .expect_err("exit 1");
        assert_eq!(
            recorded_args(&dir),
            strings(&["uninstall", "web", "--namespace", "shop"])
        );
        assert_eq!(
            error.message,
            "helm exited with code 1: Error: release not found"
        );
        assert_eq!(error.message.matches("release not found").count(), 1);
        assert!(!error.message.contains("STDOUT-SENTINEL"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_run_that_exits_zero_says_only_that_helm_exited() {
        let dir = scratch_dir("ok");
        let kubeconfig = dir.join("scoped");
        std::fs::write(&kubeconfig, "k").expect("kubeconfig");
        let helm = tool(recording_helm(&dir, 0, ""), Major::Three);
        let said = block(run(&helm, &release("web", "shop"), ROLLBACK, &kubeconfig)).expect("ok");
        assert_eq!(said, "helm exited normally");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn aborting_a_run_midway_still_lets_helm_finish() {
        // provenance: derived from the owner decision: the task that awaits a run may be
        // dropped (the app quitting) and helm carries on and completes.
        let dir = scratch_dir("abort");
        let marker = dir.join("finished");
        let kubeconfig = dir.join("scoped");
        std::fs::write(&kubeconfig, "k").expect("kubeconfig");
        let helm = tool(
            fake_helm(&dir, &format!("sleep 0.6; touch '{}'", marker.display())),
            Major::Three,
        );
        let r = release("web", "shop");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        rt.block_on(async {
            let outcome = tokio::time::timeout(
                Duration::from_millis(150),
                run(&helm, &r, HelmOp::Uninstall, &kubeconfig),
            )
            .await;
            assert!(outcome.is_err(), "the caller gave up first");
        });
        drop(rt);
        assert!(wait_for(|| marker.exists()), "helm was not stopped");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_program_is_a_start_failure_and_the_kubeconfig_is_removed() {
        let dir = scratch_dir("missing");
        let kubeconfig = dir.join("scoped");
        std::fs::write(&kubeconfig, "k").expect("kubeconfig");
        let helm = tool(dir.join("no-such-helm"), Major::Three);
        let error = block(run(
            &helm,
            &release("web", "shop"),
            HelmOp::Uninstall,
            &kubeconfig,
        ))
        .expect_err("cannot start");
        assert!(error.message.contains("could not be started"));
        assert!(!kubeconfig.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn find_in(dir: &Path) -> Result<(lensai_core::HelmInfo, super::super::info::Tool), HelmBlock> {
        let path: OsString = dir.as_os_str().to_owned();
        block(find(&path))
    }

    #[test]
    fn helm_info_reads_the_major_of_a_helm_3_and_a_helm_4() {
        for (printed, major) in [("v3.19.0+g1234567", 3_u8), ("v4.0.0+gabcdef0", 4)] {
            let dir = scratch_dir("info");
            fake_helm(&dir, &format!("echo '{printed}'"));
            let (info, _) = find_in(&dir).expect("supported");
            assert_eq!(info.major, major);
            assert_eq!(info.version, printed.split('+').next().unwrap_or_default());
            assert!(info.path.ends_with("helm"));
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn any_other_helm_is_unsupported_with_a_reason_and_a_missing_helm_is_no_helm() {
        let dir = scratch_dir("old");
        fake_helm(&dir, "echo 'v2.17.0+ga690bad'");
        match find_in(&dir) {
            Err(HelmBlock::NoHelm { install_hint }) => {
                assert!(install_hint.contains("v2.17.0") && install_hint.contains("not supported"));
            }
            Ok(_) | Err(_) => panic!("expected unsupported"),
        }
        fake_helm(&dir, "echo 'not a version'");
        // A missing helm and an unsupported one are told apart by their hint, not by one text.
        let missing = scratch_dir("absent");
        let Err(HelmBlock::NoHelm {
            install_hint: missing_hint,
        }) = find_in(&missing)
        else {
            panic!("expected no helm")
        };
        assert!(missing_hint.contains("no helm program was found"));
        assert!(!missing_hint.contains("not supported"));
        let _ = std::fs::remove_dir_all(missing);
        assert!(matches!(find_in(&dir), Err(HelmBlock::NoHelm { .. })));
        fake_helm(&dir, "exit 1");
        assert!(matches!(find_in(&dir), Err(HelmBlock::NoHelm { .. })));
        let empty = scratch_dir("none");
        assert!(matches!(find_in(&empty), Err(HelmBlock::NoHelm { .. })));
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(empty);
    }
}

#[test]
fn variables_that_would_retarget_helm_are_removed_from_the_child() {
    // provenance: derived from the Helm environment-variable list (`helm help`, "Environment
    // variables", read 2026-11-29): the ones that choose cluster, namespace or storage driver.
    for name in [
        "KUBECONFIG",
        "HELM_KUBECONTEXT",
        "HELM_KUBEAPISERVER",
        "HELM_KUBETOKEN",
        "HELM_NAMESPACE",
        "HELM_DRIVER",
        "HELM_DRIVER_SQL_CONNECTION_STRING",
    ] {
        assert!(retargets(name), "{name}");
    }
    for name in ["PATH", "HOME", "HELM_CACHE_HOME", "HELM_DEBUG"] {
        assert!(!retargets(name), "{name}");
    }
}

#[test]
fn error_text_is_cut_on_a_character_boundary_and_says_so() {
    assert_eq!(cut("short", SHOWN_BYTES), "short");
    let text = "é".repeat(2000); // 4000 bytes
    let cut_text = cut(&text, SHOWN_BYTES);
    assert!(cut_text.ends_with(&format!(" [cut at {SHOWN_BYTES} bytes]")));
    let body = cut_text.trim_end_matches(&format!(" [cut at {SHOWN_BYTES} bytes]"));
    assert_eq!(
        body.len(),
        SHOWN_BYTES,
        "2048 is even, so it falls on a boundary of 2-byte chars"
    );
    let odd = cut(&text, 2047);
    assert!(odd.starts_with(&"é".repeat(1023)) && !odd.contains('\u{fffd}'));
}
