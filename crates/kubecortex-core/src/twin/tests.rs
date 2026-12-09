//! Tests for the twin's closed tables (Wave 8 step 0). Expected values are `derived` by hand
//! from `docs/plans/wave-8.md` ("Detectors", the Severity paragraph) and never read back from the
//! engine's own tables.

#![allow(
    clippy::doc_markdown,
    reason = "provenance text quotes the plan's type names"
)]

use super::TwinBadge;

/// derived: wave-8.md state machine: only a paused or not-started twin is idle ("nothing is
/// watched"); every other badge means it is watching.
#[test]
fn only_paused_and_not_started_are_idle() {
    use TwinBadge as B;
    for (badge, idle) in [
        (B::Paused, true),
        (B::NotStarted, true),
        (B::ContextStale, false),
        (B::ModelUnreachable, false),
        (B::BudgetUsed, false),
        (B::NoModel, false),
        (B::Running, false),
    ] {
        assert_eq!(badge.is_idle(), idle, "{badge:?}");
    }
}
