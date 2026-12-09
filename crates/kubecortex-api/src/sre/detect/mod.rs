//! The detectors: 24 pure functions over [`Inputs`] (design section 1; the table in
//! `docs/plans/wave-8.md`, "Detectors", and `docs/plans/wave-32.md`). Same input, same output, in
//! any thread count (rule A7). An input that was not read gives `Unsupported { reason }` on the
//! coverage line, never a silent empty result (rule A1). Every enum is matched exhaustively
//! (rule A3).

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

pub(crate) mod existing;
mod newer;
mod pods;
mod routines;
mod skew;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
#[cfg(test)]
mod tests_existing;
#[cfg(test)]
mod tests_newer;
#[cfg(test)]
mod tests_pods;
#[cfg(test)]
mod tests_routines;
#[cfg(test)]
mod tests_skew;

use super::inputs::Inputs;
use super::thresholds::Thresholds;
use kubecortex_core::sre::{
    DetectorKind, Finding, FindingKey, FindingState, Input, Reading, ReadingUnit, ReadingValue,
    Severity,
};
use kubecortex_core::{ContextId, Freshness, ObjectRef, ResourceKind};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

/// How one detector did on this run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// It ran. `unchecked` lists what it could not check (a refused read, a missing time): those
    /// are not "fine" (rule A1).
    Ran {
        /// What could not be checked, one line each.
        unchecked: Vec<String>,
    },
    /// It could not run: an input was not read.
    Unsupported {
        /// Why.
        reason: String,
    },
}

/// One detector's line on the agent's coverage ("3 detectors can't run: no Prometheus").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    /// Which detector.
    pub detector: DetectorKind,
    /// How it did.
    pub outcome: Outcome,
}

/// What a run of every detector found.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Detection {
    /// Findings, sorted by severity (highest first), then key (rule A7). `Waiting` ones hold the
    /// rule but not yet its hold time.
    pub findings: Vec<Finding>,
    /// One entry per detector in [`DetectorKind::ALL`] order.
    pub coverage: Vec<Coverage>,
}

impl Detection {
    /// How many detectors ran, of how many.
    pub fn ran(&self) -> (usize, usize) {
        let ran = self
            .coverage
            .iter()
            .filter(|c| matches!(c.outcome, Outcome::Ran { .. }))
            .count();
        (ran, self.coverage.len())
    }

    /// The coverage line of `detector`.
    pub fn outcome(&self, detector: DetectorKind) -> Option<&Outcome> {
        self.coverage
            .iter()
            .find(|c| c.detector == detector)
            .map(|c| &c.outcome)
    }

    /// The findings of `detector`.
    pub fn of(&self, detector: DetectorKind) -> Vec<&Finding> {
        self.findings
            .iter()
            .filter(|f| f.detector == detector)
            .collect()
    }
}

/// What every detector shares.
pub(crate) struct Cx<'a> {
    pub(crate) context: &'a ContextId,
    pub(crate) now: SystemTime,
    pub(crate) th: &'a Thresholds,
}

/// A detector's result being built.
#[derive(Default)]
pub(crate) struct Sink {
    pub(crate) findings: Vec<Finding>,
    pub(crate) coverage: Vec<Coverage>,
}

impl Sink {
    pub(crate) fn unsupported(&mut self, detector: DetectorKind, reason: &str) {
        self.coverage.push(Coverage {
            detector,
            outcome: Outcome::Unsupported {
                reason: reason.to_owned(),
            },
        });
    }

    pub(crate) fn ran(&mut self, detector: DetectorKind, mut unchecked: Vec<String>) {
        unchecked.sort();
        unchecked.dedup();
        self.coverage.push(Coverage {
            detector,
            outcome: Outcome::Ran { unchecked },
        });
    }
}

/// The rows of an input, or why they are missing.
pub(crate) fn rows<T>(input: &Input<T>) -> Result<(&[T], Freshness), &str> {
    match input {
        Input::Read { rows, freshness } => Ok((rows, *freshness)),
        Input::Unsupported { reason } => Err(reason),
    }
}

/// A namespace as an anchor for something `ResourceKind` has no variant for.
pub(crate) fn namespace_anchor(context: &ContextId, namespace: &str) -> ObjectRef {
    ObjectRef {
        context: context.clone(),
        namespace: None,
        kind: ResourceKind::Namespace,
        name: namespace.to_owned(),
    }
}

