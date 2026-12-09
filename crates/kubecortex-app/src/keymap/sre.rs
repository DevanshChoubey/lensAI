//! The SRE agent's bindings (Wave 34), kept apart so the main table stays under its size limit.
//! They are read with the others through [`super::all`].
//!
//! provenance: derived: `design/mock/NOTES.md` keyboard map (`W` "SRE agent (on the Logs screen `W`
//! stays wrap)"; `Esc` "Close one thing per press: overlay, then the expanded page back to list
//! and pane, then the pane") and `docs/plans/wave-34.md`.

use super::{Action, Binding, Group, Scope};
use crate::shell::NavItem;
use egui::{Key, Modifiers};

/// `W` opens the SRE agent (its own scope, which the app leaves out while logs are on screen, where
/// `W` wraps lines); the issues list takes the row keys, Enter and Esc. The list keys share the
/// Pods rows' words on the overlay, so they are `merged`.
pub(super) const BINDINGS: &[Binding] = &[
    Binding::new(
        Scope::SreGo,
        Group::Go,
        Modifiers::NONE,
        Key::W,
        Action::Go(NavItem::SreAgent),
        "W",
        "SRE agent",
    ),
    Binding::new(
        Scope::Sre,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowUp,
        Action::Up,
        "↑ ↓",
        "Rows",
    )
    .merged()
    .repeats(),
    Binding::new(
        Scope::Sre,
        Group::Lists,
        Modifiers::NONE,
        Key::ArrowDown,
        Action::Down,
        "↑ ↓",
        "Rows",
    )
    .merged()
    .repeats(),
    Binding::new(
        Scope::Sre,
        Group::Lists,
        Modifiers::NONE,
        Key::Enter,
        Action::Open,
        "Enter",
        "Open",
    )
    .merged(),
    Binding::new(
        Scope::Sre,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Escape,
        Action::CloseDetail,
        "Esc",
        "Close, one thing per press",
    )
    .merged(),
];
