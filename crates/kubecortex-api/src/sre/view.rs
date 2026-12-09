//! What the Problems screen shows: the legacy problem rows (`kubecortex_core::find_problems`, which
//! six of the detectors wrap) and the findings of the nine detectors that have no `Problem` form,
//! grouped by cause with [`group_findings`] (Wave 37, survey features 3 and 4). One function
//! ([`ProblemsView::count`]) gives the count for the badge, the header and both views, so they
//! cannot differ. Nothing here groups by itself: a cause is a `Group`, and a row that is in no
//! group is a cause of its own.

use super::detect::existing::{detector_of, key_of};
use super::detect::{Detection, Outcome};
use super::group::{Links, group_findings};
use super::inputs::Inputs;
use super::thresholds::Thresholds;
use super::{changes::what_changed_before, detect::detect_all};
use kubecortex_core::sre::{
    DetectorKind, Finding, FindingKey, FindingState, GroupKind, ReadingValue, WhatChanged,
};
use kubecortex_core::{ObjectRef, Problem, Severity};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

/// The detectors whose findings the Problems screen shows: the six that wrap `find_problems`
/// (shown as their legacy rows) and the nine new ones. The rest belong to the issues list.
pub const SHOWN: [DetectorKind; 16] = [
    DetectorKind::CrashLoop,
    DetectorKind::ImagePull,
    DetectorKind::PendingPod,
    DetectorKind::NodeDown,
    DetectorKind::NodePressure,
    DetectorKind::RolloutStuck,
    DetectorKind::BrokenReference,
    DetectorKind::StuckDeleting,
    DetectorKind::LoadBalancerNoAddress,
    DetectorKind::VolumeLost,
    DetectorKind::DisruptionBudgetBlocking,
    DetectorKind::OperatorConditionFalse,
    DetectorKind::AdmissionRefused,
    DetectorKind::StuckAfterScheduling,
    DetectorKind::KubeletSkew,
    DetectorKind::AggregatedApiUnavailable,
];

/// The word on a row's severity pill. `AtRisk` is for what works now and will not once something
/// else happens (a drain, a restart, an upgrade).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Word {
    /// Broken now.
    Failing,
    /// Not progressing.
    Stuck,
    /// Working now, and will break.
    AtRisk,
}

impl Word {
    /// The pill's text.
    pub fn label(self) -> &'static str {
        match self {
            Self::Failing => "Failing",
            Self::Stuck => "Stuck",
            Self::AtRisk => "At risk",
        }
    }

    /// The word for a legacy problem.
    pub fn of_problem(p: &Problem) -> Self {
        match p.severity {
            Severity::Failing => Self::Failing,
            Severity::Stuck => Self::Stuck,
        }
    }
}

/// The word of a finding of one of the nine new detectors: a product choice read off the mock's
/// rows (design/mock/NOTES.md, "Feature gaps", Problems): a lost volume and a false operator
/// condition are failing, a missing reference, a blocking budget and kubelet skew are at risk, the
/// rest are stuck. The six wrapped detectors keep their legacy rows' words.
pub fn word_of(detector: DetectorKind) -> Word {
    match detector {
        DetectorKind::VolumeLost
        | DetectorKind::OperatorConditionFalse
        | DetectorKind::AggregatedApiUnavailable
        | DetectorKind::CrashLoop
        | DetectorKind::ImagePull
        | DetectorKind::NodeDown => Word::Failing,
        DetectorKind::BrokenReference
        | DetectorKind::DisruptionBudgetBlocking
        | DetectorKind::KubeletSkew => Word::AtRisk,
        DetectorKind::StuckDeleting
        | DetectorKind::LoadBalancerNoAddress
        | DetectorKind::AdmissionRefused
        | DetectorKind::StuckAfterScheduling
        | DetectorKind::PendingPod
        | DetectorKind::NodePressure
        | DetectorKind::RolloutStuck
        | DetectorKind::OomKill
        | DetectorKind::Restart
        | DetectorKind::ProbeFailing
        | DetectorKind::HelmReleaseStuck
        | DetectorKind::CertificateExpiry
        | DetectorKind::EventSpike
        | DetectorKind::RiskyConfig
        | DetectorKind::VersionSupport
        | DetectorKind::PvcNearFull => Word::Stuck,
    }
}

