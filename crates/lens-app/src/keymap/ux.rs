//! The UX recheck's bindings (`docs/plans/ux-recheck.md`), kept apart so the main table stays under
//! its size limit. They are read with the others through [`super::all`]. `C` opens the context
//! switcher (UXR-C3, the mock's `k==="c"`); `F5` refreshes or reconnects the open context
//! (UXR-F1, "Refresh (F5)").

use super::{Action, Binding, Group, Scope};
use egui::{Key, Modifiers};

/// What a UX recheck key asks for. The app decides how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UxAction {
    /// Open the context switcher.
    ContextSwitcher,
    /// Read the open context again: restart its watches.
    Refresh,
}

/// `C` and `F5`. Neither fires while a text field has the keyboard or a modal is open.
pub(super) const BINDINGS: &[Binding] = &[
    Binding::new(
        Scope::Go,
        Group::Go,
        Modifiers::NONE,
        Key::C,
        Action::Ux(UxAction::ContextSwitcher),
        "C",
        "Switch context",
    ),
    Binding::new(
        Scope::Go,
        Group::Go,
        Modifiers::NONE,
        Key::F5,
        Action::Ux(UxAction::Refresh),
        "F5",
        "Refresh or reconnect",
    ),
];
