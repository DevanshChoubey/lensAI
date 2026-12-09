//! The service against fake commands: `/bin/sh` scripts written by each test (run as
//! `sh <script>`), never a real AI CLI. Expected values are `derived` from the design: section 3
//! (verdict parse or NotTriaged, limits, one at a time, the text `hourly limit reached`, queued
//! newest first, worsened re-triaged once), section 4 (Explain more answers kept as the command's
//! text), section 6 (Test runs a fixed sample brief; "Triage automatically" is off by default)
//! and rule A1. Time is a manual clock; the only real waits are the child processes. Unix only.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote type names"
)]

use super::brief::triage_brief;
use super::service::{
    Ctx, DueReport, LIMIT_REACHED, TestOutcome, TriageError, TriageReport, TriageService,
    TriageStatus,
};
use super::tests_brief::issue as canary_issue;
use crate::sre::book::IssueBook;
use kubecortex_core::sre::{
    DetectorKind, Issue, IssueId, IssueState, Severity, TriageNeed, TriageResult, TriageVerdict,
};
use kubecortex_core::{Clock, SreTriageSettings, TriagePreset};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct ManualClock(Mutex<SystemTime>);

impl Clock for ManualClock {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap()
    }
}

struct World {
    dir: tempfile::TempDir,
    svc: TriageService,
    book: Mutex<IssueBook>,
    clock: ManualClock,
    settings: SreTriageSettings,
}

const REPLY: &str = "echo 'VERDICT: NEEDS_ATTENTION'\necho 'REASON: it keeps crashing'\n";

fn start() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

/// A fresh, open, untriaged issue named `name`, with the canary fields cleared of marks.
fn open_issue(name: &str) -> Issue {
    let mut i = canary_issue();
    i.id = IssueId(format!("staging-eu|owner|{name}"));
    i.title = format!("Issue {name}");
    i.triage = None;
    i.explain.clear();
    i.sent = None;
    i.severity = Severity::Medium;
    i.state = IssueState::Open;
    i
}