/// One row of a cause: a legacy problem or a finding, by index into the view's lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Member {
    /// `ProblemsView::legacy[i]`.
    Problem(usize),
    /// `ProblemsView::found[i]`.
    Found(usize),
}

/// What the rows of a cause share, from [`group_findings`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shared {
    /// The kind of thing shared.
    pub kind: GroupKind,
    /// The shared thing as text (a node name, a missing target, an owner).
    pub subject: String,
}

/// One cause: rows that share something, or one row that shares nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cause {
    /// What the rows share; `None` for a row that is alone.
    pub shared: Option<Shared>,
    /// The rows, worst first.
    pub members: Vec<Member>,
    /// What changed in the window before the first finding (design: "What changed before").
    pub changes: WhatChanged,
}

/// One detector that could not run, or could not check everything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unchecked {
    /// Which detector.
    pub detector: DetectorKind,
    /// Why, one line each.
    pub why: Vec<String>,
    /// Whether it ran at all (a detector that ran but could not check some objects is partial).
    pub ran: bool,
}

/// The Problems screen's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemsView {
    /// The legacy rows, worst first, as `Api::problems` returned them.
    pub legacy: Vec<Problem>,
    /// Open findings of the nine detectors that have no legacy row, worst first.
    pub found: Vec<Finding>,
    /// The causes, worst first.
    pub causes: Vec<Cause>,
    /// How many of [`SHOWN`] ran, and how many there are.
    pub ran: (usize, usize),
    /// Detectors of [`SHOWN`] that could not run or could not check everything.
    pub unchecked: Vec<Unchecked>,
}

impl ProblemsView {
    /// How many problems there are: the badge, the header and both views use this number.
    pub fn count(&self) -> usize {
        self.legacy.len() + self.found.len()
    }

    /// When a member began, when the cluster said.
    pub fn since(&self, member: Member) -> Option<SystemTime> {
        match member {
            Member::Problem(i) => self.legacy.get(i).and_then(|p| p.since),
            // A finding of a detector that has no start time from the cluster carries the time it
            // was checked as `first_seen`: that is when it was found, not when it began, so it is
            // not reported as a start.
            Member::Found(i) => self
                .found
                .get(i)
                .and_then(|f| (f.first_seen < f.checked_at).then_some(f.first_seen)),
        }
    }

    /// The object a member is about.
    pub fn object(&self, member: Member) -> Option<&ObjectRef> {
        match member {
            Member::Problem(i) => self.legacy.get(i).map(|p| &p.object),
            Member::Found(i) => self.found.get(i).map(|f| &f.object),
        }
    }
}

fn is_wrapped(detector: DetectorKind) -> bool {
    matches!(
        detector,
        DetectorKind::CrashLoop
            | DetectorKind::ImagePull
            | DetectorKind::PendingPod
            | DetectorKind::NodeDown
            | DetectorKind::NodePressure
            | DetectorKind::RolloutStuck
    )
}

fn unchecked_of(detection: &Detection) -> Vec<Unchecked> {
    SHOWN
        .iter()
        .filter_map(|d| match detection.outcome(*d)? {
            Outcome::Ran { unchecked } if unchecked.is_empty() => None,
            Outcome::Ran { unchecked } => Some(Unchecked {
                detector: *d,
                why: unchecked.clone(),
                ran: true,
            }),
            Outcome::Unsupported { reason } => Some(Unchecked {
                detector: *d,
                why: vec![reason.clone()],
                ran: false,
            }),
        })
        .collect()
}

