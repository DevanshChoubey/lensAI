//! How wide each tab is drawn (UXR-T2): the mock's `.tabs .tab{flex:0 1 auto;min-width:112px;
//! max-width:220px}` with pinned tabs at their own width (`.tab.pinned{flex:none}`).
//!
//! An unpinned tab is as wide as its label needs, between [`MIN_TAB`] and [`MAX_TAB`]. When the
//! tabs do not fit, the widest shrink first, down to [`MIN_TAB`]. Past that the strip overflows:
//! it scrolls, with chevrons and the All tabs button beside it.

/// The narrowest an unpinned tab gets before the strip scrolls (`min-width:112px`).
pub(crate) const MIN_TAB: f32 = 112.0;
/// The widest an unpinned tab gets (`max-width:220px`).
pub(crate) const MAX_TAB: f32 = 220.0;
/// The narrowest a tab gets inside a context's group before the strip scrolls (Wave 21 X6, the
/// mock's `.tabs .tgrp .tab{min-width:78px}`).
pub(crate) const GROUP_MIN_TAB: f32 = 78.0;
/// The widest a tab gets inside a context's group (`max-width:170px`).
pub(crate) const GROUP_MAX_TAB: f32 = 170.0;

/// The widths to draw, and whether the strip overflows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fit {
    /// One width per tab, in strip order.
    pub(crate) widths: Vec<f32>,
    /// True when the tabs are wider than the strip even at [`MIN_TAB`].
    pub(crate) overflow: bool,
}

/// A count as points: tab counts are small, and a count past `u16::MAX` is held there.
fn points(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

/// Fits tabs whose labels need `natural` points (and are `pinned` or not) into `room` points,
/// with `gap` between neighbours.
#[cfg(test)]
pub(crate) fn fit(natural: &[(f32, bool)], room: f32, gap: f32) -> Fit {
    fit_between(natural, room, gap, (MIN_TAB, MAX_TAB))
}

/// [`fit`] with the narrowest and widest an unpinned tab gets given: a context's group uses
/// [`GROUP_MIN_TAB`] and [`GROUP_MAX_TAB`].
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn fit_between(
    natural: &[(f32, bool)],
    room: f32,
    gap: f32,
    (min, max): (f32, f32),
) -> Fit {
    let gaps = gap * points(natural.len().saturating_sub(1));
    let pinned: f32 = natural.iter().filter(|(_, p)| *p).map(|(w, _)| *w).sum();
    let wanted: Vec<f32> = natural
        .iter()
        .map(|(w, p)| if *p { *w } else { w.clamp(min, max) })
        .collect();
    let total: f32 = wanted.iter().sum::<f32>() + gaps;
    if total <= room {
        return Fit {
            widths: wanted,
            overflow: false,
        };
    }
    let mut unpinned: Vec<f32> = natural
        .iter()
        .zip(&wanted)
        .filter(|((_, p), _)| !*p)
        .map(|(_, w)| *w)
        .collect();
    unpinned.sort_by(f32::total_cmp);
    let cap = water_level(&unpinned, room - pinned - gaps);
    let overflow = cap < min;
    let cap = cap.max(min);
    let widths = natural
        .iter()
        .zip(wanted)
        .map(|((_, p), w)| if *p { w } else { w.min(cap) })
        .collect();
    Fit { widths, overflow }
}

/// The cap `c` such that the `sorted` widths, each cut to at most `c`, add up to `room`.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn water_level(sorted: &[f32], room: f32) -> f32 {
    let mut left = room;
    let mut count = sorted.len();
    for width in sorted {
        if count == 0 {
            break;
        }
        let share = left / points(count);
        if *width > share {
            return share;
        }
        left -= width;
        count = count.saturating_sub(1);
    }
    f32::INFINITY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(clippy::float_arithmetic, reason = "a difference of points (rule A8)")]
    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    // derived: three labels of 80, 150 and 300 points get 112 (raised to the minimum), 150 and 220
    // (cut to the maximum): 482 plus two 2-point gaps is 486, inside 600, so nothing shrinks.
    #[test]
    fn tabs_sit_between_the_minimum_and_maximum_width() {
        let f = fit(&[(80.0, false), (150.0, false), (300.0, false)], 600.0, 2.0);
        assert_eq!(f.widths, vec![112.0, 150.0, 220.0]);
        assert!(!f.overflow);
    }

    // derived: in 400 points less 4 of gaps there are 396 for 112, 150 and 220. Sorted, 112 is
    // under 396/3 = 132, so it stays; 284 is left for two, 142 each, and both 150 and 220 are over
    // it, so the cap is 142: 112 + 142 + 142 = 396.
    #[test]
    fn the_widest_tabs_shrink_first() {
        let f = fit(&[(80.0, false), (150.0, false), (300.0, false)], 400.0, 2.0);
        assert!(close(f.widths[0], 112.0));
        assert!(close(f.widths[1], 142.0));
        assert!(close(f.widths[2], 142.0));
        assert!(!f.overflow);
    }

    // derived: five tabs at the 112 minimum are 560 plus 8 of gaps; 400 points cannot hold them,
    // so each is 112 and the strip overflows (it scrolls, with chevrons).
    #[test]
    fn past_the_minimum_the_strip_overflows() {
        let f = fit(&[(150.0, false); 5], 400.0, 2.0);
        assert_eq!(f.widths, vec![112.0; 5]);
        assert!(f.overflow);
    }

    // derived (Wave 21 X6, mock `.tabs .tgrp .tab{min-width:78px;max-width:170px}`): inside a
    // group the labels 60, 150 and 300 get 78 (raised), 150 and 170 (cut): 398 plus 4 of gaps is
    // 402, inside 500, so nothing shrinks.
    #[test]
    fn a_group_tab_sits_between_78_and_170() {
        let f = fit_between(
            &[(60.0, false), (150.0, false), (300.0, false)],
            500.0,
            2.0,
            (GROUP_MIN_TAB, GROUP_MAX_TAB),
        );
        assert_eq!(f.widths, vec![78.0, 150.0, 170.0]);
        assert!(!f.overflow);
    }

    // derived: five group tabs at the 78 minimum are 390 plus 8 of gaps. 400 points hold them
    // (the strip would overflow at the old 112 minimum: 560), and 300 points do not.
    #[test]
    fn group_tabs_shrink_to_78_before_the_strip_overflows() {
        let tabs = [(150.0, false); 5];
        let range = (GROUP_MIN_TAB, GROUP_MAX_TAB);
        let roomy = fit_between(&tabs, 400.0, 2.0, range);
        assert!(!roomy.overflow);
        assert!(roomy.widths.iter().all(|w| *w >= 78.0));
        assert!(fit(&tabs, 400.0, 2.0).overflow);
        let tight = fit_between(&tabs, 300.0, 2.0, range);
        assert!(tight.overflow);
        assert_eq!(tight.widths, vec![78.0; 5]);
    }

    // derived: a pinned tab keeps its own width (`flex:none`), 90 here, below the minimum; the 300
    // label is cut to 220.
    #[test]
    fn a_pinned_tab_keeps_its_width() {
        let f = fit(&[(90.0, true), (300.0, false)], 1000.0, 2.0);
        assert_eq!(f.widths, vec![90.0, 220.0]);
    }
}
