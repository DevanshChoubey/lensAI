//! The words and display-only figures of the Overview. Counts, states and tones are the engine's
//! (rule C5); this only names them. Exact integer arithmetic throughout (rule A8): the ring's
//! percent and the "6.78 of 12 cores" text are made from the engine's sums by rounding, not by
//! floating point.

use crate::shell::NavItem;
use lens_core::{Count, CountState, KindList, NodeReady, ResourceKind};

/// One GiB.
const GIB: u128 = 1 << 30;

/// The sidebar entry whose screen lists `kind`. Exhaustive over [`ResourceKind`] (rule A3); a kind
/// that no screen lists answers `None`, and the row is then not a link.
pub(super) fn nav_of(kind: ResourceKind) -> Option<NavItem> {
    match kind {
        ResourceKind::Pod => Some(NavItem::Pods),
        ResourceKind::Deployment => Some(NavItem::Deployments),
        ResourceKind::Secret => Some(NavItem::Secrets),
        ResourceKind::Node => Some(NavItem::Nodes),
        ResourceKind::Namespace => Some(NavItem::Namespaces),
        ResourceKind::Event => Some(NavItem::Events),
        ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => {
            KindList::of_kind(kind).map(crate::screens::kinds::nav_item)
        }
    }
}

/// How a card's figure reads and what its small line says about the state of the count.
pub(super) struct Figure {
    /// The big text: `3 / 4`, or a word when there is no number.
    pub value: String,
    /// Whether the value is a number (otherwise it is a word and is drawn quieter).
    pub is_number: bool,
    /// A line that explains a missing or partial number; `None` when the count is complete.
    pub note: Option<&'static str>,
}

/// The figure of a count. A count that was not counted has no number, only a word (rule A1).
pub(super) fn figure(count: &Count) -> Figure {
    let numbers = count.have.zip(count.of);
    match (count.state, numbers) {
        (CountState::Counted, Some((have, of))) => Figure {
            value: format!("{have} / {of}"),
            is_number: true,
            note: None,
        },
        (CountState::Partial, Some((have, of))) => Figure {
            value: format!("{have}+ / {of}+"),
            is_number: true,
            note: Some("Partial: only part of the list was readable, so these are lower bounds."),
        },
        (CountState::Counted | CountState::Partial, None) | (CountState::Failed, _) => Figure {
            value: "Unavailable".to_owned(),
            is_number: false,
            note: Some("The list could not be read. This is not zero."),
        },
        (CountState::Loading, _) => Figure {
            value: "Loading".to_owned(),
            is_number: false,
            note: Some("Waiting for the first answer from the API server."),
        },
        (CountState::Forbidden, _) => Figure {
            value: "Forbidden".to_owned(),
            is_number: false,
            note: Some("Your credentials cannot list these. This is not zero."),
        },
    }
}

/// The word for a node left out of the capacity totals.
pub(super) fn ready_word(ready: NodeReady) -> &'static str {
    match ready {
        NodeReady::Ready => "Ready",
        NodeReady::NotReady => "NotReady",
        NodeReady::Unknown => "Unknown",
    }
}

/// `used` of `total` as a whole percent, rounded half up (the mock's `Math.round`), for the ring's
/// label. `None` when `total` is 0: there is no share of nothing. Display only.
pub(super) fn percent(used: u64, total: u64) -> Option<u32> {
    let total = u128::from(total);
    if total == 0 {
        return None;
    }
    u32::try_from((u128::from(used) * 200 + total) / (2 * total)).ok()
}

/// Millicores as cores with at most two decimals, trailing zeros dropped: `6.78`, `12`, `0.4`.
pub(super) fn cores(millis: u64) -> String {
    let hundredths = (u128::from(millis) + 5) / 10;
    trim(format!("{}.{:02}", hundredths / 100, hundredths % 100))
}

/// Bytes as GiB with at most one decimal, trailing zero dropped: `28.9`, `48`.
pub(super) fn gib(bytes: u64) -> String {
    let tenths = (u128::from(bytes) * 10 + GIB / 2) / GIB;
    trim(format!("{}.{}", tenths / 10, tenths % 10))
}

fn trim(text: String) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived by hand from the mock's capacity panel: 6780 of 12000 millicores is
    // 56.5 percent, which `Math.round` shows as 57; 28.9 of 48 GiB is 60.2 percent, so 60.
    #[test]
    fn percent_rounds_half_up_like_the_mock_and_has_no_share_of_nothing() {
        assert_eq!(percent(6780, 12_000), Some(57));
        assert_eq!(percent(30_303_847 * 1024, 48 * (1 << 30)), Some(60));
        assert_eq!(percent(0, 12_000), Some(0));
        assert_eq!(percent(13_000, 12_000), Some(108));
        assert_eq!(percent(5, 0), None);
    }

    // provenance: derived by hand: 6780 millicores is 6.78 cores, 12000 is 12, 400 is 0.4;
    // 30303847 KiB is 28.9000 GiB (30303847 / 1048576), 48 GiB is "48".
    #[test]
    fn cores_and_gib_are_the_mocks_text() {
        assert_eq!(cores(6780), "6.78");
        assert_eq!(cores(12_000), "12");
        assert_eq!(cores(400), "0.4");
        assert_eq!(cores(0), "0");
        assert_eq!(gib(30_303_847 * 1024), "28.9");
        assert_eq!(gib(48 * (1 << 30)), "48");
        assert_eq!(gib(0), "0");
    }

    // provenance: rule A1: a count that was not counted is a word, never a number.
    #[test]
    fn an_uncounted_figure_is_a_word_and_a_partial_one_is_a_lower_bound() {
        let count = |state, have, of| Count {
            have,
            of,
            state,
            unmet: Vec::new(),
        };
        let loading = figure(&count(CountState::Loading, None, None));
        assert_eq!(
            (loading.value.as_str(), loading.is_number),
            ("Loading", false)
        );
        let forbidden = figure(&count(CountState::Forbidden, None, None));
        assert_eq!(forbidden.value, "Forbidden");
        let partial = figure(&count(CountState::Partial, Some(3), Some(4)));
        assert_eq!(partial.value, "3+ / 4+");
        let counted = figure(&count(CountState::Counted, Some(3), Some(4)));
        assert_eq!((counted.value.as_str(), counted.note), ("3 / 4", None));
    }
}