/// The view over `inputs`, with the legacy `problems` the screen already lists. `links` say which
/// node and owner a pod has; what is not known is not guessed.
pub fn build_view(
    inputs: &Inputs,
    problems: Vec<Problem>,
    links: &Links,
    th: &Thresholds,
) -> ProblemsView {
    let detection = detect_all(inputs, th);
    let shown: Vec<&Finding> = detection
        .findings
        .iter()
        .filter(|f| SHOWN.contains(&f.detector))
        .collect();
    let found: Vec<Finding> = shown
        .iter()
        .filter(|f| !is_wrapped(f.detector) && f.state == FindingState::Open)
        .map(|f| (*f).clone())
        .collect();
    let by_key: BTreeMap<FindingKey, usize> = problems
        .iter()
        .enumerate()
        .map(|(i, p)| (key_of(&inputs.context, p), i))
        .collect();
    let by_found: BTreeMap<&FindingKey, usize> =
        found.iter().enumerate().map(|(i, f)| (&f.key, i)).collect();
    let owned: Vec<Finding> = shown.iter().map(|f| (*f).clone()).collect();
    let groups = group_findings(&owned, links);
    let mut placed: Vec<Member> = Vec::new();
    let mut causes: Vec<Cause> = Vec::new();
    for g in &groups {
        let members: Vec<Member> = g
            .findings
            .iter()
            .filter_map(|f| {
                by_key
                    .get(&f.key)
                    .map(|i| Member::Problem(*i))
                    .or_else(|| by_found.get(&f.key).map(|i| Member::Found(*i)))
            })
            .collect();
        if members.is_empty() {
            continue;
        }
        placed.extend(&members);
        let changes = what_changed_before(&inputs.changes, &g.findings, links, th);
        let shared = (members.len() > 1 || g.kind != GroupKind::Owner).then(|| Shared {
            kind: g.kind,
            subject: g.subject.clone(),
        });
        causes.push(Cause {
            shared,
            members,
            changes,
        });
    }
    // A row in no group (a legacy problem still waiting out its hold time) is a cause of its own.
    let alone = |m: Member| !placed.contains(&m);
    let lone: Vec<Member> = (0..problems.len())
        .map(Member::Problem)
        .chain((0..found.len()).map(Member::Found))
        .filter(|m| alone(*m))
        .collect();
    for m in lone {
        let changes = what_changed_before(&inputs.changes, &[], links, th);
        causes.push(Cause {
            shared: None,
            members: vec![m],
            changes,
        });
    }
    let mut view = ProblemsView {
        ran: (
            SHOWN
                .iter()
                .filter(|d| matches!(detection.outcome(**d), Some(Outcome::Ran { .. })))
                .count(),
            SHOWN.len(),
        ),
        unchecked: unchecked_of(&detection),
        legacy: problems,
        found,
        causes,
    };
    order(&mut view);
    view
}

/// The worst word of a member, then when it began (newest first), then its object: the same order
/// everywhere (rule A7).
fn rank(view: &ProblemsView, m: Member) -> (Word, std::cmp::Reverse<Option<SystemTime>>, String) {
    let word = match m {
        Member::Problem(i) => view.legacy.get(i).map_or(Word::Stuck, Word::of_problem),
        Member::Found(i) => view
            .found
            .get(i)
            .map_or(Word::Stuck, |f| word_of(f.detector)),
    };
    let name = view
        .object(m)
        .map_or_else(String::new, |o| format!("{}/{}", o.kind, o.name));
    (word, std::cmp::Reverse(view.since(m)), name)
}

fn order(view: &mut ProblemsView) {
    let snapshot = view.clone();
    for cause in &mut view.causes {
        cause.members.sort_by_key(|m| rank(&snapshot, *m));
    }
    view.causes.sort_by(|a, b| {
        let first = |c: &Cause| c.members.first().map(|m| rank(&snapshot, *m));
        first(a).cmp(&first(b))
    });
}