impl World {
    fn new(reply: &str, issues: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let env = [
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/home/someone"),
            ("KUBECONFIG", "/home/someone/.kube/config"),
            ("AWS_SECRET_ACCESS_KEY", "CANARY-SVC-ENV"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let svc = TriageService::new(env, Some("/usr/bin:/bin".into()), dir.path().to_owned());
        let mut w = Self {
            dir,
            svc,
            book: Mutex::new(IssueBook::from_parts(
                issues.iter().map(|n| open_issue(n)).collect(),
                vec![],
            )),
            clock: ManualClock(Mutex::new(start())),
            settings: SreTriageSettings::default(),
        };
        w.script(reply);
        w
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Writes the fake command: it saves its stdin and environment, logs the issue title line it
    /// was given, then runs `body`.
    fn script(&mut self, body: &str) {
        let log = self.path("log");
        let text = format!(
            "cat > '{stdin}'\nenv > '{env}'\ngrep -m1 '^| KubeCortex issue' '{stdin}' >> '{log}' || echo no-issue >> '{log}'\n{body}",
            stdin = self.path("stdin.txt").display(),
            env = self.path("env.txt").display(),
            log = log.display(),
        );
        std::fs::write(self.path("fake.sh"), text).unwrap();
        self.settings.preset = Some(TriagePreset::Custom);
        self.settings.custom_command = vec![
            "/bin/sh".to_owned(),
            self.path("fake.sh").to_string_lossy().into_owned(),
        ];
        self.settings.timeout_secs = 20;
        self.settings.runs_per_hour = 20;
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx {
            book: &self.book,
            settings: &self.settings,
            clock: &self.clock,
        }
    }

    fn id(name: &str) -> IssueId {
        IssueId(format!("staging-eu|owner|{name}"))
    }

    fn issue(&self, name: &str) -> Issue {
        self.book
            .lock()
            .unwrap()
            .get(&Self::id(name))
            .unwrap()
            .clone()
    }

    fn runs(&self) -> Vec<String> {
        std::fs::read_to_string(self.path("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn advance(&self, by: Duration) {
        *self.clock.0.lock().unwrap() += by;
    }
}

fn reason_of(i: &Issue) -> String {
    match &i.triage.as_ref().unwrap().result {
        TriageResult::NotTriaged { reason } => reason.clone(),
        TriageResult::Verdict { .. } => panic!("expected NotTriaged"),
    }
}

#[tokio::test]
async fn triage_now_keeps_the_verdict_labelled_with_the_commands_name() {
    let w = World::new(REPLY, &["a"]);
    let before = w.issue("a");
    let report = w.svc.triage_now(&w.ctx(), &World::id("a")).await.unwrap();
    let TriageReport::Done(t) = report else {
        panic!("{report:?}")
    };
    assert_eq!(
        t.result,
        TriageResult::Verdict {
            verdict: TriageVerdict::NeedsAttention,
            reason: "it keeps crashing".to_owned()
        }
    );
    assert_eq!(t.by, "Custom command");
    assert_eq!(t.basis, before.basis());
    assert_eq!(w.issue("a").triage, Some(t));
    assert_eq!(w.book.lock().unwrap().needs_attention_count(), 1);
}

#[tokio::test]
async fn the_command_gets_the_brief_on_stdin_and_nothing_from_the_app_environment() {
    let w = World::new(REPLY, &["a"]);
    w.svc.triage_now(&w.ctx(), &World::id("a")).await.unwrap();
    let stdin = std::fs::read_to_string(w.path("stdin.txt")).unwrap();
    // Wiring: what the page previews ("What the AI tool gets") is what the command read.
    assert_eq!(stdin, triage_brief(&w.issue("a")).text);
    let env = std::fs::read_to_string(w.path("env.txt")).unwrap();
    for must_not in [
        "KUBECONFIG",
        "AWS_SECRET_ACCESS_KEY",
        "CANARY-SVC-ENV",
        ".kube",
    ] {
        assert!(!env.contains(must_not), "{must_not} in child env:\n{env}");
    }
    assert!(env.contains("HOME=/home/someone"), "{env}");
    assert!(!stdin.contains("CANARY-PW-1"), "{stdin}");
}

#[tokio::test]
async fn an_answer_that_is_not_in_the_form_is_not_triaged_and_never_guessed() {
    let w = World::new(
        "echo 'I think this is quite serious, needs attention.'\n",
        &["a"],
    );
    let report = w.svc.triage_now(&w.ctx(), &World::id("a")).await.unwrap();
    let TriageReport::Done(t) = report else {
        panic!()
    };
    assert_eq!(
        t.result,
        TriageResult::NotTriaged {
            reason: "the answer has no VERDICT line".to_owned()
        }
    );
    assert_eq!(w.issue("a").verdict(), None);
}

#[tokio::test]
async fn a_failing_command_leaves_not_triaged_with_the_reason_and_the_status_says_failed() {
    let w = World::new("echo 'login required' >&2\nexit 2\n", &["a"]);
    w.svc.set_automatic(true);
    w.svc.triage_now(&w.ctx(), &World::id("a")).await.unwrap();
    assert_eq!(
        reason_of(&w.issue("a")),
        "the command exited with code 2: login required"
    );
    let status = w.svc.status(&w.ctx());
    assert_eq!(
        status.status,
        TriageStatus::Failed {
            reason: "the command exited with code 2: login required".to_owned()
        }
    );
}

#[tokio::test]
async fn a_command_that_runs_past_the_timeout_is_stopped_and_noted() {
    let mut w = World::new("exec sleep 30\n", &["a"]);
    w.settings.timeout_secs = 1;
    w.svc.triage_now(&w.ctx(), &World::id("a")).await.unwrap();
    assert_eq!(
        reason_of(&w.issue("a")),
        "the command ran longer than 1 s and was stopped"
    );
}

#[tokio::test]
async fn nothing_set_and_a_missing_program_are_errors_not_guesses() {
    let mut w = World::new(REPLY, &["a"]);
    w.settings.preset = None;
    let err = w
        .svc
        .triage_now(&w.ctx(), &World::id("a"))
        .await
        .unwrap_err();
    assert!(matches!(err, TriageError::Command(_)), "{err:?}");
    assert_eq!(w.svc.status(&w.ctx()).status, TriageStatus::NotSet);
    w.settings.preset = Some(TriagePreset::Custom);
    w.settings.custom_command = vec!["/no/such/program".to_owned()];
    let err = w
        .svc
        .triage_now(&w.ctx(), &World::id("a"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("was not found on PATH"), "{err}");
    assert!(
        w.issue("a").triage.is_none(),
        "an unrunnable command stores nothing"
    );
}

#[tokio::test]
async fn only_an_open_issue_that_exists_is_triaged() {
    let w = World::new(REPLY, &["a", "b"]);
    w.book
        .lock()
        .unwrap()
        .dismiss(&World::id("b"), None, start())
        .unwrap();
    let err = w
        .svc
        .triage_now(&w.ctx(), &World::id("b"))
        .await
        .unwrap_err();
    assert!(matches!(err, TriageError::NotOpen { .. }), "{err:?}");
    let err = w
        .svc
        .triage_now(&w.ctx(), &World::id("zzz"))
        .await
        .unwrap_err();
    assert!(matches!(err, TriageError::NotFound { .. }), "{err:?}");
    assert!(w.runs().is_empty(), "the command never ran");
}

/// Limit 1 per hour. `a` runs at t0. `c` (t0+10 s) and `d` (t0+20 s) are over the limit: each is
/// `NotTriaged { "hourly limit reached" }` and queued. One hour after `a` started, one slot is
/// free: the most recently queued, `d`, runs; `c` keeps waiting.
#[tokio::test]
async fn over_the_hourly_limit_issues_wait_and_the_newest_runs_first() {
    let mut w = World::new(REPLY, &["a", "c", "d"]);
    w.settings.runs_per_hour = 1;
    w.svc.set_automatic(true);
    w.svc.triage_now(&w.ctx(), &World::id("a")).await.unwrap();
    w.advance(Duration::from_secs(10));
    let r = w.svc.triage_now(&w.ctx(), &World::id("c")).await.unwrap();
    assert_eq!(
        r,
        TriageReport::Queued {
            next_slot: start() + Duration::from_hours(1)
        }
    );
    w.advance(Duration::from_secs(10));
    w.svc.triage_now(&w.ctx(), &World::id("d")).await.unwrap();
    assert_eq!(reason_of(&w.issue("c")), LIMIT_REACHED);
    assert_eq!(reason_of(&w.issue("d")), "hourly limit reached");
    assert_eq!(w.runs().len(), 1, "only `a` ran");
    assert_eq!(
        w.svc.status(&w.ctx()).status,
        TriageStatus::LimitReached {
            next_slot: None,
            queued: 2
        }
    );

    w.advance(Duration::from_secs(3601 - 20));
    let report = w.svc.triage_due(&w.ctx()).await.unwrap();
    assert_eq!(
        report,
        DueReport {
            ran: vec![World::id("d")],
            waiting: vec![World::id("c")],
            dropped: 0
        }
    );
    assert_eq!(
        w.runs(),
        ["| KubeCortex issue: Issue a", "| KubeCortex issue: Issue d"]
    );
    assert_eq!(w.issue("d").verdict(), Some(TriageVerdict::NeedsAttention));
    assert_eq!(
        reason_of(&w.issue("c")),
        LIMIT_REACHED,
        "c is still waiting"
    );
}

#[tokio::test]
async fn an_issue_that_already_has_a_verdict_keeps_it_while_it_waits() {
    let mut w = World::new(REPLY, &["a"]);
    w.settings.runs_per_hour = 1;
    w.svc.triage_now(&w.ctx(), &World::id("a")).await.unwrap();
    let before = w.issue("a").triage;
    let r = w.svc.triage_now(&w.ctx(), &World::id("a")).await.unwrap();
    assert!(matches!(r, TriageReport::Queued { .. }));
    assert_eq!(w.issue("a").triage, before);
}

#[tokio::test]
async fn nothing_runs_by_itself_while_triage_automatically_is_off() {
    let w = World::new(REPLY, &["a"]);
    assert!(!w.svc.automatic(), "off until the user turns it on");
    let err = w.svc.triage_due(&w.ctx()).await.unwrap_err();
    assert_eq!(err, TriageError::AutomaticOff);
    assert_eq!(w.runs().len(), 0);
    assert_eq!(w.svc.status(&w.ctx()).status, TriageStatus::Off);
    w.svc.set_automatic(true);
    assert_eq!(w.svc.status(&w.ctx()).status, TriageStatus::On);
}

/// The automatic pass runs issues never triaged, skips closed ones, and re-triages an issue once
/// when it worsens (design, "Manual triage and limits"): a second pass changes nothing.
#[tokio::test]
async fn new_and_worsened_issues_are_triaged_once_each() {
    let w = World::new(REPLY, &["a", "gone"]);
    w.svc.set_automatic(true);
    w.book
        .lock()
        .unwrap()
        .dismiss(&World::id("gone"), None, start())
        .unwrap();
    let r = w.svc.triage_due(&w.ctx()).await.unwrap();
    assert_eq!(r.ran, [World::id("a")]);
    assert_eq!(w.runs().len(), 1);
    assert_eq!(
        w.svc.triage_due(&w.ctx()).await.unwrap(),
        DueReport::default()
    );
    assert_eq!(w.runs().len(), 1, "up to date: not run again");

    // It gets worse: severity Medium to High.
    {
        let mut book = w.book.lock().unwrap();
        let mut worse = book.get(&World::id("a")).unwrap().clone();
        worse.severity = Severity::High;
        // The finding carries the same severity the issue reports.
        for f in &mut worse.findings {
            f.severity = Severity::High;
        }
        *book = IssueBook::from_parts(
            vec![worse, book.get(&World::id("gone")).unwrap().clone()],
            vec![],
        );
    }
    assert_eq!(w.issue("a").triage_need(), TriageNeed::Worsened);
    let r = w.svc.triage_due(&w.ctx()).await.unwrap();
    assert_eq!(r.ran, [World::id("a")]);
    assert_eq!(w.issue("a").triage_need(), TriageNeed::UpToDate);
    assert_eq!(
        w.svc.triage_due(&w.ctx()).await.unwrap(),
        DueReport::default()
    );
    assert_eq!(w.runs().len(), 2);
}

#[tokio::test]
async fn two_calls_at_once_run_one_after_the_other() {
    let w = World::new(
        "echo start >> \"$0.order\"\nsleep 0.3\necho end >> \"$0.order\"\nsh -c 'echo VERDICT: NOISE; echo REASON: ok'\n",
        &["a", "b"],
    );
    let (cx, ia, ib) = (w.ctx(), World::id("a"), World::id("b"));
    let (ra, rb) = tokio::join!(w.svc.triage_now(&cx, &ia), w.svc.triage_now(&cx, &ib));
    ra.unwrap();
    rb.unwrap();
    let order = std::fs::read_to_string(w.path("fake.sh.order")).unwrap();
    assert_eq!(
        order.lines().collect::<Vec<_>>(),
        ["start", "end", "start", "end"]
    );
}

async fn wait_for(p: &Path) {
    for _ in 0..200 {
        if p.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{} never appeared", p.display());
}

#[tokio::test]
async fn cancel_stops_the_run_and_a_waiting_one_and_leaves_the_issues_as_they_were() {
    let w = World::new("echo up >> \"$0.up\"\nexec sleep 30\n", &["a", "b"]);
    let up = w.path("fake.sh.up");
    let (id_a, id_b) = (World::id("a"), World::id("b"));
    let driver = async {
        wait_for(&up).await;
        // `b` is now waiting for its turn behind `a`.
        tokio::time::sleep(Duration::from_millis(150)).await;
        w.svc.cancel(Some(&id_b));
        tokio::time::sleep(Duration::from_millis(100)).await;
        w.svc.cancel(Some(&id_a));
    };
    let cx = w.ctx();
    let (ra, rb, ()) = tokio::join!(
        w.svc.triage_now(&cx, &id_a),
        w.svc.triage_now(&cx, &id_b),
        driver
    );
    assert_eq!(ra, Err(TriageError::Cancelled));
    assert_eq!(rb, Err(TriageError::Cancelled));
    assert!(w.issue("a").triage.is_none());
    assert!(w.issue("b").triage.is_none());
    assert_eq!(
        std::fs::read_to_string(&up).unwrap().lines().count(),
        1,
        "the waiting run never started"
    );
}

/// The issue changes while the command runs. It is dismissed: the verdict is still kept (it is
/// about the issue as it was). It got a second kind of finding: the basis is the snapshot's, so
/// the issue is due again.
#[tokio::test]
async fn the_result_is_written_by_id_with_the_basis_of_what_was_sent() {
    let w = World::new(
        &format!("while [ ! -f '{}' ]; do sleep 0.05; done\n{REPLY}", "GO"),
        &["a"],
    );
    let go = w.path("GO");
    std::fs::write(
        w.path("fake.sh"),
        std::fs::read_to_string(w.path("fake.sh"))
            .unwrap()
            .replace("'GO'", &format!("'{}'", go.display())),
    )
    .unwrap();
    let id = World::id("a");
    let sent_basis = w.issue("a").basis();
    let driver = async {
        wait_for(&w.path("stdin.txt")).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        {
            let mut book = w.book.lock().unwrap();
            let mut moved = book.get(&id).unwrap().clone();
            let mut extra = moved.findings[0].clone();
            extra.detector = DetectorKind::OomKill;
            moved.findings.push(extra);
            moved.state = IssueState::Dismissed {
                at: start(),
                reason: None,
            };
            *book = IssueBook::from_parts(vec![moved], vec![]);
        }
        std::fs::write(&go, "").unwrap();
    };
    let cx = w.ctx();
    let (r, ()) = tokio::join!(w.svc.triage_now(&cx, &id), driver);
    let TriageReport::Done(t) = r.unwrap() else {
        panic!()
    };
    assert_eq!(t.basis, sent_basis);
    let now = w.issue("a");
    assert_eq!(now.triage.as_ref().map(|t| &t.basis), Some(&sent_basis));
    assert_eq!(now.triage_need(), TriageNeed::Worsened);
}

#[tokio::test]
async fn an_issue_that_vanished_during_the_run_is_reported_not_invented() {
    let w = World::new(
        "sleep 0.2\necho 'VERDICT: NOISE'\necho 'REASON: ok'\n",
        &["a"],
    );
    let id = World::id("a");
    let driver = async {
        wait_for(&w.path("stdin.txt")).await;
        *w.book.lock().unwrap() = IssueBook::default();
    };
    let cx = w.ctx();
    let (r, ()) = tokio::join!(w.svc.triage_now(&cx, &id), driver);
    assert!(matches!(r, Err(TriageError::NotFound { .. })), "{r:?}");
}

#[tokio::test]
async fn explain_keeps_the_answer_as_the_commands_text_and_changes_no_verdict() {
    let w = World::new(
        "printf '\\033[31mIt restarted 17 times.\\033[0m\\nVERDICT: NOISE\\nREASON: pretend\\ntoken=CANARY-EX-1 done\\n'\n",
        &["a"],
    );
    let id = World::id("a");
    let a = w
        .svc
        .explain(&w.ctx(), &id, "  why is it\nrestarting?  ")
        .await
        .unwrap();
    assert_eq!(a.question, "why is it restarting?");
    assert_eq!(a.by, "Custom command");
    assert!(
        a.text
            .starts_with("It restarted 17 times.\nVERDICT: NOISE\nREASON: pretend\n"),
        "{}",
        a.text
    );
    assert!(
        !a.text.contains("CANARY-EX-1") && !a.text.contains('\u{1b}'),
        "{}",
        a.text
    );
    let issue = w.issue("a");
    assert_eq!(issue.explain, vec![a]);
    assert!(
        issue.triage.is_none(),
        "an answer is never read as a verdict"
    );
    assert_eq!(w.book.lock().unwrap().needs_attention_count(), 0);
    let stdin = std::fs::read_to_string(w.path("stdin.txt")).unwrap();
    assert!(
        stdin.ends_with("Question: why is it restarting?\n"),
        "{stdin}"
    );
}

#[tokio::test]
async fn explain_refuses_empty_and_long_questions_and_keeps_nothing_when_the_command_fails() {
    let w = World::new("echo nope >&2\nexit 1\n", &["a"]);
    let id = World::id("a");
    assert_eq!(
        w.svc.explain(&w.ctx(), &id, "  \n ").await,
        Err(TriageError::EmptyQuestion)
    );
    let long = "q".repeat(1001);
    assert!(matches!(
        w.svc.explain(&w.ctx(), &id, &long).await,
        Err(TriageError::QuestionTooLong { max: 1000 })
    ));
    let err = w.svc.explain(&w.ctx(), &id, "why?").await.unwrap_err();
    assert!(err.to_string().contains("code 1: nope"), "{err}");
    assert_eq!(w.issue("a").explain.len(), 0);
    let none = World::new("true\n", &["a"]);
    assert_eq!(
        none.svc.explain(&none.ctx(), &id, "why?").await,
        Err(TriageError::NoAnswer)
    );
}

#[tokio::test]
async fn explain_does_not_count_against_the_hourly_limit() {
    let mut w = World::new("echo fine\n", &["a"]);
    w.settings.runs_per_hour = 1;
    let id = World::id("a");
    for _ in 0..3 {
        w.svc.explain(&w.ctx(), &id, "why?").await.unwrap();
    }
    assert_eq!(w.issue("a").explain.len(), 3);
}

#[tokio::test]
async fn test_command_sends_a_fixed_brief_reports_what_came_back_and_touches_no_issue() {
    let mut w = World::new(
        "echo 'VERDICT: CAN_WAIT'\necho 'REASON: test reply'\n",
        &["a"],
    );
    w.settings.runs_per_hour = 1;
    for _ in 0..2 {
        let r = w.svc.test_command(&w.ctx()).await.unwrap();
        assert_eq!(r.by, "Custom command");
        assert_eq!(
            r.outcome,
            TestOutcome::Replied {
                printed: "VERDICT: CAN_WAIT\nREASON: test reply".to_owned(),
                understood: TriageResult::Verdict {
                    verdict: TriageVerdict::CanWait,
                    reason: "test reply".to_owned()
                }
            }
        );
    }
    let stdin = std::fs::read_to_string(w.path("stdin.txt")).unwrap();
    assert!(stdin.contains("holds no cluster data"), "{stdin}");
    assert!(!stdin.contains("KubeCortex issue"), "{stdin}");
    assert_eq!(w.issue("a"), open_issue("a"));
}

#[tokio::test]
async fn test_command_says_when_the_answer_cannot_be_read_and_when_the_command_fails() {
    let w = World::new("echo 'hello there'\n", &[]);
    let r = w.svc.test_command(&w.ctx()).await.unwrap();
    assert_eq!(
        r.outcome,
        TestOutcome::Replied {
            printed: "hello there".to_owned(),
            understood: TriageResult::NotTriaged {
                reason: "the answer has no VERDICT line".to_owned()
            }
        }
    );
    let failing = World::new("exit 7\n", &[]);
    let r = failing.svc.test_command(&failing.ctx()).await.unwrap();
    assert_eq!(
        r.outcome,
        TestOutcome::Failed {
            reason: "the command exited with code 7".to_owned()
        }
    );
}

#[tokio::test]
async fn the_preview_is_the_brief_without_running_anything() {
    let w = World::new(REPLY, &["a"]);
    let b = w.svc.preview(&w.ctx(), &World::id("a")).unwrap();
    assert!(b.text.contains("| KubeCortex issue: Issue a"), "{}", b.text);
    assert_eq!(w.runs().len(), 0);
    assert!(matches!(
        w.svc.preview(&w.ctx(), &World::id("zzz")),
        Err(TriageError::NotFound { .. })
    ));
}
