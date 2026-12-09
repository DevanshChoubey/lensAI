//! Triage now, Explain more and Test command, one run at a time (design sections 3, 4, 6).
//!
//! The service holds no issue state: it reads an issue out of the book (a snapshot, the lock
//! dropped before anything awaits), runs the command, and writes the result back by id. The
//! "worsened" basis stored is the snapshot's, not the issue's at write time, so an issue that got
//! worse during the run is still due again.
//!
//! What it never does: change the cluster, turn an answer into a figure, or keep a verdict it
//! could not read. Explain and Test do not count against the hourly limit; triage runs do.

use super::brief::{self, Brief, QUESTION_MAX};
use super::command::{self, CommandError, Resolved};
use super::limits::{Limiter, Queue, Slot};
use super::runner::{self, RunFailure, RunSpec, Scratch};
use super::text::strip_ansi;
use super::verdict::parse_verdict;
use crate::mcp::state::locked;
use crate::sre::book::{BookError, IssueBook};
use futures::future::pending;
use kubecortex_core::sre::{
    ExplainAnswer, Issue, IssueId, IssueState, Triage, TriageNeed, TriageResult,
};
use kubecortex_core::{Clock, SreTriageSettings};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};
use tokio::sync::watch;

/// The words stored for an issue that waits for the next hourly window (design section 3).
pub const LIMIT_REACHED: &str = "hourly limit reached";

/// The longest "Explain more" answer kept, in characters.
pub const ANSWER_MAX_CHARS: usize = 16_000;

/// Why a call did nothing, or stopped.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TriageError {
    /// The command cannot be set up.
    #[error(transparent)]
    Command(#[from] CommandError),
    /// There is no such issue.
    #[error("there is no issue {id}")]
    NotFound {
        /// The id.
        id: String,
    },
    /// Triage is for open issues.
    #[error("issue {id} is not open, so it is not triaged")]
    NotOpen {
        /// The id.
        id: String,
    },
    /// The question is empty.
    #[error("type a question first")]
    EmptyQuestion,
    /// The question is longer than the command is sent.
    #[error("the question is longer than {max} characters")]
    QuestionTooLong {
        /// The limit.
        max: usize,
    },
    /// The user cancelled.
    #[error("cancelled")]
    Cancelled,
    /// "Triage automatically" is off, so nothing ran by itself.
    #[error("triage automatically is off")]
    AutomaticOff,
    /// The command ran and printed nothing to keep.
    #[error("the command printed no answer")]
    NoAnswer,
    /// The command could not give an answer.
    #[error(transparent)]
    Run(#[from] RunFailure),
}

impl From<BookError> for TriageError {
    fn from(e: BookError) -> Self {
        match e {
            BookError::NotFound { id } | BookError::NotSent { id } => Self::NotFound { id },
            BookError::NotOpen { id } => Self::NotOpen { id },
        }
    }
}

/// What Triage now came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriageReport {
    /// The command ran: a verdict, or why there is none (it is stored on the issue either way).
    Done(Triage),
    /// The hourly limit is reached: the issue waits for the window at `next_slot`.
    Queued {
        /// When the window has room again.
        next_slot: SystemTime,
    },
}

/// What a pass over the queue and the due issues did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DueReport {
    /// Issues the command ran on.
    pub ran: Vec<IssueId>,
    /// Issues left waiting for the next window.
    pub waiting: Vec<IssueId>,
    /// Queued issues that no longer exist or are no longer open.
    pub dropped: usize,
}

/// What "Test" got back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestOutcome {
    /// The command exited cleanly. `printed` is what it said (masked, cut); `understood` is how
    /// the verdict parser reads it, so the user sees whether triage would work.
    Replied {
        /// What came back.
        printed: String,
        /// How it parses.
        understood: TriageResult,
    },
    /// It did not run to the end.
    Failed {
        /// Why, in a line.
        reason: String,
    },
}

/// The result of "Test" with the command's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestReport {
    /// The command's name.
    pub by: String,
    /// What came back.
    pub outcome: TestOutcome,
}

/// Whether the agent can triage now, for the compact line on the issues list (mock states
/// `on|off|notset|limit|failed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriageStatus {
    /// No command chosen.
    NotSet,
    /// A command is chosen and "triage automatically" is off.
    Off,
    /// The last run failed.
    Failed {
        /// Why.
        reason: String,
    },
    /// The hourly limit is reached and issues wait.
    LimitReached {
        /// When the window has room, when known.
        next_slot: Option<SystemTime>,
        /// How many issues wait.
        queued: usize,
    },
    /// Triage runs by itself.
    On,
}

