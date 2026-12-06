//! The Wave 5 bindings, kept apart so the main table stays under its size limit. They are read
//! with the others through [`super::all`].

use super::{Action, Binding, Group, Scope};
use crate::shell::NavItem;
use egui::{Key, Modifiers};

/// `Ctrl+J` (terminal dock) and `F` (Port forwards) are rows of the mock's keyboard map. `Y` (Edit
/// YAML), `S` (Shell) and the editor's Ctrl+Enter and Ctrl+Shift+Enter are not rows of the mock's
/// map; they are listed anyway so the `?` overlay shows every key that works. The editor's `Esc`
/// shares the Close row.
pub(super) const BINDINGS: &[Binding] = &[
    Binding::new(
        Scope::Anywhere,
        Group::Anywhere,
        Modifiers::COMMAND,
        Key::J,
        Action::ToggleDock,
        "Ctrl+J",
        "Terminal dock",
    )
    .in_text(),
    Binding::new(
        Scope::Go,
        Group::Go,
        Modifiers::NONE,
        Key::F,
        Action::Go(NavItem::PortForwards),
        "F",
        "Port forwards",
    ),
    Binding::new(
        Scope::EditYaml,
        Group::Lists,
        Modifiers::NONE,
        Key::Y,
        Action::EditYaml,
        "Y",
        "Edit YAML",
    ),
    Binding::new(
        Scope::Shell,
        Group::Lists,
        Modifiers::NONE,
        Key::S,
        Action::OpenShell,
        "S",
        "Shell",
    ),
    Binding::new(
        Scope::Editor,
        Group::Lists,
        Modifiers::COMMAND,
        Key::Enter,
        Action::DryRun,
        "Ctrl+Enter",
        "Dry run",
    )
    .in_text(),
    Binding::new(
        Scope::Editor,
        Group::Lists,
        Modifiers::COMMAND.plus(Modifiers::SHIFT),
        Key::Enter,
        Action::ApplyEdit,
        "Ctrl+Shift+Enter",
        "Apply",
    )
    .in_text(),
    Binding::new(
        Scope::Editor,
        Group::Anywhere,
        Modifiers::NONE,
        Key::Escape,
        Action::CloseEditor,
        "Esc",
        "Close",
    )
    .merged()
    .in_text(),
];

#[cfg(test)]
mod tests {
    use super::super::{Binding, all};
    use super::{Action, BINDINGS, Group, Scope};

    fn same_key(a: &Binding, b: &Binding) -> bool {
        a.scope == b.scope && a.key == b.key && a.modifiers == b.modifiers
    }

    #[test]
    fn no_two_bindings_of_the_whole_table_share_a_key_in_one_scope() {
        // derived: the table is read as one; the Wave 5 rows must not shadow an older row.
        let every: Vec<&Binding> = all().collect();
        for (i, a) in every.iter().enumerate() {
            for b in every.iter().skip(i + 1) {
                assert!(!same_key(a, b), "{} and {} share a key", a.label, b.label);
            }
        }
    }

    #[test]
    fn the_overlay_lists_the_dock_and_port_forwards_rows_of_the_mock() {
        // derived: `openKeymap` in design/mock/index.html lists `Ctrl+J Terminal dock` under
        // Anywhere and `F Port forwards` under Go.
        let anywhere: Vec<_> = super::super::listed(Group::Anywhere)
            .map(|b| (b.display, b.label))
            .collect();
        assert!(anywhere.contains(&("Ctrl+J", "Terminal dock")));
        let go: Vec<_> = super::super::listed(Group::Go)
            .map(|b| (b.display, b.label))
            .collect();
        assert!(go.contains(&("F", "Port forwards")));
    }

    #[test]
    fn edit_yaml_and_the_editors_escape_wait_for_a_text_field() {
        // derived: a letter typed in a filter must not open an editor (the keymap's rule for
        // keys without a modifier); Esc closes the editor even from a text field.
        let y = BINDINGS.iter().find(|b| b.action == Action::EditYaml);
        let esc = BINDINGS.iter().find(|b| b.action == Action::CloseEditor);
        assert_eq!(
            y.map(|b| (b.scope, b.in_text)),
            Some((Scope::EditYaml, false))
        );
        assert_eq!(
            esc.map(|b| (b.scope, b.in_text)),
            Some((Scope::Editor, true))
        );
    }
}
