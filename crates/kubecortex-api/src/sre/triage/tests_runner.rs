//! Fake commands: `/bin/sh` scripts written into a temp dir by each test (run as `sh <script>`,
//! never exec'ing a freshly written file). No real AI CLI runs. Expected values are `derived`
//! from design section 3: an empty temporary directory, a cleared environment, the brief on
//! stdin only, a timeout, cancellation, and the app reading only the printed answer. Unix only:
//! the helpers need `/bin/sh`.

use super::runner::{RunFailure, RunSpec, STDOUT_MAX, Scratch, run};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::watch;

fn script(dir: &Path, body: &str) -> PathBuf {
    let p = dir.join("fake.sh");
    std::fs::write(&p, body).unwrap();
    p
}

fn spec(script: &Path, timeout: Duration) -> RunSpec {
    RunSpec {
        program: PathBuf::from("/bin/sh"),
        args: vec![script.to_string_lossy().into_owned()],
        env: vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned())],
        timeout,
    }
}

fn no_cancel() -> watch::Receiver<bool> {
    let (tx, rx) = watch::channel(false);
    // Keep the sender alive for the test's length: a dropped sender must not cancel.
    std::mem::forget(tx);
    rx
}

const LONG: Duration = Duration::from_secs(30);

fn scratch(base: &Path) -> Scratch {
    Scratch::create(base, 1).unwrap()
}

#[tokio::test]
async fn the_brief_goes_in_on_stdin_and_stdout_comes_back() {
    let d = tempfile::tempdir().unwrap();
    let s = script(d.path(), "cat\n");
    let sc = scratch(d.path());
    let out = run(&spec(&s, LONG), "hello\nworld\n", &sc, no_cancel())
        .await
        .unwrap();
    assert_eq!(out.stdout, "hello\nworld\n");
}

#[tokio::test]
async fn it_runs_in_an_empty_directory_made_for_it_and_removed_after() {
    let d = tempfile::tempdir().unwrap();
    let s = script(d.path(), "pwd -P\nls -A | wc -l\necho \"$TMPDIR\"\n");
    let sc = scratch(d.path());
    let path = sc.path().to_owned();
    let out = run(&spec(&s, LONG), "", &sc, no_cancel()).await.unwrap();
    let mut lines = out.stdout.lines();
    let cwd = lines.next().unwrap();
    // macOS temp dirs are symlinks (`/var` to `/private/var`): compare resolved paths.
    assert_eq!(
        std::fs::canonicalize(cwd).unwrap(),
        std::fs::canonicalize(&path).unwrap()
    );
    assert_eq!(
        lines.next().unwrap().trim(),
        "0",
        "the directory starts empty"
    );
    assert_eq!(
        Path::new(lines.next().unwrap()),
        path,
        "TMPDIR is the run directory"
    );
    drop(sc);
    assert!(!path.exists(), "removed after the run");
}

#[test]
fn the_run_directory_is_private_and_never_reused() {
    let d = tempfile::tempdir().unwrap();
    let sc = scratch(d.path());
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(sc.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    // The same number again would be a directory that already exists: refused, not shared.
    assert!(Scratch::create(d.path(), 1).is_err());
}

#[tokio::test]
async fn only_the_environment_it_was_given_is_there() {
    let d = tempfile::tempdir().unwrap();
    let s = script(d.path(), "env\n");
    let sc = scratch(d.path());
    let mut sp = spec(&s, LONG);
    sp.env.push(("HOME".to_owned(), "/home/someone".to_owned()));
    let out = run(&sp, "", &sc, no_cancel()).await.unwrap();
    let mut names: Vec<&str> = out
        .stdout
        .lines()
        .filter_map(|l| l.split_once('=').map(|(k, _)| k))
        // What a shell adds for itself.
        .filter(|k| !["PWD", "OLDPWD", "SHLVL", "_"].contains(k))
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["HOME", "PATH", "TEMP", "TMP", "TMPDIR"]);
}

#[tokio::test]
async fn the_environment_of_the_app_does_not_leak_into_the_child() {
    // This test process has variables (CARGO_*) the child must not see: the spec passes PATH only.
    let d = tempfile::tempdir().unwrap();
    let s = script(d.path(), "env | grep -c CARGO || true\n");
    let sc = scratch(d.path());
    let out = run(&spec(&s, LONG), "", &sc, no_cancel()).await.unwrap();
    assert_eq!(out.stdout.trim(), "0");
}

#[tokio::test]
async fn a_failing_command_reports_its_code_and_its_masked_first_stderr_line() {
    let d = tempfile::tempdir().unwrap();
    let s = script(
        d.path(),
        "echo '' >&2\necho 'boom: login failed password=CANARY-RUN-1' >&2\necho second >&2\nexit 3\n",
    );
    let sc = scratch(d.path());
    let err = run(&spec(&s, LONG), "", &sc, no_cancel())
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("code 3"), "{text}");
    assert!(text.contains("boom: login failed"), "{text}");
    assert!(!text.contains("CANARY-RUN-1"), "{text}");
    assert!(!text.contains("second"), "{text}");
}