/// The status and what the status line says beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusReport {
    /// The state.
    pub status: TriageStatus,
    /// The chosen command's name, when one is chosen.
    pub command: Option<String>,
    /// When the last successful run ended and by which command.
    pub last_triage: Option<(SystemTime, String)>,
    /// How many issues wait for a window.
    pub queued: usize,
}

struct Job {
    issue: Option<IssueId>,
    cancel: watch::Sender<bool>,
}

#[derive(Default)]
struct Inner {
    limiter: Limiter,
    queue: Queue,
    jobs: BTreeMap<u64, Job>,
    next_job: u64,
    scratch_seq: u64,
    last: Option<(SystemTime, String)>,
    last_failure: Option<String>,
}

/// What a call needs from its owner: the book, the settings, the clock.
pub struct Ctx<'a> {
    /// The issues.
    pub book: &'a Mutex<IssueBook>,
    /// The triage command's settings as of this call.
    pub settings: &'a SreTriageSettings,
    /// The time.
    pub clock: &'a dyn Clock,
}

/// Registered while a call is waiting or running, so it can be cancelled; gone when dropped.
struct JobGuard<'a> {
    service: &'a TriageService,
    id: u64,
    rx: watch::Receiver<bool>,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        locked(&self.service.inner).jobs.remove(&self.id);
    }
}

enum Attempt {
    Ran(Triage),
    Limited { next_slot: SystemTime },
}

/// Runs the command, one at a time.
pub struct TriageService {
    inner: Mutex<Inner>,
    gate: tokio::sync::Mutex<()>,
    automatic: AtomicBool,
    env: Vec<(String, String)>,
    path: Option<OsString>,
    scratch_base: PathBuf,
}

impl std::fmt::Debug for TriageService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TriageService").finish_non_exhaustive()
    }
}

fn snapshot(book: &Mutex<IssueBook>, id: &IssueId) -> Result<Issue, TriageError> {
    locked(book)
        .get(id)
        .cloned()
        .ok_or_else(|| TriageError::NotFound {
            id: id.as_str().to_owned(),
        })
}

