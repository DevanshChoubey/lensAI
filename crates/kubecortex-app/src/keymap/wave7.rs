//! The Wave 7 bindings, kept apart so the main table stays under its size limit. They are read
//! with the others through [`super::all`]. `Ctrl+I` and `Ctrl+L` are rows of the mock's keyboard
//! map (`["Ctrl I","Assistant"]` and `["Ctrl L","Lock"]`); `Ctrl+,` opens Settings and is listed
//! so the `?` overlay shows every key that works.

use super::{Action, Binding, Group, Scope};
use egui::{Key, Modifiers};

/// The assistant panel, the lock and Settings. All work while a text field has the keyboard: they
/// are chords, and the lock must work wherever the cursor is.
pub(super) const BINDINGS: &[Binding] = &[
    Binding::new(
        Scope::Anywhere,
        Group::Anywhere,
        Modifiers::COMMAND,
        Key::I,
        Action::ToggleAssistant,
        "Ctrl+I",
        "Assistant",
    )
    .in_text(),
    Binding::new(
        Scope::Anywhere,
        Group::Anywhere,
        Modifiers::COMMAND,
        Key::L,
        Action::Lock,
        "Ctrl+L",
        "Lock",
    )
    .in_text(),
    Binding::new(
        Scope::Anywhere,
        Group::Anywhere,
        Modifiers::COMMAND,
        Key::Comma,
        Action::OpenSettings,
        "Ctrl+,",
        "Settings",
    )
    .in_text(),
];
