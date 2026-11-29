//! Tones and readiness words for nodes (rule C5: the engine decides, the screen paints).

use lens_core::{Readiness, Tone};

/// The tone of `ready` out of `total`: all ready is `Ok`, none ready out of some is `Bad`, some
/// but not all is `Warn`, and nothing wanted (a workload scaled to zero, a Service with no
/// endpoints) is `Idle`, like the Deployments list's rule for 0 of 0.
///
/// This is the documented rule of `TopologyNode::tone` in `lens-core`. The mock paints 1 of 3
/// Bad but 1 of 2 Warn, and the plan's prose and the Deployments list say any shortfall is Bad;
/// no one rule gives all three, so the mismatch is an interface request, not a threshold here.
pub(super) fn counts_tone(ready: u32, total: u32) -> Tone {
    if total == 0 {
        Tone::Idle
    } else if ready >= total {
        Tone::Ok
    } else if ready == 0 {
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
        // provenance: derived from the doc of `TopologyNode::tone` in lens-core ("Bad when fewer
        // are ready than wanted and none are, Warn when partly ready, Ok when all, Idle when
        // not checked") and the Deployments list's `ready_tone` (0 of 0 is Idle).
        assert_eq!(counts_tone(3, 3), Tone::Ok);
        assert_eq!(
            counts_tone(4, 3),
            Tone::Ok,
            "a surge above the wanted count is ready"
        );
        assert_eq!(counts_tone(0, 3), Tone::Bad);
        assert_eq!(counts_tone(1, 3), Tone::Warn);
        assert_eq!(counts_tone(1, 2), Tone::Warn);
        assert_eq!(counts_tone(0, 0), Tone::Idle);
        assert!(is_not_ready(Tone::Bad) && is_not_ready(Tone::Warn));
        assert!(!is_not_ready(Tone::Ok) && !is_not_ready(Tone::Idle));
    }
}