impl TriageService {
    /// A service that passes `env` (filtered by the allowlist), looks programs up on `path`, and
    /// makes run directories under `scratch_base`.
    pub fn new(env: Vec<(String, String)>, path: Option<OsString>, scratch_base: PathBuf) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            gate: tokio::sync::Mutex::new(()),
            automatic: AtomicBool::new(false),
            env,
            path,
            scratch_base,
        }
    }

    /// A service for this process: its environment, its `PATH`, the system temporary directory.
    pub fn from_process() -> Self {
        let env = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .collect();
        Self::new(env, std::env::var_os("PATH"), std::env::temp_dir())
    }

    /// The `PATH` programs are looked up on.
    pub fn path(&self) -> Option<&std::ffi::OsStr> {
        self.path.as_deref()
    }

    /// Sets the standing choice "Triage automatically" (design section 6; off until the user
    /// turns it on, rule D6).
    pub fn set_automatic(&self, on: bool) {
        self.automatic.store(on, Ordering::SeqCst);
    }

    /// Whether "Triage automatically" is on.
    pub fn automatic(&self) -> bool {
        self.automatic.load(Ordering::SeqCst)
    }

    fn register(&self, issue: Option<IssueId>) -> JobGuard<'_> {
        let (tx, rx) = watch::channel(false);
        let mut inner = locked(&self.inner);
        inner.next_job = inner.next_job.saturating_add(1);
        let id = inner.next_job;
        inner.jobs.insert(id, Job { issue, cancel: tx });
        JobGuard {
            service: self,
            id,
            rx,
        }
    }

    /// Cancels the runs and waits for `issue`; `None` cancels every one. The run's child is
    /// killed; the issue is left as it was.
    pub fn cancel(&self, issue: Option<&IssueId>) {
        for job in locked(&self.inner).jobs.values() {
            if issue.is_none() || job.issue.as_ref() == issue {
                let _sent = job.cancel.send(true);
            }
        }
    }

    fn busy(&self, id: &IssueId) -> bool {
        locked(&self.inner)
            .jobs
            .values()
            .any(|j| j.issue.as_ref() == Some(id))
    }

    async fn gate<'a>(
        &'a self,
        rx: &mut watch::Receiver<bool>,
    ) -> Result<tokio::sync::MutexGuard<'a, ()>, TriageError> {
        if *rx.borrow() {
            return Err(TriageError::Cancelled);
        }
        let cancelled = async {
            if rx.wait_for(|c| *c).await.is_err() {
                pending::<()>().await;
            }
        };
        tokio::select! {
            guard = self.gate.lock() => Ok(guard),
            () = cancelled => Err(TriageError::Cancelled),
        }
    }

    fn run_spec(
        &self,
        cmd: &Resolved,
        settings: &SreTriageSettings,
    ) -> Result<RunSpec, TriageError> {
        let program = command::find_program(&cmd.program, self.path.as_deref())?;
        Ok(RunSpec {
            program,
            args: cmd.args.clone(),
            env: command::build_env(&self.env, &cmd.extra_env),
            timeout: Duration::from_secs(u64::from(settings.timeout_secs)),
        })
    }

    async fn run_contained(
        &self,
        spec: &RunSpec,
        brief: &Brief,
        rx: watch::Receiver<bool>,
    ) -> Result<runner::RunOutput, RunFailure> {
        let seq = {
            let mut inner = locked(&self.inner);
            inner.scratch_seq = inner.scratch_seq.saturating_add(1);
            inner.scratch_seq
        };
        let scratch =
            Scratch::create(&self.scratch_base, seq).map_err(|e| RunFailure::Scratch {
                kind: e.kind().to_string(),
            })?;
        runner::run(spec, &brief.text, &scratch, rx).await
    }

    fn note(&self, at: SystemTime, by: &str, outcome: Result<(), &str>) {
        let mut inner = locked(&self.inner);
        match outcome {
            Ok(()) => {
                inner.last = Some((at, by.to_owned()));
                inner.last_failure = None;
            }
            Err(reason) => inner.last_failure = Some(reason.to_owned()),
        }
    }

    /// Why triage is or is not running, for the status line.
    pub fn status(&self, ctx: &Ctx<'_>) -> StatusReport {
        let now = ctx.clock.now();
        let command = command::resolve(ctx.settings).ok().map(|c| c.name);
        let inner = locked(&self.inner);
        let queued = inner.queue.len();
        let full = inner.limiter.is_full(now, ctx.settings.runs_per_hour);
        let status = if ctx.settings.preset.is_none() {
            TriageStatus::NotSet
        } else if !self.automatic() {
            TriageStatus::Off
        } else if let Some(reason) = &inner.last_failure {
            TriageStatus::Failed {
                reason: reason.clone(),
            }
        } else if full && queued > 0 {
            TriageStatus::LimitReached {
                next_slot: None,
                queued,
            }
        } else {
            TriageStatus::On
        };
        StatusReport {
            status,
            command,
            last_triage: inner.last.clone(),
            queued,
        }
    }

    /// The brief an issue's triage would send, as the issue page shows it ("What the AI tool
    /// gets").
    ///
    /// # Errors
    ///
    /// [`TriageError::NotFound`].
    pub fn preview(&self, ctx: &Ctx<'_>, id: &IssueId) -> Result<Brief, TriageError> {
        Ok(brief::triage_brief(&snapshot(ctx.book, id)?))
    }

    fn mark_limited(&self, ctx: &Ctx<'_>, issue: &Issue, by: &str, queued_at: SystemTime) {
        let mut book = locked(ctx.book);
        if let Some(live) = book.get(&issue.id)
            && live
                .triage
                .as_ref()
                .is_none_or(|t| matches!(t.result, TriageResult::NotTriaged { .. }))
        {
            let triage = Triage {
                result: TriageResult::NotTriaged {
                    reason: LIMIT_REACHED.to_owned(),
                },
                by: by.to_owned(),
                at: ctx.clock.now(),
                basis: issue.basis(),
            };
            let _found = book.set_triage(&issue.id, triage);
        }
        drop(book);
        locked(&self.inner).queue.push(issue.id.clone(), queued_at);
    }

    async fn attempt(
        &self,
        ctx: &Ctx<'_>,
        cmd: &Resolved,
        id: &IssueId,
        queued_at: Option<SystemTime>,
    ) -> Result<Attempt, TriageError> {
        let mut job = self.register(Some(id.clone()));
        let issue = snapshot(ctx.book, id)?;
        if issue.state != IssueState::Open {
            return Err(TriageError::NotOpen {
                id: id.as_str().to_owned(),
            });
        }
        let spec = self.run_spec(cmd, ctx.settings)?;
        let brief = brief::triage_brief(&issue);
        let _gate = self.gate(&mut job.rx).await?;
        let now = ctx.clock.now();
        let slot = locked(&self.inner)
            .limiter
            .try_start(now, ctx.settings.runs_per_hour);
        if let Slot::Full { next_at } = slot {
            self.mark_limited(ctx, &issue, &cmd.name, queued_at.unwrap_or(now));
            return Ok(Attempt::Limited { next_slot: next_at });
        }
        let ran = self.run_contained(&spec, &brief, job.rx.clone()).await;
        let result = match ran {
            Ok(out) => parse_verdict(&out.stdout),
            Err(RunFailure::Cancelled) => return Err(TriageError::Cancelled),
            Err(failure) => TriageResult::NotTriaged {
                reason: failure.to_string(),
            },
        };
        let at = ctx.clock.now();
        match &result {
            TriageResult::Verdict { .. } => self.note(at, &cmd.name, Ok(())),
            TriageResult::NotTriaged { reason } => self.note(at, &cmd.name, Err(reason)),
        }
        let triage = Triage {
            result,
            by: cmd.name.clone(),
            at,
            basis: issue.basis(),
        };
        locked(ctx.book).set_triage(id, triage.clone())?;
        locked(&self.inner).queue.remove(id);
        Ok(Attempt::Ran(triage))
    }

    /// Triage now: runs the command on one open issue, whatever "Triage automatically" says.
    /// Counts against the hourly limit; over it, the issue is queued.
    ///
    /// # Errors
    ///
    /// [`TriageError`]: no command, issue missing or not open, cancelled.
    pub async fn triage_now(
        &self,
        ctx: &Ctx<'_>,
        id: &IssueId,
    ) -> Result<TriageReport, TriageError> {
        let cmd = self.command(ctx)?;
        match self.attempt(ctx, &cmd, id, None).await? {
            Attempt::Ran(t) => Ok(TriageReport::Done(t)),
            Attempt::Limited { next_slot } => Ok(TriageReport::Queued { next_slot }),
        }
    }

    fn command(&self, ctx: &Ctx<'_>) -> Result<Resolved, TriageError> {
        command::resolve(ctx.settings).map_err(|e| {
            self.note(ctx.clock.now(), "", Err(&e.to_string()));
            TriageError::from(e)
        })
    }

    /// The automatic pass: first the issues queued for a window (newest first), then the open
    /// issues never triaged or worse since the last attempt. Stops at the hourly limit and leaves
    /// the rest queued.
    ///
    /// # Errors
    ///
    /// [`TriageError::AutomaticOff`] when "Triage automatically" is off (nothing runs, rule D6),
    /// or the command-level errors of [`Self::triage_now`].
    pub async fn triage_due(&self, ctx: &Ctx<'_>) -> Result<DueReport, TriageError> {
        if !self.automatic() {
            return Err(TriageError::AutomaticOff);
        }
        let cmd = self.command(ctx)?;
        let mut report = DueReport::default();
        let mut limited = false;
        // Take the whole queue first: a refused issue goes back in, and must not be popped again.
        let mut waiting = Vec::new();
        loop {
            let next = locked(&self.inner).queue.pop_newest();
            let Some(entry) = next else { break };
            waiting.push(entry);
        }
        for (id, at) in waiting {
            if limited {
                locked(&self.inner).queue.push(id.clone(), at);
                report.waiting.push(id);
                continue;
            }
            match self.attempt(ctx, &cmd, &id, Some(at)).await {
                Ok(Attempt::Ran(_)) => report.ran.push(id),
                Ok(Attempt::Limited { .. }) => {
                    limited = true;
                    report.waiting.push(id);
                }
                Err(TriageError::NotFound { .. } | TriageError::NotOpen { .. }) => {
                    report.dropped += 1;
                }
                Err(e) => return Err(e),
            }
        }
        for id in self.due(ctx) {
            if limited {
                let issue = snapshot(ctx.book, &id)?;
                self.mark_limited(ctx, &issue, &cmd.name, ctx.clock.now());
                report.waiting.push(id);
                continue;
            }
            match self.attempt(ctx, &cmd, &id, None).await {
                Ok(Attempt::Ran(_)) => report.ran.push(id),
                Ok(Attempt::Limited { .. }) => {
                    limited = true;
                    report.waiting.push(id);
                }
                Err(TriageError::NotFound { .. } | TriageError::NotOpen { .. }) => {
                    report.dropped += 1;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(report)
    }

    /// The ids due for triage by themselves, worst severity first, then oldest, then id.
    fn due(&self, ctx: &Ctx<'_>) -> Vec<IssueId> {
        let mut due: Vec<(kubecortex_core::sre::Severity, SystemTime, IssueId)> = locked(ctx.book)
            .issues()
            .into_iter()
            .filter(|i| i.state == IssueState::Open)
            .filter(|i| match i.triage_need() {
                TriageNeed::Never | TriageNeed::Worsened => true,
                TriageNeed::UpToDate => false,
            })
            .map(|i| (i.severity, i.first_seen, i.id.clone()))
            .collect();
        due.retain(|(_, _, id)| !locked(&self.inner).queue.contains(id) && !self.busy(id));
        due.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        due.into_iter().map(|(_, _, id)| id).collect()
    }

    /// Explain more: the triage command, run on the issue's brief and the user's question, tools
    /// off. The answer is kept on the issue as the command's words and returned.
    ///
    /// # Errors
    ///
    /// [`TriageError`]: empty or long question, no command, issue missing, the run failed,
    /// cancelled, or it printed nothing.
    pub async fn explain(
        &self,
        ctx: &Ctx<'_>,
        id: &IssueId,
        question: &str,
    ) -> Result<ExplainAnswer, TriageError> {
        let question = question.trim();
        if question.is_empty() {
            return Err(TriageError::EmptyQuestion);
        }
        if question.chars().count() > QUESTION_MAX {
            return Err(TriageError::QuestionTooLong { max: QUESTION_MAX });
        }
        let cmd = self.command(ctx)?;
        let mut job = self.register(Some(id.clone()));
        let issue = snapshot(ctx.book, id)?;
        let spec = self.run_spec(&cmd, ctx.settings)?;
        let brief = brief::explain_brief(&issue, question);
        let _gate = self.gate(&mut job.rx).await?;
        let out = match self.run_contained(&spec, &brief, job.rx.clone()).await {
            Ok(out) => out,
            Err(RunFailure::Cancelled) => return Err(TriageError::Cancelled),
            Err(failure) => {
                self.note(ctx.clock.now(), &cmd.name, Err(&failure.to_string()));
                return Err(failure.into());
            }
        };
        let text = kept_text(&out.stdout, ANSWER_MAX_CHARS).ok_or(TriageError::NoAnswer)?;
        let at = ctx.clock.now();
        self.note(at, &cmd.name, Ok(()));
        let answer = ExplainAnswer {
            question: question.split_whitespace().collect::<Vec<_>>().join(" "),
            text,
            by: cmd.name,
            at,
        };
        locked(ctx.book).add_explain(id, answer.clone())?;
        Ok(answer)
    }

    /// Test command: runs the command once on a fixed harmless brief and reports what came back.
    /// Changes no issue and does not count against the hourly limit.
    ///
    /// # Errors
    ///
    /// [`TriageError::Command`] when no command is set up, [`TriageError::Cancelled`].
    pub async fn test_command(&self, ctx: &Ctx<'_>) -> Result<TestReport, TriageError> {
        let cmd = self.command(ctx)?;
        let mut job = self.register(None);
        let spec = self.run_spec(&cmd, ctx.settings)?;
        let brief = brief::test_brief();
        let _gate = self.gate(&mut job.rx).await?;
        let outcome = match self.run_contained(&spec, &brief, job.rx.clone()).await {
            Ok(out) => {
                self.note(ctx.clock.now(), &cmd.name, Ok(()));
                TestOutcome::Replied {
                    printed: kept_text(&out.stdout, 600).unwrap_or_default(),
                    understood: parse_verdict(&out.stdout),
                }
            }
            Err(RunFailure::Cancelled) => return Err(TriageError::Cancelled),
            Err(failure) => {
                let reason = failure.to_string();
                self.note(ctx.clock.now(), &cmd.name, Err(&reason));
                TestOutcome::Failed { reason }
            }
        };
        Ok(TestReport {
            by: cmd.name,
            outcome,
        })
    }
}

/// What a command printed, as text to keep: escapes stripped, masked (a line that looks like a
/// credential is withheld), cut to `max` characters. `None` when nothing is left.
fn kept_text(printed: &str, max: usize) -> Option<String> {
    let clean = strip_ansi(printed);
    let lines: Vec<String> = clean.trim().lines().map(str::to_owned).collect();
    if lines.is_empty() {
        return None;
    }
    let (text, _withheld) = crate::sre::handoff::finish(&lines);
    let cut: String = text.chars().take(max).collect();
    (!cut.trim().is_empty()).then_some(cut)
}