/// `pending`: the phrases are recalled, not read from a vendor's output.
#[tokio::test]
async fn a_rate_limit_message_is_named_as_one() {
    let d = tempfile::tempdir().unwrap();
    let s = script(
        d.path(),
        "echo 'Error 429: Too Many Requests' >&2\nexit 1\n",
    );
    let sc = scratch(d.path());
    let err = run(&spec(&s, LONG), "", &sc, no_cancel())
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "the command exited with code 1: it reported a rate or usage limit"
    );
}

fn pid_is_gone(pid: &str) -> bool {
    !std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[tokio::test]
async fn a_command_that_runs_too_long_is_stopped_and_gone() {
    let d = tempfile::tempdir().unwrap();
    let pidfile = d.path().join("pid");
    let s = script(
        d.path(),
        &format!("echo $$ > '{}'\nexec sleep 30\n", pidfile.display()),
    );
    let sc = scratch(d.path());
    let started = Instant::now();
    let err = run(&spec(&s, Duration::from_millis(400)), "", &sc, no_cancel())
        .await
        .unwrap_err();
    assert_eq!(
        err,
        RunFailure::TimedOut {
            limit: "400 ms".to_owned()
        }
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    let pid = std::fs::read_to_string(&pidfile).unwrap();
    assert!(pid_is_gone(pid.trim()), "the child was killed and reaped");
}

#[tokio::test]
async fn cancel_stops_a_running_command_promptly() {
    let d = tempfile::tempdir().unwrap();
    let flag = d.path().join("started");
    let pidfile = d.path().join("pid");
    let s = script(
        d.path(),
        &format!(
            "echo $$ > '{}'\necho up > '{}'\nexec sleep 30\n",
            pidfile.display(),
            flag.display()
        ),
    );
    let (tx, rx) = watch::channel(false);
    let sp = spec(&s, LONG);
    let sc = scratch(d.path());
    let run_dir = sc.path().to_owned();
    let task = tokio::spawn(async move {
        let r = run(&sp, "", &sc, rx).await;
        drop(sc);
        r
    });
    for _ in 0..100 {
        if flag.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(flag.exists(), "the fake command started");
    let at = Instant::now();
    tx.send(true).unwrap();
    let r = task.await.unwrap();
    assert_eq!(r, Err(RunFailure::Cancelled));
    assert!(at.elapsed() < Duration::from_secs(10));
    let pid = std::fs::read_to_string(&pidfile).unwrap();
    assert!(pid_is_gone(pid.trim()));
    assert!(
        !run_dir.exists(),
        "the run directory is removed after a cancel"
    );
}

#[tokio::test]
async fn a_cancel_before_the_start_runs_nothing() {
    let d = tempfile::tempdir().unwrap();
    let marker = d.path().join("ran");
    let s = script(d.path(), &format!("echo x > '{}'\n", marker.display()));
    let (tx, rx) = watch::channel(true);
    let sc = scratch(d.path());
    let r = run(&spec(&s, LONG), "", &sc, rx).await;
    assert_eq!(r, Err(RunFailure::Cancelled));
    assert!(!marker.exists());
    drop(tx);
}

#[tokio::test]
async fn too_much_output_is_refused_not_held() {
    let d = tempfile::tempdir().unwrap();
    let s = script(
        d.path(),
        &format!("head -c {} /dev/zero | tr '\\0' a\n", STDOUT_MAX * 4),
    );
    let sc = scratch(d.path());
    let err = run(&spec(&s, LONG), "", &sc, no_cancel())
        .await
        .unwrap_err();
    assert_eq!(err, RunFailure::TooMuchOutput { limit: STDOUT_MAX });
}

#[tokio::test]
async fn bytes_that_are_not_text_do_not_break_the_read() {
    let d = tempfile::tempdir().unwrap();
    let s = script(d.path(), "printf 'ok \\377 done'\n");
    let sc = scratch(d.path());
    let out = run(&spec(&s, LONG), "", &sc, no_cancel()).await.unwrap();
    assert_eq!(out.stdout, "ok \u{fffd} done");
}

#[tokio::test]
async fn a_command_that_never_reads_a_big_brief_does_not_hang_the_run() {
    let d = tempfile::tempdir().unwrap();
    let s = script(d.path(), "echo bye\n");
    let sc = scratch(d.path());
    let big = "x".repeat(4 * 1024 * 1024);
    let out = run(&spec(&s, LONG), &big, &sc, no_cancel()).await.unwrap();
    assert_eq!(out.stdout, "bye\n");
}

#[tokio::test]
async fn a_program_that_is_not_there_is_a_spawn_failure() {
    let d = tempfile::tempdir().unwrap();
    let sc = scratch(d.path());
    let sp = RunSpec {
        program: d.path().join("no-such-program"),
        args: vec![],
        env: vec![],
        timeout: LONG,
    };
    let err = run(&sp, "", &sc, no_cancel()).await.unwrap_err();
    assert!(matches!(err, RunFailure::Spawn { .. }), "{err:?}");
}
