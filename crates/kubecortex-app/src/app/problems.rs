//! The problems list and the sidebar's badge, kept apart so `app.rs` stays under its size limit.

use super::Running;
use kubecortex_api::sre::ProblemsView;
use kubecortex_api::{ProblemReads, ProblemSources, Ticket, TicketPoll};
use kubecortex_core::{
    ContextId, Freshness, NamespaceScope, Problem, QueryResult, ReadScope, ResultScope,
};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// How often the one-shot reads behind the detectors are made again.
const READ_EVERY: Duration = Duration::from_secs(30);

/// How often the History recorder reads the objects again.
const RECORD_EVERY: Duration = Duration::from_secs(15);

/// The view and the inputs it was worked out from (watch generation, time step, reads).
pub(super) type ViewCache = ((u64, u64, u64), Option<QueryResult<ProblemsView>>);

/// The Problems screen's grouped content (Wave 37): the one-shot reads, when they were made, and
/// the view worked out from them and the watches.
#[derive(Default)]
pub(super) struct ViewState {
    context: Option<ContextId>,
    ticket: Option<Ticket<ProblemReads>>,
    /// The History recorder's read in flight, and when the last one was asked.
    record: Option<Ticket<()>>,
    recorded_at: Option<SystemTime>,
    read: Option<(ProblemReads, SystemTime)>,
    /// Bumped when a read arrives, so the view is worked out again.
    generation: u64,
    pub(super) view: Option<ViewCache>,
}

/// The problems and what they were worked out from.
pub(super) type ProblemsCache = ((u64, u64), Option<QueryResult<Vec<Problem>>>);

impl Running {
    /// The problems kept from before a refresh and when they were read, while the engine has no
    /// new answer; forgotten as soon as it has one.
    pub(super) fn kept_problems(&mut self) -> Option<(Arc<QueryResult<Vec<Problem>>>, SystemTime)> {
        let answered = self
            .problems
            .as_ref()
            .is_some_and(|(_, result)| result.is_some());
        if answered {
            self.rereading.problems.clear();
            return None;
        }
        self.rereading.problems.kept()
    }

    /// Works out the problems again when a watch changed or time moved on, and gives the
    /// sidebar its badge: the engine's count when it has a complete, live answer, nothing
    /// otherwise (rules A1, A2, C5).
    pub(super) fn refresh_problems(&mut self) {
        let Some(context) = self.current.clone() else {
            self.problems = None;
            self.shell.set_problem_count(None);
            self.shell.set_problems_reading(false);
            return;
        };
        let sources = ProblemSources {
            pods: self.pods.as_ref().map(|w| (w, &self.scope)),
            deployments: self.deployments.as_ref().map(|w| (w, &self.scope)),
            nodes: self.nodes.as_ref(),
            events: self.events.as_ref(),
        };
        let seconds = self
            .clock
            .now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() / 5);
        let key = (sources.generation(), seconds);
        if self.problems.as_ref().map(|(k, _)| *k) != Some(key) {
            let result = self.api.problems(&context, &sources);
            // A refresh restarts the watches the engine works from, so for a moment it has no
            // answer: the problems it gave last stay on screen until it does (Wave 18).
            let previous = self.problems.take();
            if result.is_none()
                && let Some((_, Some(old))) = previous
            {
                let now = self.clock.now();
                self.rereading.problems.hold(Some(Arc::new(old)), now);
            }
            self.problems = Some((key, result));
        }
        self.step_view(&context, &sources_key(self.problems.as_ref()));
        let grouped = self
            .problem_view
            .view
            .as_ref()
            .and_then(|(_, v)| v.as_ref())
            .and_then(|result| match result {
                QueryResult::Value(snapshot)
                    if snapshot.scope == ResultScope::Complete
                        && snapshot.freshness == Freshness::Live =>
                {
                    Some(snapshot.value.count())
                }
                QueryResult::Value(_) | QueryResult::Unsupported { .. } | QueryResult::Error(_) => {
                    None
                }
            });
        let count = grouped.or_else(|| {
            self.problems
                .as_ref()
                .and_then(|(_, result)| result.as_ref())
                .and_then(|result| match result {
                    QueryResult::Value(snapshot)
                        if snapshot.scope == ResultScope::Complete
                            && snapshot.freshness == Freshness::Live =>
                    {
                        Some(snapshot.value.len())
                    }
                    QueryResult::Value(_)
                    | QueryResult::Unsupported { .. }
                    | QueryResult::Error(_) => None,
                })
        });
        self.shell.set_problem_count(count);
        // A context is open and the engine has not answered yet: the badge is a shimmer pill.
        let answered = self
            .problems
            .as_ref()
            .is_some_and(|(_, result)| result.is_some());
        self.shell.set_problems_reading(!answered);
    }

    /// Reads what the detectors need beyond the watches (every 30 s, and when the context
    /// changes) and works the grouped view out again when something it depends on changed.
    fn step_view(&mut self, context: &ContextId, key: &(u64, u64)) {
        let now = self.clock.now();
        let state = &mut self.problem_view;
        if state.context.as_ref() != Some(context) {
            *state = ViewState {
                context: Some(context.clone()),
                ..ViewState::default()
            };
        }
        if let Some(ticket) = &mut state.ticket {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(reads) => {
                    state.ticket = None;
                    state.read = Some((reads, now));
                    state.generation += 1;
                }
                TicketPoll::Lost => state.ticket = None,
            }
        }
        if let Some(ticket) = &mut state.record
            && !matches!(ticket.poll(), TicketPoll::Pending)
        {
            state.record = None;
        }
        let record_due = state
            .recorded_at
            .is_none_or(|at| now.duration_since(at).is_ok_and(|d| d >= RECORD_EVERY));
        if state.record.is_none() && record_due {
            state.recorded_at = Some(now);
            state.record = Some(self.api.record_changes(
                context,
                &match &self.scope {
                    NamespaceScope::One(ns) => ReadScope::One(ns.clone()),
                    NamespaceScope::All | NamespaceScope::Several(_) => ReadScope::All,
                },
            ));
        }
        let due = state
            .read
            .as_ref()
            .is_none_or(|(_, at)| now.duration_since(*at).is_ok_and(|d| d >= READ_EVERY));
        if state.ticket.is_none() && due {
            state.ticket = Some(self.api.problem_reads(
                context,
                // Several namespaces are read as the whole cluster: the reads are one-shot lists
                // and a row about another namespace is never counted (the watches stay scoped).
                &match &self.scope {
                    NamespaceScope::One(ns) => ReadScope::One(ns.clone()),
                    NamespaceScope::All | NamespaceScope::Several(_) => ReadScope::All,
                },
            ));
        }
        let want = (key.0, key.1, state.generation);
        if state.view.as_ref().map(|(k, _)| *k) == Some(want) {
            return;
        }
        let Some((reads, _)) = &state.read else {
            return;
        };
        let sources = ProblemSources {
            pods: self.pods.as_ref().map(|w| (w, &self.scope)),
            deployments: self.deployments.as_ref().map(|w| (w, &self.scope)),
            nodes: self.nodes.as_ref(),
            events: self.events.as_ref(),
        };
        let view = self.api.problems_view(context, &sources, reads);
        self.problem_view.view = Some((want, view));
    }
}

fn sources_key(problems: Option<&ProblemsCache>) -> (u64, u64) {
    problems.map_or((0, 0), |(k, _)| *k)
}