/// A duration as the screen says it: `45s`, `25m`, `2h`, `6d` (rounded to the nearest).
pub fn short(d: Duration) -> String {
    let secs = d.as_secs();
    if secs < 90 {
        format!("{secs}s")
    } else if secs < 90 * 60 {
        format!("{}m", (secs + 30) / 60)
    } else if secs < 36 * 3600 {
        format!("{}h", (secs + 1800) / 3600)
    } else {
        format!("{}d", (secs + 43_200) / 86_400)
    }
}

fn text<'a>(f: &'a Finding, what: &str) -> Option<&'a str> {
    f.readings
        .iter()
        .find(|r| r.what == what)
        .and_then(|r| match &r.value {
            ReadingValue::Text(t) => Some(t.as_str()),
            ReadingValue::Int(_) | ReadingValue::Time(_) => None,
        })
}

fn secs(f: &Finding, what: &str) -> Option<Duration> {
    f.readings
        .iter()
        .find(|r| r.what == what)
        .and_then(|r| match &r.value {
            ReadingValue::Int(n) => u64::try_from(*n).ok().map(Duration::from_secs),
            ReadingValue::Text(_) | ReadingValue::Time(_) => None,
        })
}

/// The sentence for a finding's "Why" column, put together from its readings only.
pub fn why_of(f: &Finding) -> String {
    let t = |what| text(f, what).unwrap_or("?");
    let d = |what| secs(f, what).map_or_else(|| "?".to_owned(), short);
    match f.detector {
        DetectorKind::BrokenReference => {
            format!("Points at {}, which does not exist.", t("Missing"))
        }
        DetectorKind::StuckDeleting => format!(
            "Deleting for {}. Finalizers still on it: {}.",
            d("Deleting for"),
            t("Finalizers")
        ),
        DetectorKind::LoadBalancerNoAddress => {
            format!(
                "LoadBalancer with no address for {}.",
                d("Without an address for")
            )
        }
        DetectorKind::VolumeLost => format!("Phase {}: its volume is gone.", t("Phase")),
        DetectorKind::DisruptionBudgetBlocking => format!(
            "Disruption budget {} allows 0 disruptions for {}, so a node drain waits on it.",
            t("Disruption budget"),
            d("Allowing none for")
        ),
        DetectorKind::OperatorConditionFalse => format!(
            "{} {}: {} is False ({}) for {}.",
            t("Operator"),
            t("Resource"),
            t("Condition"),
            t("Reason"),
            d("False for")
        ),
        DetectorKind::AggregatedApiUnavailable => format!(
            "APIService {}: Available is False ({}) for {}. {}",
            t("APIService"),
            t("Reason"),
            d("Unavailable for"),
            t("Message")
        ),
        DetectorKind::AdmissionRefused => {
            format!("Refused by {}: {}", t("Refused by"), t("Message"))
        }
        DetectorKind::StuckAfterScheduling => format!(
            "Scheduled to {} and still {} after {}.",
            t("Node"),
            t("Status"),
            d("Not started for")
        ),
        DetectorKind::KubeletSkew => format!(
            "Kubelet {} against API server {}: {}.",
            t("Kubelet"),
            t("API server"),
            t("Skew")
        ),
        DetectorKind::CrashLoop
        | DetectorKind::ImagePull
        | DetectorKind::PendingPod
        | DetectorKind::NodeDown
        | DetectorKind::NodePressure
        | DetectorKind::RolloutStuck => t("Why").to_owned(),
        DetectorKind::OomKill
        | DetectorKind::Restart
        | DetectorKind::ProbeFailing
        | DetectorKind::HelmReleaseStuck
        | DetectorKind::CertificateExpiry
        | DetectorKind::EventSpike
        | DetectorKind::RiskyConfig
        | DetectorKind::VersionSupport
        | DetectorKind::PvcNearFull => f.detector.label().to_owned(),
    }
}

/// Whether a legacy problem is the finding of a wrapped detector (used by tests of the match).
pub fn wrapped_detector(p: &Problem) -> DetectorKind {
    detector_of(&p.kind)
}

#[cfg(test)]
mod tests;
