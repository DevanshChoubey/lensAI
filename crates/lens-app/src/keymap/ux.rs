//! The UX recheck's bindings (`docs/plans/ux-recheck.md`), kept apart so the main table stays under
//! its size limit. They are read with the others through [`super::all`]. `C` opens the context
//! switcher (UXR-C3, the mock's `k==="c"`); `F5` refreshes or reconnects the open context
//! (UXR-F1, "Refresh (F5)"); `Ctrl+=`, `Ctrl+-` and `Ctrl+0` zoom the Topology canvas (UXR-O1). The
//! Topology screen takes those itself, before egui's own GUI zoom sees them, so the window's zoom
//! never changes on that screen.

use super::{Action, Binding, Group, Scope};
use egui::{Key, Modifiers};

/// What a UX recheck key asks for. The app decides how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UxAction {
    /// Open the context switcher.
    ContextSwitcher,
    /// Read the open context again: restart its watches.
    Refresh,
    /// Zoom the Topology canvas in one step.
    ZoomIn,
    /// Zoom the Topology canvas out one step.
    ZoomOut,
    /// Fit the Topology graph to its pane (100%).
    ZoomFit,
}

/// `C`, `F5` and the Topology zoom keys (listed in the Go column; the Lists column is pinned to the
/// mock's order). None fires while a text field has the keyboard or a modal
/// is open. `Ctrl+Shift+=` (`+`) zooms in as well and shares the `Ctrl+=` row.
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
    Binding::new(
        Scope::Topology,
        Group::Go,
        Modifiers::COMMAND,
        Key::Equals,
        Action::Ux(UxAction::ZoomIn),
        "Ctrl+=",
        "Topology: zoom in",
    ),
    Binding::new(
        Scope::Topology,
        Group::Go,
        Modifiers::COMMAND.plus(Modifiers::SHIFT),
        Key::Plus,
        Action::Ux(UxAction::ZoomIn),
        "Ctrl++",
        "Topology: zoom in",
    )
    .merged(),
    Binding::new(
        Scope::Topology,
        Group::Go,
        Modifiers::COMMAND,
        Key::Minus,
        Action::Ux(UxAction::ZoomOut),
        "Ctrl+-",
        "Topology: zoom out",
    ),
    Binding::new(
        Scope::Topology,
        Group::Go,
        Modifiers::COMMAND,
        Key::Num0,
        Action::Ux(UxAction::ZoomFit),
        "Ctrl+0",
        "Topology: fit",
    ),
];
