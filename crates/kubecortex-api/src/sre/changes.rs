//! "What changed before": the recorded changes to the cited objects (or their owners) in the
//! window before an issue's first finding (design section 2). Pure selection over a
//! [`ChangeEvent`] input that the collector fills from Helm history, GitOps syncs, rollouts and
//! recorded spec changes (`kubecortex-kube`'s `changed.rs` is a client-side fetcher the api does
//! not reach; see `docs/plans/wave-32.md`). A source that was not read is "not recorded", never
//! "nothing changed" (rule A1). Subjects match exactly: no guessing from names or namespaces.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::group::Links;
use super::thresholds::Thresholds;
use kubecortex_core::ObjectRef;
use kubecortex_core::sre::{ChangeEvent, Finding, Input, WhatChanged};
use std::collections::BTreeSet;

/// The most changes an issue lists.
pub const MAX_CHANGES: usize = 20;

/// Selects the changes that fall in `[first finding - window, first finding]` for the objects
/// the findings cite and their owners, oldest first, at most [`MAX_CHANGES`] (the newest ones).
pub fn what_changed_before(
    input: &Input<ChangeEvent>,
    findings: &[Finding],
    links: &Links,
    th: &Thresholds,
) -> WhatChanged {
    let events = match input {
        Input::Read { rows, .. } => rows,
        Input::Unsupported { reason } => {
            return WhatChanged::NotRecorded {
                reason: reason.clone(),
            };
        }
    };
    let Some(first) = findings.iter().map(|f| f.first_seen).min() else {
        return WhatChanged::NothingInWindow;
    };
    let from = first.checked_sub(th.change_window).unwrap_or(first);
    let mut cited: BTreeSet<&ObjectRef> = findings.iter().map(|f| &f.object).collect();
    for f in findings {
        if let Some(owner) = links.owner_of.get(&f.object) {
            cited.insert(owner);
        }
    }
    let mut hits: Vec<ChangeEvent> = events
        .iter()
        .filter(|e| e.at >= from && e.at <= first && cited.contains(&e.subject))
        .cloned()
        .collect();
    hits.sort_by(|a, b| (a.at, a.source, &a.name).cmp(&(b.at, b.source, &b.name)));
    if hits.is_empty() {
        return WhatChanged::NothingInWindow;
    }
    let skip = hits.len().saturating_sub(MAX_CHANGES);
    WhatChanged::Recorded(hits.split_off(skip))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::sre::{ChangeSource, DetectorKind, FindingKey, FindingState};
    use kubecortex_core::{ContextId, Freshness, ResourceKind};
    use std::time::{Duration, UNIX_EPOCH};

    fn t(min: u64) -> std::time::SystemTime {
        UNIX_EPOCH + Duration::from_hours(500_000) + Duration::from_mins(min)
    }

    fn o(kind: ResourceKind, name: &str) -> ObjectRef {
        ObjectRef {
            context: ContextId("staging-eu".to_owned()),
            namespace: Some("payments".to_owned()),
            kind,
            name: name.to_owned(),
        }
    }

    fn finding(object: ObjectRef, first: u64) -> Finding {
        Finding {
            key: FindingKey::new(&object.context, DetectorKind::CrashLoop, &object),
            detector: DetectorKind::CrashLoop,
            namespace: object.namespace.clone(),
            context: object.context.clone(),
            object,
            severity: DetectorKind::CrashLoop.severity(),
            first_seen: t(first),
            last_seen: t(first),
            checked_at: t(first),
            freshness: Freshness::Live,
            readings: vec![],
            state: FindingState::Open,
        }
    }

    fn change(subject: ObjectRef, source: ChangeSource, at: u64) -> ChangeEvent {
        ChangeEvent {
            source,
            subject,
            name: "ledger".to_owned(),
            revision: Some("4".to_owned()),
            at: t(at),
        }
    }

    /// derived (window 15 min, plan): first finding at minute 100; a change at 85 (exactly 15
    /// before) and one at 100 are in; 84 is out; 101 (after) is out; a change to another object
    /// is out; the owner's change is in. Result oldest first.
    #[test]
    fn only_changes_to_cited_objects_in_the_window_before_the_first_finding_count() {
        let pod = o(ResourceKind::Pod, "api-1");
        let deploy = o(ResourceKind::Deployment, "api");
        let other = o(ResourceKind::Deployment, "other");
        let mut links = Links::default();
        links.owner_of.insert(pod.clone(), deploy.clone());
        let input = Input::read(
            vec![
                change(deploy.clone(), ChangeSource::Rollout, 100),
                change(pod.clone(), ChangeSource::SpecChange, 85),
                change(pod.clone(), ChangeSource::SpecChange, 84),
                change(pod.clone(), ChangeSource::SpecChange, 101),
                change(other, ChangeSource::Rollout, 95),
            ],
            Freshness::Live,
        );
        let got = what_changed_before(&input, &[finding(pod, 100)], &links, &Thresholds::default());
        let WhatChanged::Recorded(list) = got else {
            panic!("expected recorded changes, got {got:?}");
        };
        let at: Vec<_> = list.iter().map(|c| c.at).collect();
        assert_eq!(at, vec![t(85), t(100)]);
    }

    /// derived (A1): no source read is "not recorded" with the reason; sources read with nothing
    /// in the window is "nothing in window". They are different answers.
    #[test]
    fn not_recorded_is_not_the_same_as_nothing_changed() {
        let pod = o(ResourceKind::Pod, "api-1");
        let f = [finding(pod, 100)];
        let th = Thresholds::default();
        let links = Links::default();
        assert_eq!(
            what_changed_before(&Input::unsupported("no history kept yet"), &f, &links, &th),
            WhatChanged::NotRecorded {
                reason: "no history kept yet".to_owned()
            }
        );
        assert_eq!(
            what_changed_before(&Input::read(vec![], Freshness::Live), &f, &links, &th),
            WhatChanged::NothingInWindow
        );
    }

    /// derived: with more than 20 hits only the newest 20 are kept (30 changes at minutes 70..99
    /// leave minutes 80..99).
    #[test]
    fn at_most_twenty_changes_the_newest() {
        let pod = o(ResourceKind::Pod, "api-1");
        let events: Vec<_> = (70..100)
            .map(|m| change(pod.clone(), ChangeSource::SpecChange, m))
            .collect();
        let got = what_changed_before(
            &Input::read(events, Freshness::Live),
            &[finding(pod, 100)],
            &Links::default(),
            &Thresholds {
                change_window: Duration::from_mins(60),
                ..Thresholds::default()
            },
        );
        let WhatChanged::Recorded(list) = got else {
            panic!("expected recorded changes, got {got:?}");
        };
        assert_eq!(list.len(), 20);
        assert_eq!(list[0].at, t(80));
        assert_eq!(list[19].at, t(99));
    }
}
