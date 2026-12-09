//! The masked read tools shared by the MCP server and the AI CLI starter prompt: the closed set
//! of reads, the code that runs them through the same queries a screen uses (rule C5), and the
//! masking that keeps credentials and Secret values out of every result (rules D6, D7).

mod live;
mod log;
mod mask;
mod reads_rows;
mod tools;
mod view;

#[cfg(test)]
mod tests_mask;
#[cfg(test)]
mod tests_metrics_fence;
#[cfg(test)]
mod tests_reads;

pub(crate) use live::{LiveReads, ReadDeps, failure};
pub use log::ReadLog;
#[cfg(any(unix, test))]
pub(crate) use mask::MASK;
pub(crate) use mask::mask_lines;
// Used only by the MCP session's reads, which run over the Unix socket (and in tests).
#[cfg(any(unix, test))]
pub(crate) use live::{UNSUPPORTED, first_result};
#[cfg(any(unix, test))]
pub(crate) use reads_rows::free_text;
#[cfg(test)]
pub(crate) use tools::propose_def;
pub use tools::{PROPOSE_TOOL, ReadArgs, ReadTool};
pub(crate) use tools::{ProposalDraft, all_defs};
pub use view::{KeyNames, LogView, ReadResult, render};

use crate::backend::BoxFuture;
use kubecortex_core::{ContextId, Freshness, ResultScope, SourceTarget};

/// One read's result with what the citation needs.
pub(crate) struct ReadOutput {
    pub result: ReadResult,
    pub target: SourceTarget,
    pub label: String,
    pub freshness: Freshness,
    pub scope: ResultScope,
    /// For a Helm release: the revision it was at, so a rollback can be bound to it.
    pub revision: Option<i64>,
}

/// Runs a read through the code a screen uses (rule C5). The real source is `reads::LiveReads`.
pub(crate) trait ReadSource: Send + Sync {
    /// Gives the source what it reads through. Called once by `Api::with_assistant`; sources that
    /// do not read the backend (the fixture's) ignore it.
    fn bind(&self, _deps: ReadDeps) {}

    fn read(
        &self,
        tool: ReadTool,
        args: ReadArgs,
        context: ContextId,
    ) -> BoxFuture<Result<ReadOutput, String>>;
}
