//! Building the shell's [`ContextView`]s from the listed contexts in one place, so the app and the
//! tests name, colour and label them the same way. Every name, letter, colour slot and rail label
//! is worked out in `lens-core` (rule C5); this only puts them together.

use super::{ContextView, RailStatus};
use lens_core::ContextInfo;

/// The views of `infos`, in order. `extra` gives each context's protected flag and ring status.
pub fn context_views_of(
    infos: &[ContextInfo],
    extra: impl Fn(&ContextInfo) -> (bool, RailStatus),
) -> Vec<ContextView> {
    let displays: Vec<_> = infos.iter().map(|info| info.display(None)).collect();
    let slots = lens_core::assign_color_slots(&displays);
    infos
        .iter()
        .zip(displays)
        .zip(slots)
        .map(|((info, display), slot)| {
            let (protected, status) = extra(info);
            ContextView::from_display(info, display, slot, protected, status)
        })
        .collect()
}
