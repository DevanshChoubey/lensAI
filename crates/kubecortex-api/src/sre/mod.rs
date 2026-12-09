//! The SRE agent's engine (Wave 32, design `docs/plans/2026-12-09-sre-agent-design.md`): detect,
//! group, remember. Headless and pure where it can be: detectors are functions over an
//! [`Inputs`] snapshot and an injected time (rules A7, C6); nothing here calls a model, a cluster
//! or the clock. The agent never changes the cluster (rule A10).
//!
//! - [`detect`]: 24 detectors, each a value, `Unsupported { reason }` or "not checked" rows.
//! - [`group`]: findings to issues by shared cause (node, missing reference, failing dependency,
//!   owner).
//! - [`changes`]: "What changed before" selection.
//! - [`book`]: the issue store's lifecycle, pure and deterministic.
//! - [`persist`]: the files, and what to resume at launch.
//! - [`handoff`]: the masked text an AI tool gets for an issue (the MCP outbox's content).

pub mod book;
pub mod changes;
pub mod detect;
pub mod group;
pub mod handoff;
pub mod inputs;
pub mod persist;
#[cfg(test)]
mod tests_book;
#[cfg(test)]
mod tests_group;
#[cfg(test)]
mod tests_handoff;
pub mod thresholds;
pub mod triage;
pub mod view;

pub use book::{BookError, IssueBook, Run, RunReport};
pub use detect::{Coverage, Detection, Outcome, detect_all};
pub use group::{Group, Links, group_findings};
pub use inputs::Inputs;
pub use thresholds::Thresholds;
pub use triage::service::{TriageError, TriageService};
pub use view::{Cause, Member, ProblemsView, Shared, Unchecked, Word, build_view, why_of};
