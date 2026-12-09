//! The Pods list's hint bar: only the keys that act now (Wave 19 U24). The mock's `renderStatus`
//! override (`design/mock/index.html`, "U10, U24") gives the order and the words for each state;
//! the key caps are read from the keymap table, so a rebinding shows here too.

use crate::keymap::{Action, UxAction, all};

/// What the Pods list is doing, as far as its keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PodsState {
    /// The first read has not answered yet.
    Loading,
    /// The first read has had no answer for as long as the Pods screen waits before it says so.
    TimedOut,
    /// The list answered and holds no pods.
    Empty,
    /// The read failed: the connection is down.
    Disconnected,
    /// Rows, none selected.
    NoSelection,
    /// A row is selected. `shell` and `delete` say whether this context offers them (a protected
    /// context offers neither).
    Selected { shell: bool, delete: bool },
}

/// The key cap the keymap table gives `action`.
fn keys(action: Action) -> &'static str {
    all()
        .find(|b| b.action == action)
        .map_or("", |binding| binding.display)
}

/// The key that opens the namespace field in the list header (`shell::scope::ns_field`). It is
/// not a row of the keymap table, because the field takes it itself while nothing takes text.
const NAMESPACES_KEY: &str = "N";

/// The chips of the bar: `(keys, words)`, in the mock's order for the state. `N Namespaces` is
/// listed where the mock lists it (an empty list, rows with none selected): the Pods list has the
/// namespace field there and N opens it. The bar never offers what does nothing.
pub(super) fn pod_chips(state: PodsState) -> Vec<(&'static str, &'static str)> {
    let go_to = (keys(Action::OpenPalette), "Go to");
    let help = (keys(Action::OpenKeymap), "Keys");
    let rows = (keys(Action::Up), "Rows");
    let filter = (keys(Action::FocusFilter), "Filter");
    let reconnect = (keys(Action::Ux(UxAction::Refresh)), "Reconnect");
    let namespaces = (NAMESPACES_KEY, "Namespaces");
    match state {
        // No row to act on: the palette and the key list are all there is.
        PodsState::Loading => vec![go_to, help],
        // An empty list may be empty because of the scope, so the namespaces key leads.
        PodsState::Empty => vec![namespaces, go_to, help],
        PodsState::TimedOut => vec![reconnect, go_to, help],
        PodsState::Disconnected => vec![rows, reconnect, filter],
        PodsState::NoSelection => vec![rows, filter, namespaces, help],
        PodsState::Selected { shell, delete } => {
            let mut chips = vec![
                rows,
                (keys(Action::Open), "Expand"),
                (keys(Action::Back), "Close"),
                (keys(Action::OpenLogs), "Logs"),
            ];
            if shell {
                chips.push((keys(Action::OpenShell), "Shell"));
            }
            if delete {
                chips.push((keys(Action::DeleteSelected), "Delete"));
            }
            chips.push(filter);
            chips
        }
    }
}

/// The SRE agent's chips (Wave 34): on the issues list the mock's `KEYS.sre` (Rows, Open, Go to,
/// Keys); on an expanded issue its `KEYS.issue` (Esc back to the issues, Go to).
pub(super) fn sre_chips(issue_page: bool) -> Vec<(&'static str, &'static str)> {
    let go_to = (keys(Action::OpenPalette), "Go to");
    if issue_page {
        vec![(keys(Action::CloseDetail), "Back to issues"), go_to]
    } else {
        vec![
            (keys(Action::Up), "Rows"),
            (keys(Action::Open), "Open"),
            go_to,
            (keys(Action::OpenKeymap), "Keys"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived: design/mock/index.html line 1010, `KEYS.sre` is Rows, Open, Go to, Keys
    // and `KEYS.issue` is "Esc Back to issues", "Ctrl+K Go to".
    #[test]
    fn the_sre_agent_bars_are_the_mocks() {
        assert_eq!(
            sre_chips(false),
            [
                ("↑ ↓", "Rows"),
                ("Enter", "Open"),
                ("Ctrl+K", "Go to"),
                ("?", "Keys")
            ]
        );
        assert_eq!(
            sre_chips(true),
            [("Esc", "Back to issues"), ("Ctrl+K", "Go to")]
        );
    }

    fn words(state: PodsState) -> Vec<(&'static str, &'static str)> {
        pod_chips(state)
    }

    // provenance: derived from the mock's `renderStatus` override for U24 (design/mock/index.html,
    // "U10, U24"), one line per state. `N Namespaces` is listed in the empty and no-selection lines,
    // as the mock does: the namespace field of the list header opens on N.
    #[test]
    fn loading_offers_only_the_palette_and_the_key_list() {
        assert_eq!(
            words(PodsState::Loading),
            [("Ctrl+K", "Go to"), ("?", "Keys")]
        );
    }

    #[test]
    fn timed_out_leads_with_reconnect() {
        assert_eq!(
            words(PodsState::TimedOut),
            [("F5", "Reconnect"), ("Ctrl+K", "Go to"), ("?", "Keys")]
        );
    }

    #[test]
    fn empty_has_no_row_keys_and_leads_with_the_namespaces_key() {
        assert_eq!(
            words(PodsState::Empty),
            [("N", "Namespaces"), ("Ctrl+K", "Go to"), ("?", "Keys")]
        );
    }

    #[test]
    fn disconnected_offers_rows_reconnect_and_filter() {
        assert_eq!(
            words(PodsState::Disconnected),
            [("↑ ↓", "Rows"), ("F5", "Reconnect"), ("/", "Filter")]
        );
    }

    #[test]
    fn no_selection_has_no_open_logs_shell_or_delete() {
        assert_eq!(
            words(PodsState::NoSelection),
            [
                ("↑ ↓", "Rows"),
                ("/", "Filter"),
                ("N", "Namespaces"),
                ("?", "Keys")
            ]
        );
    }

    #[test]
    fn a_selection_lists_every_row_key_in_the_mocks_order() {
        assert_eq!(
            words(PodsState::Selected {
                shell: true,
                delete: true
            }),
            [
                ("↑ ↓", "Rows"),
                ("Enter", "Expand"),
                ("Esc", "Close"),
                ("L", "Logs"),
                ("S", "Shell"),
                ("Del", "Delete"),
                ("/", "Filter"),
            ]
        );
    }

    #[test]
    fn protected_drops_shell_and_delete() {
        assert_eq!(
            words(PodsState::Selected {
                shell: false,
                delete: false
            }),
            [
                ("↑ ↓", "Rows"),
                ("Enter", "Expand"),
                ("Esc", "Close"),
                ("L", "Logs"),
                ("/", "Filter"),
            ]
        );
    }
}
