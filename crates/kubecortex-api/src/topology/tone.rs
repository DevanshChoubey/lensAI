//! Tones and readiness words for nodes (rule C5: the engine decides, the screen paints).

use kubecortex_core::{Readiness, Tone};

/// The tone of `ready` out of `total`: all ready is `Ok`; at least half but not all is `Warn`;
/// fewer than half (none included) is `Bad`; and nothing wanted (a workload scaled to zero, a
/// Service with no endpoints) is `Idle`, like the Deployments list's rule for 0 of 0.
///
/// This is the documented rule of `TopologyNode::tone` in `kubecortex-core`. It is the one rule that
/// fits the mock's `TOPO`: fraud-score at 1 of 2 is amber (exactly half) and payments-gateway at
/// 1 of 3 is red (under half).
pub(super) fn counts_tone(ready: u32, total: u32) -> Tone {
    if total == 0 {
        Tone::Idle
    } else if ready >= total {
        Tone::Ok
    } else if u64::from(ready) * 2 < u64::from(total) {
        Tone::Bad
    } else {
        Tone::Warn
    }
}

/// The readiness of a node with counts, and its tone.
pub(super) fn counted(ready: u32, total: u32) -> (Readiness, Tone) {
    (
        Readiness::Counts { ready, total },
        counts_tone(ready, total),
    )
}

/// Whether a tone means "not fully ready" for the cap and its notice.
pub(super) fn is_not_ready(tone: Tone) -> bool {
    match tone {
        Tone::Bad | Tone::Warn => true,
        Tone::Ok | Tone::Idle => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tones_follow_the_documented_rule() {
        // provenance: derived from the mock's `TOPO` (design/mock/index.html): fraud-score 1 of 2
        // is `c:"warn"`, payments-gateway 1 of 3 is `c:"bad"`, so the rule is Bad under half
        // ready, Warn from half up to all, Ok when all; the Deployments list's `ready_tone`
        // gives 0 of 0 Idle. Half of 4 (2 of 4) is Warn and 3 of 7 (under half) is Bad by the
        // same rule, worked out by hand.
        assert_eq!(counts_tone(3, 3), Tone::Ok);
        assert_eq!(
            counts_tone(4, 3),
            Tone::Ok,
            "a surge above the wanted count is ready"
        );
        assert_eq!(counts_tone(0, 3), Tone::Bad);
        assert_eq!(counts_tone(1, 3), Tone::Bad);
        assert_eq!(counts_tone(1, 2), Tone::Warn);
        assert_eq!(counts_tone(2, 4), Tone::Warn);
        assert_eq!(counts_tone(3, 7), Tone::Bad);
        assert_eq!(counts_tone(4, 7), Tone::Warn);
        assert_eq!(counts_tone(u32::MAX - 1, u32::MAX), Tone::Warn);
        assert_eq!(counts_tone(0, 0), Tone::Idle);
        assert!(is_not_ready(Tone::Bad) && is_not_ready(Tone::Warn));
        assert!(!is_not_ready(Tone::Ok) && !is_not_ready(Tone::Idle));
    }
}
