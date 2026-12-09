//! The SRE agent's triage on `Api` (Wave 33): the calls the Wave 34 screens make. Each runs on the
//! background runtime and answers through a ticket (rule D1). The command comes from
//! `settings.toml` at call time; nothing here changes a cluster.

use super::{Api, Ticket};
use crate::sre::TriageError;
use crate::sre::triage::brief::Brief;
use crate::sre::triage::command::offered_presets;
use crate::sre::triage::service::{Ctx, DueReport, StatusReport, TestReport, TriageReport};
use kubecortex_core::TriagePreset;
use kubecortex_core::sre::{ExplainAnswer, IssueId};
use std::sync::Arc;

impl Api {
    /// Runs `job` on the background runtime. With `save`, the agent's files are written after
    /// it finishes, whatever it came to (a verdict, a kept answer, a "not triaged" reason).
    fn triage_ctx<R: Send + 'static>(
        &self,
        name: &'static str,
        save: bool,
        job: impl for<'a> FnOnce(
            Arc<crate::sre::TriageService>,
            Ctx<'a>,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = R> + Send + 'a>>
        + Send
        + 'static,
    ) -> Ticket<R> {
        let svc = Arc::clone(&self.sre_triage);
        let core = Arc::clone(&self.mcp.core);
        let settings = self.settings_store().settings().sre_triage;
        let clock = Arc::clone(&self.clock);
        let saver = save.then(|| self.sre_saver());
        self.spawn_ticket(tracing::info_span!("sre_triage", call = name), async move {
            let ctx = Ctx {
                book: &core.issues,
                settings: &settings,
                clock: clock.as_ref(),
            };
            let out = job(svc, ctx).await;
            if let Some(saver) = saver {
                saver.save();
            }
            out
        })
    }

    /// Triage now: the command runs on one open issue and the verdict is kept on it. Counts
    /// against the hourly limit; over it the issue is queued.
    pub fn sre_triage_now(&self, id: &IssueId) -> Ticket<Result<TriageReport, TriageError>> {
        let id = id.clone();
        self.triage_ctx("now", true, move |svc, ctx| {
            Box::pin(async move { svc.triage_now(&ctx, &id).await })
        })
    }

    /// The automatic pass (queued issues, then new and worsened ones). Answers
    /// `TriageError::AutomaticOff` while "Triage automatically" is off.
    pub fn sre_triage_due(&self) -> Ticket<Result<DueReport, TriageError>> {
        self.triage_ctx("due", true, |svc, ctx| {
            Box::pin(async move { svc.triage_due(&ctx).await })
        })
    }

    /// Explain more: the command answers `question` about the issue; the answer is kept on it.
    pub fn sre_explain(
        &self,
        id: &IssueId,
        question: &str,
    ) -> Ticket<Result<ExplainAnswer, TriageError>> {
        let (id, question) = (id.clone(), question.to_owned());
        self.triage_ctx("explain", true, move |svc, ctx| {
            Box::pin(async move { svc.explain(&ctx, &id, &question).await })
        })
    }

    /// Test command: one run on a fixed harmless brief, and what came back.
    pub fn sre_test_triage_command(&self) -> Ticket<Result<TestReport, TriageError>> {
        self.triage_ctx("test", false, |svc, ctx| {
            Box::pin(async move { svc.test_command(&ctx).await })
        })
    }

    /// Cancels the triage and explain runs for `id`, or every one for `None`.
    pub fn sre_cancel_triage(&self, id: Option<&IssueId>) {
        self.sre_triage.cancel(id);
    }

    /// The standing choice "Triage automatically" (off until the user turns it on, rule D6).
    pub fn sre_set_triage_automatic(&self, on: bool) {
        self.sre_triage.set_automatic(on);
    }

    /// Why triage is or is not running, for the issues list's compact line.
    pub fn sre_triage_status(&self) -> StatusReport {
        let settings = self.settings_store().settings().sre_triage;
        let ctx = Ctx {
            book: &self.mcp.core.issues,
            settings: &settings,
            clock: self.clock.as_ref(),
        };
        self.sre_triage.status(&ctx)
    }

    /// The presets to offer: those whose program is on `PATH`, then Custom (always).
    pub fn sre_triage_presets(&self) -> Vec<TriagePreset> {
        offered_presets(self.sre_triage.path())
    }

    /// The masked brief triage would send for the issue ("What the AI tool gets").
    ///
    /// # Errors
    ///
    /// [`TriageError::NotFound`].
    pub fn sre_triage_brief(&self, id: &IssueId) -> Result<Brief, TriageError> {
        let settings = self.settings_store().settings().sre_triage;
        let ctx = Ctx {
            book: &self.mcp.core.issues,
            settings: &settings,
            clock: self.clock.as_ref(),
        };
        self.sre_triage.preview(&ctx, id)
    }
}
