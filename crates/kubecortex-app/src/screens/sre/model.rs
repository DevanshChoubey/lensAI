//! The issues list as rows (Wave 34): which issues the filters keep, how they are grouped by
//! verdict and ordered, and how many are hidden as noise. Every figure on the screen is a count of
//! these rows (rule C5: the screen counts only what it draws); the issues and their verdicts are
//! the engine's.
//!
//! provenance: derived: `design/mock/index.html` `SCREENS.sre` (groups in the order Needs attention,
//! Can wait, Not triaged, Noise; sorted by severity then newest; "Show N hidden as noise" only on
//! All) and `design/mock/NOTES.md` "SRE agent (2026-12-09)".

use kubecortex_api::needs_attention;
use kubecortex_core::ContextId;
use kubecortex_core::sre::{Issue, IssueId, IssueState, TriageResult, TriageVerdict};
use std::time::SystemTime;

/// The Open, Cleared and Dismissed segments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    /// Open issues, grouped by verdict.
    #[default]
    Open,
    /// Issues the agent saw clear.
    Cleared,
    /// Issues the user dismissed.
    Dismissed,
}

impl Tab {
    /// Every tab, in the segment's order.
    pub(crate) const ALL: [Self; 3] = [Self::Open, Self::Cleared, Self::Dismissed];

    /// The segment's word.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Cleared => "Cleared",
            Self::Dismissed => "Dismissed",
        }
    }

    /// Whether `state` is listed on this tab. Snoozed and muted issues are on none: the mock has
    /// no tab for them (`docs/plans/wave-34.md` lists the three).
    pub(crate) fn holds(self, state: &IssueState) -> bool {
        match state {
            IssueState::Open => self == Self::Open,
            IssueState::Cleared { .. } => self == Self::Cleared,
            IssueState::Dismissed { .. } => self == Self::Dismissed,
            IssueState::Snoozed { .. } | IssueState::Muted => false,
        }
    }
}

/// The verdict segments of the Open tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum VerdictFilter {
    /// Every group (noise only when shown).
    #[default]
    All,
    /// Needs attention only.
    NeedsAttention,
    /// Can wait only.
    CanWait,
    /// Not triaged only.
    NotTriaged,
}

impl VerdictFilter {
    /// Every segment, in the mock's order.
    pub(crate) const ALL: [Self; 4] = [
        Self::All,
        Self::NeedsAttention,
        Self::CanWait,
        Self::NotTriaged,
    ];

    /// The segment's word.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::NeedsAttention => "Needs attention",
            Self::CanWait => "Can wait",
            Self::NotTriaged => "Not triaged",
        }
    }

    fn keeps(self, group: Group, noise: bool) -> bool {
        match self {
            Self::All => group != Group::Noise || noise,
            Self::NeedsAttention => group == Group::NeedsAttention,
            Self::CanWait => group == Group::CanWait,
            Self::NotTriaged => group == Group::NotTriaged,
        }
    }
}

/// What the filter bar is set to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Filters {
    /// One context, or `None` for every one ("All watched contexts").
    pub(crate) context: Option<ContextId>,
    /// The verdict segment.
    pub(crate) verdict: VerdictFilter,
    /// Open, Cleared or Dismissed.
    pub(crate) tab: Tab,
    /// The issues triaged as noise are shown.
    pub(crate) noise: bool,
}

/// A group of the Open tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Group {
    /// The triage command said a person should look now.
    NeedsAttention,
    /// It said this can wait.
    CanWait,
    /// No verdict: never triaged, or triage could not run.
    NotTriaged,
    /// It said this is noise.
    Noise,
}

impl Group {
    /// The groups in the order they are drawn.
    pub(crate) const ORDER: [Self; 4] = [
        Self::NeedsAttention,
        Self::CanWait,
        Self::NotTriaged,
        Self::Noise,
    ];

    /// The group of an issue, from its verdict.
    pub(crate) fn of(issue: &Issue) -> Self {
        match issue.verdict() {
            Some(TriageVerdict::NeedsAttention) => Self::NeedsAttention,
            Some(TriageVerdict::CanWait) => Self::CanWait,
            Some(TriageVerdict::Noise) => Self::Noise,
            None => Self::NotTriaged,
        }
    }

    /// The group's heading word, and the verdict chip's.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::NeedsAttention => "Needs attention",
            Self::CanWait => "Can wait",
            Self::NotTriaged => "Not triaged",
            Self::Noise => "Noise",
        }
    }
}

/// One drawn group and its rows, in order.
#[derive(Debug)]
pub(crate) struct GroupRows<'a> {
    /// Which group.
    pub(crate) group: Group,
    /// Its rows: severity first, then newest.
    pub(crate) rows: Vec<&'a Issue>,
    /// The one reason every row of the Not triaged group shares, when they share one.
    pub(crate) note: Option<String>,
}

impl GroupRows<'_> {
    /// The heading: "Needs attention, 3", the number being the rows under it.
    pub(crate) fn heading(&self) -> String {
        let base = format!("{}, {}", self.group.label(), self.rows.len());
        match &self.note {
            Some(note) => format!("{base} · {note}"),
            None => base,
        }
    }
}

