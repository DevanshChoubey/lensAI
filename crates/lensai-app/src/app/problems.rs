//! The problems list and the sidebar's badge, kept apart so `app.rs` stays under its size limit.

use super::Running;
use lensai_api::ProblemSources;
use lensai_core::{Freshness, Problem, QueryResult, ResultScope};
use std::time::SystemTime;

/// The problems and what they were worked out from.
pub(super) type ProblemsCache = ((u64, u64), Option<QueryResult<Vec<Problem>>>);

impl Running {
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
            self.problems = Some((key, result));
        }
        let count = self
            .problems
            .as_ref()
            .and_then(|(_, result)| result.as_ref())
            .and_then(|result| match result {
                QueryResult::Value(snapshot)
                    if snapshot.scope == ResultScope::Complete
                        && snapshot.freshness == Freshness::Live =>
                {
                    Some(snapshot.value.len())
                }
                QueryResult::Value(_) | QueryResult::Unsupported { .. } | QueryResult::Error(_) => {
                    None
                }
            });
        self.shell.set_problem_count(count);
        // A context is open and the engine has not answered yet: the badge is a shimmer pill.
        let answered = self
            .problems
            .as_ref()
            .is_some_and(|(_, result)| result.is_some());
        self.shell.set_problems_reading(!answered);
    }
}
