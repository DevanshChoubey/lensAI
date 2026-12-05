//! Building the shell's [`ContextView`]s from the listed contexts in one place, so the app and the
//! tests name, colour and label them the same way. Every name, letter, colour slot and rail label
//! is worked out in `kubecortex-core` (rule C5); this only puts them together.

use super::{ContextView, RailStatus};
use kubecortex_core::ContextInfo;

/// The views of `infos`, in order. `extra` gives each context's protected flag and ring status.
pub fn context_views_of(
    infos: &[ContextInfo],
    extra: impl Fn(&ContextInfo) -> (bool, RailStatus),
) -> Vec<ContextView> {
    let displays: Vec<_> = infos.iter().map(|info| info.display(None)).collect();
    let slots = kubecortex_core::assign_color_slots(&displays);
    let labels = kubecortex_core::assign_rail_labels(&displays);
    infos
        .iter()
        .zip(displays)
        .zip(slots)
        .zip(labels)
        .map(|(((info, display), slot), label)| {
            let (protected, status) = extra(info);
            let mut view = ContextView::from_display(info, display, slot, protected, status);
            view.rail = label.label;
            view.short = label.initials;
            view
        })
        .collect()
}