/// The Open tab's rows.
#[derive(Debug)]
pub(crate) struct OpenList<'a> {
    /// The groups that have rows, in [`Group::ORDER`].
    pub(crate) groups: Vec<GroupRows<'a>>,
    /// The open noise issues of the context filter: the rows the noise group has when shown.
    pub(crate) noise: usize,
    /// Whether any issue is open in the context filter, drawn or not.
    pub(crate) any_open: bool,
}

impl OpenList<'_> {
    /// The rows in the order drawn (for the arrow keys).
    pub(crate) fn keys(&self) -> Vec<IssueId> {
        self.groups
            .iter()
            .flat_map(|g| g.rows.iter().map(|i| i.id.clone()))
            .collect()
    }

    /// The rows of `group`, 0 when it is not drawn.
    #[cfg(test)]
    pub(crate) fn count(&self, group: Group) -> usize {
        self.groups
            .iter()
            .find(|g| g.group == group)
            .map_or(0, |g| g.rows.len())
    }
}

fn in_context(issue: &Issue, context: Option<&ContextId>) -> bool {
    context.is_none_or(|c| &issue.context == c)
}

/// Severity first (High on top), then the newest first, then the id (rule A7).
fn by_urgency(a: &Issue, b: &Issue) -> std::cmp::Ordering {
    b.severity
        .cmp(&a.severity)
        .then_with(|| b.first_seen.cmp(&a.first_seen))
        .then_with(|| a.id.cmp(&b.id))
}

/// The Open tab under `filters`. "All watched contexts" keeps every issue, of a watched context or
/// not, so the Needs attention group always has the rows the sidebar's count counts.
pub(crate) fn open_list<'a>(issues: &'a [Issue], filters: &Filters) -> OpenList<'a> {
    let open: Vec<&Issue> = issues
        .iter()
        .filter(|i| i.state == IssueState::Open && in_context(i, filters.context.as_ref()))
        .collect();
    let noise = open.iter().filter(|i| Group::of(i) == Group::Noise).count();
    let groups = Group::ORDER
        .into_iter()
        .filter(|g| filters.verdict.keeps(*g, filters.noise))
        .filter_map(|group| {
            let mut rows: Vec<&Issue> = open
                .iter()
                .copied()
                .filter(|i| match group {
                    // The sidebar's predicate, so the badge and this group agree (tested).
                    Group::NeedsAttention => needs_attention(i),
                    Group::CanWait | Group::NotTriaged | Group::Noise => Group::of(i) == group,
                })
                .collect();
            if rows.is_empty() {
                return None;
            }
            rows.sort_by(|a, b| by_urgency(a, b));
            let note = (group == Group::NotTriaged)
                .then(|| shared_reason(&rows))
                .flatten();
            Some(GroupRows { group, rows, note })
        })
        .collect();
    OpenList {
        groups,
        noise,
        any_open: !open.is_empty(),
    }
}

/// Why an issue has no verdict, in the engine's words, when the triage record says.
pub(crate) fn not_triaged_reason(issue: &Issue) -> Option<&str> {
    match &issue.triage.as_ref()?.result {
        TriageResult::NotTriaged { reason } => Some(reason.as_str()),
        TriageResult::Verdict { .. } => None,
    }
}

fn shared_reason(rows: &[&Issue]) -> Option<String> {
    let first = not_triaged_reason(rows.first()?)?;
    rows.iter()
        .all(|i| not_triaged_reason(i) == Some(first))
        .then(|| first.to_owned())
}

/// When an issue reached the Cleared or Dismissed tab, for their order.
fn done_at(issue: &Issue) -> Option<SystemTime> {
    match &issue.state {
        IssueState::Cleared { since } => Some(*since),
        IssueState::Dismissed { at, .. } => Some(*at),
        IssueState::Open | IssueState::Snoozed { .. } | IssueState::Muted => None,
    }
}

/// The Cleared or Dismissed tab's rows, latest first.
pub(crate) fn done_list<'a>(issues: &'a [Issue], filters: &Filters) -> Vec<&'a Issue> {
    let mut rows: Vec<&Issue> = issues
        .iter()
        .filter(|i| filters.tab.holds(&i.state) && in_context(i, filters.context.as_ref()))
        .collect();
    rows.sort_by(|a, b| done_at(b).cmp(&done_at(a)).then_with(|| a.id.cmp(&b.id)));
    rows
}

/// The context dropdown's entries after "All watched contexts": the watched contexts and any
/// other context an issue belongs to, sorted, so no row is out of the filter's reach.
pub(crate) fn context_choices(watched: &[ContextId], issues: &[Issue]) -> Vec<ContextId> {
    let mut all: Vec<ContextId> = watched
        .iter()
        .cloned()
        .chain(issues.iter().map(|i| i.context.clone()))
        .collect();
    all.sort();
    all.dedup();
    all
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
