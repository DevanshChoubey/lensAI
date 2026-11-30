//! The table itself. provenance: derived from the wave-3 plan task O (one table feeds dispatch,
//! the overlay and the hint bar) and `design/mock/index.html` (`.keymap`).

use super::{BINDINGS, Group, HintOn, hints, listed};

#[test]
fn no_two_bindings_in_one_scope_share_a_key() {
    for (i, a) in BINDINGS.iter().enumerate() {
        for b in &BINDINGS[i + 1..] {
            assert!(
                !(a.scope == b.scope && a.key == b.key && a.modifiers == b.modifiers),
                "{} and {} share a key in one scope",
                a.label,
                b.label
            );
        }
    }
}

#[test]
fn every_group_lists_something_and_every_listed_binding_has_words() {
    for group in Group::ALL {
        assert!(listed(group).next().is_some(), "{} is empty", group.title());
    }
    assert!(listed_all().all(|b| !b.label.is_empty() && !b.display.is_empty()));
}

fn listed_all() -> impl Iterator<Item = &'static super::Binding> {
    Group::ALL.into_iter().flat_map(listed)
}

#[test]
fn the_hint_bar_differs_between_home_pods_and_detail() {
    let words = |on| hints(on).map(|b| b.word(on)).collect::<Vec<_>>();
    assert_ne!(words(HintOn::Home), words(HintOn::Pods));
    assert_ne!(words(HintOn::Pods), words(HintOn::Detail));
}

#[test]
fn the_lists_column_follows_the_mocks_order() {
    // derived: `openKeymap` in design/mock/index.html lists Rows, Open, Filter, Logs, YAML, Delete
    // (confirms). Changed in the Wave 5 close-out (docs/interface-requests.md, keymap rows): Edit
    // YAML (Y), Shell (S) and the Edit YAML screen's Dry run (Ctrl+Enter) and Apply
    // (Ctrl+Shift+Enter) all work, so the overlay lists them after the mock's six rows, in the
    // order the Wave 5 table declares them. They are not in the mock's map; the coordinator asked
    // for every working key to be listed.
    let words: Vec<_> = listed(Group::Lists).map(|b| b.label).collect();
    assert_eq!(
        words,
        [
            "Rows",
            "Open",
            "Filter",
            "Logs",
            "YAML",
            "Delete (confirms)",
            "Edit YAML",
            "Shell",
            "Dry run",
            "Apply"
        ]
    );
}

#[test]
fn the_bar_ends_with_filter() {
    // derived: the approved W14 mock's `KEYS.pods` ends with ["/","Filter"]: the key now goes to
    // the list filter in the header. This test asserted "Search" before that change.
    let words: Vec<_> = hints(HintOn::Pods).map(|b| b.word(HintOn::Pods)).collect();
    assert_eq!(words.last(), Some(&"Filter"));
}

use super::{Action, Scope};

#[test]
fn deployments_and_nodes_have_the_list_keys_and_no_more() {
    // derived: wave-3 close-out item 3 (Up, Down, Open, FocusFilter, CloseDetail per screen).
    for scope in [Scope::Deployments, Scope::Nodes, Scope::Kinds] {
        let mut actions: Vec<_> = BINDINGS
            .iter()
            .filter(|b| b.scope == scope)
            .map(|b| b.action)
            .collect();
        actions.sort_by_key(|a| format!("{a:?}"));
        let mut want = vec![
            Action::Up,
            Action::Down,
            Action::Open,
            Action::FocusFilter,
            Action::CloseDetail,
        ];
        want.sort_by_key(|a| format!("{a:?}"));
        assert_eq!(actions, want, "{scope:?}");
        assert!(
            BINDINGS
                .iter()
                .filter(|b| b.scope == scope)
                .all(|b| !b.in_text),
            "{scope:?} keys must wait for a text field"
        );
    }
}

#[test]
fn every_list_binding_is_shown_on_the_overlay_by_a_row_with_the_same_words() {
    // The overlay lists a shared row once (`merged` hides the twins), so each hidden binding of
    // Deployments and Nodes must have a listed one with the same key cap and label.
    for binding in BINDINGS
        .iter()
        .filter(|b| matches!(b.scope, Scope::Deployments | Scope::Nodes | Scope::Kinds))
    {
        assert!(
            listed_all().any(|l| l.display == binding.display && l.label == binding.label),
            "{} / {} has no listed row",
            binding.display,
            binding.label
        );
    }
}

#[test]
fn the_list_screens_hint_bars_end_with_filter_or_search_and_offer_close() {
    // derived: W14 approved mock: `/` focuses the header's list filter, so the Deployments and
    // Nodes bars say "Filter" (they said "Search"). The Kinds bar is shared with Custom
    // resources, which keep their own search box, so it still says "Search".
    for on in [HintOn::Deployments, HintOn::Nodes, HintOn::Kinds] {
        let words: Vec<_> = hints(on).map(|b| b.word(on)).collect();
        let last = if on == HintOn::Kinds {
            "Search"
        } else {
            "Filter"
        };
        assert_eq!(words.last(), Some(&last), "{on:?}");
        // Custom resources, which share the Kinds bar, keep their own split and say "Open".
        let enter = if on == HintOn::Kinds {
            "Open"
        } else {
            "Expand"
        };
        // derived: the mock's key hints for a list with a side pane: Enter is "Expand" (the pane
        // is already open by the click), Esc is "Close" (design/mock/NOTES.md, Object side pane).
        for want in ["Rows", enter, "Close"] {
            assert!(words.contains(&want), "{on:?} lacks {want}");
        }
        assert_ne!(
            words,
            hints(HintOn::Home)
                .map(|b| b.word(HintOn::Home))
                .collect::<Vec<_>>()
        );
    }
}
