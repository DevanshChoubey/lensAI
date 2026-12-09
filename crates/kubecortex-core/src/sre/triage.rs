//! What a triage command said about an issue, and what the user asked it afterwards (design
//! sections 3 and 4, Wave 33). Pure data, every enum closed (rule A3). The command's words are
//! kept as the command's words, labelled with its name: nothing here is an engine figure, and
//! nothing in an [`ExplainAnswer`] is ever parsed into one.

use super::{DetectorKind, Severity};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// How much a person needs to look at an issue, as the triage command judged it. Closed: an answer
/// that is not one of these is [`TriageResult::NotTriaged`], never a guess (rule A1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TriageVerdict {
    /// A person should look now.
    NeedsAttention,
    /// Real, but not urgent.
    CanWait,
    /// Not worth a person's time. Kept, and hidden behind a "Show N hidden as noise" line.
    Noise,
}

impl TriageVerdict {
    /// Every verdict, most urgent first (the list's sort order).
    pub const ALL: [Self; 3] = [Self::NeedsAttention, Self::CanWait, Self::Noise];

    /// The token the command is asked to print.
    pub fn token(self) -> &'static str {
        match self {
            Self::NeedsAttention => "NEEDS_ATTENTION",
            Self::CanWait => "CAN_WAIT",
            Self::Noise => "NOISE",
        }
    }

    /// The words on the verdict chip.
    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsAttention => "Needs attention",
            Self::CanWait => "Can wait",
            Self::Noise => "Noise",
        }
    }

    /// The verdict a printed token names, case and the separators `_`, `-` and space ignored.
    /// Anything else is `None`.
    pub fn from_token(text: &str) -> Option<Self> {
        let norm: String = text
            .trim()
            .chars()
            .map(|c| {
                if c == '-' || c == ' ' {
                    '_'
                } else {
                    c.to_ascii_uppercase()
                }
            })
            .collect();
        Self::ALL.into_iter().find(|v| v.token() == norm)
    }
}

/// What one triage attempt came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriageResult {
    /// The command answered in the asked-for form.
    Verdict {
        /// Its verdict.
        verdict: TriageVerdict,
        /// Its one-line reason, in its words, masked.
        reason: String,
    },
    /// No verdict, and why: the command is off or failed, the hourly limit was reached, or its
    /// answer could not be read as a verdict.
    NotTriaged {
        /// Why, in a line.
        reason: String,
    },
}

/// What the issue looked like when it was triaged: "worsened" is measured against this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriageBasis {
    /// The greatest severity then.
    pub severity: Severity,
    /// The detector kinds of its findings then, sorted, each once.
    pub detectors: Vec<DetectorKind>,
    /// How many findings it had then.
    pub findings: u32,
}

impl TriageBasis {
    /// Whether `now` is worse than `self` (design, "Manual triage and limits"): severity rose, a
    /// detector kind joined, or the finding count doubled.
    pub fn worsened_by(&self, now: &Self) -> bool {
        now.severity > self.severity
            || now.detectors.iter().any(|d| !self.detectors.contains(d))
            || (now.findings > self.findings && now.findings >= self.findings.saturating_mul(2))
    }
}

/// One triage attempt on an issue, with who made it and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Triage {
    /// The verdict, or why there is none.
    pub result: TriageResult,
    /// The triage command's name ("Claude Code", "Custom command"): the label the words wear.
    pub by: String,
    /// When the attempt finished.
    pub at: SystemTime,
    /// The issue as the brief was built from it.
    pub basis: TriageBasis,
}

/// One answer to a question on the issue page ("Explain more"). Free text, the command's words,
/// kept as text and labelled; never read for figures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExplainAnswer {
    /// What the user asked.
    pub question: String,
    /// What the command printed.
    pub text: String,
    /// The command's name.
    pub by: String,
    /// When it answered.
    pub at: SystemTime,
}

/// Whether an issue is due for triage by itself (not counting the user's Triage now).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriageNeed {
    /// Never attempted.
    Never,
    /// Attempted before, and worse since.
    Worsened,
    /// Attempted, and not worse since.
    UpToDate,
}

#[cfg(test)]
mod tests {
    //! Provenance: `derived` from the design's section 3 and "Manual triage and limits":
    //! "Worsened = severity rose, a new detector kind joined, or the finding count doubled".
    use super::*;

    fn basis(severity: Severity, detectors: &[DetectorKind], findings: u32) -> TriageBasis {
        TriageBasis {
            severity,
            detectors: detectors.to_vec(),
            findings,
        }
    }

    #[test]
    fn a_higher_severity_is_worse() {
        let before = basis(Severity::Medium, &[DetectorKind::CrashLoop], 2);
        assert!(before.worsened_by(&basis(Severity::High, &[DetectorKind::CrashLoop], 2)));
        assert!(!before.worsened_by(&basis(Severity::Low, &[DetectorKind::CrashLoop], 2)));
    }

    #[test]
    fn a_new_detector_kind_is_worse_but_a_dropped_one_is_not() {
        let before = basis(
            Severity::Medium,
            &[DetectorKind::CrashLoop, DetectorKind::OomKill],
            2,
        );
        let joined = basis(
            Severity::Medium,
            &[
                DetectorKind::CrashLoop,
                DetectorKind::OomKill,
                DetectorKind::ProbeFailing,
            ],
            2,
        );
        assert!(before.worsened_by(&joined));
        assert!(!before.worsened_by(&basis(Severity::Medium, &[DetectorKind::CrashLoop], 2)));
    }

    /// Doubling: from 3 findings, 5 is not double, 6 is.
    #[test]
    fn the_finding_count_must_double() {
        let before = basis(Severity::Medium, &[DetectorKind::CrashLoop], 3);
        let with = |n| basis(Severity::Medium, &[DetectorKind::CrashLoop], n);
        assert!(!before.worsened_by(&with(5)));
        assert!(before.worsened_by(&with(6)));
        assert!(!before.worsened_by(&with(3)));
    }

    #[test]
    fn tokens_name_each_verdict_and_nothing_else() {
        for v in TriageVerdict::ALL {
            assert_eq!(TriageVerdict::from_token(v.token()), Some(v));
        }
        assert_eq!(
            TriageVerdict::from_token(" needs attention "),
            Some(TriageVerdict::NeedsAttention)
        );
        assert_eq!(
            TriageVerdict::from_token("can-wait"),
            Some(TriageVerdict::CanWait)
        );
        assert_eq!(TriageVerdict::from_token("urgent"), None);
        assert_eq!(TriageVerdict::from_token("NOISE!"), None);
        assert_eq!(TriageVerdict::from_token(""), None);
    }
}