pub(crate) fn object(
    context: &ContextId,
    kind: ResourceKind,
    namespace: Option<&str>,
    name: &str,
) -> ObjectRef {
    ObjectRef {
        context: context.clone(),
        namespace: namespace.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

/// A text reading. Cluster free text (event and condition messages, finalizer names) is
/// untrusted and may hold a credential, so it is masked here, at the first place it enters a
/// finding: what is stored and what an AI tool is handed never held it (rule D7).
pub(crate) fn text(what: &str, value: &str) -> Reading {
    Reading {
        what: what.to_owned(),
        value: ReadingValue::Text(crate::reads::mask_text(value)),
        unit: ReadingUnit::None,
    }
}

pub(crate) fn count(what: &str, value: u64) -> Reading {
    Reading {
        what: what.to_owned(),
        value: ReadingValue::Int(i64::try_from(value).unwrap_or(i64::MAX)),
        unit: ReadingUnit::Count,
    }
}

pub(crate) fn seconds(what: &str, value: Duration) -> Reading {
    Reading {
        what: what.to_owned(),
        value: ReadingValue::Int(i64::try_from(value.as_secs()).unwrap_or(i64::MAX)),
        unit: ReadingUnit::Seconds,
    }
}

pub(crate) fn time(what: &str, value: SystemTime) -> Reading {
    Reading {
        what: what.to_owned(),
        value: ReadingValue::Time(value),
        unit: ReadingUnit::None,
    }
}

/// How long since `then`, zero when `then` is in the future.
pub(crate) fn since(now: SystemTime, then: SystemTime) -> Duration {
    now.duration_since(then).unwrap_or_default()
}

/// What a detector builds a finding from.
pub(crate) struct Draft {
    pub(crate) detector: DetectorKind,
    pub(crate) object: ObjectRef,
    /// Separates findings about one anchor object; `None` for the plain key.
    pub(crate) subject: Option<String>,
    pub(crate) severity: Severity,
    pub(crate) freshness: Freshness,
    /// When the condition began, when the cluster said.
    pub(crate) began: Option<SystemTime>,
    pub(crate) readings: Vec<Reading>,
    pub(crate) state: FindingState,
}

impl Draft {
    pub(crate) fn open(detector: DetectorKind, object: ObjectRef, freshness: Freshness) -> Self {
        Self {
            detector,
            object,
            subject: None,
            severity: detector.severity(),
            freshness,
            began: None,
            readings: Vec::new(),
            state: FindingState::Open,
        }
    }

    pub(crate) fn subject(mut self, subject: &str) -> Self {
        self.subject = Some(subject.to_owned());
        self
    }

    pub(crate) fn began(mut self, at: Option<SystemTime>) -> Self {
        self.began = at;
        self
    }

    pub(crate) fn reading(mut self, reading: Reading) -> Self {
        self.readings.push(reading);
        self
    }

    pub(crate) fn severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub(crate) fn waiting_until(mut self, at: SystemTime) -> Self {
        self.state = FindingState::Waiting {
            opens_incident_at: at,
        };
        self
    }

    pub(crate) fn build(self, cx: &Cx<'_>) -> Finding {
        let key = match &self.subject {
            Some(subject) => {
                FindingKey::for_subject(cx.context, self.detector, &self.object, subject)
            }
            None => FindingKey::new(cx.context, self.detector, &self.object),
        };
        Finding {
            key,
            detector: self.detector,
            namespace: self.object.namespace.clone(),
            object: self.object,
            context: cx.context.clone(),
            severity: self.severity,
            first_seen: self.began.unwrap_or(cx.now),
            last_seen: cx.now,
            checked_at: cx.now,
            freshness: self.freshness,
            readings: self.readings,
            state: self.state,
        }
    }
}

/// Runs every detector over `inputs`. Findings are sorted by severity (highest first) then key;
/// coverage has one entry per detector in [`DetectorKind::ALL`] order.
pub fn detect_all(inputs: &Inputs, th: &Thresholds) -> Detection {
    let cx = Cx {
        context: &inputs.context,
        now: inputs.now,
        th,
    };
    let mut sink = Sink::default();
    existing::detect(&cx, inputs, &mut sink);
    pods::detect(&cx, inputs, &mut sink);
    routines::detect(&cx, inputs, &mut sink);
    newer::detect(&cx, inputs, &mut sink);
    skew::detect(&cx, inputs, &mut sink);
    let mut coverage = sink.coverage;
    coverage.sort_by_key(|c| {
        DetectorKind::ALL
            .iter()
            .position(|d| *d == c.detector)
            .unwrap_or(usize::MAX)
    });
    let mut findings = sink.findings;
    findings.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| a.key.cmp(&b.key)));
    findings.dedup_by(|a, b| a.key == b.key);
    Detection { findings, coverage }
}
