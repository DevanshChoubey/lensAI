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
    let words = |on| hints(on).map(|b| b.short).collect::<Vec<_>>();
    assert_ne!(words(HintOn::Home), words(HintOn::Pods));
    assert_ne!(words(HintOn::Pods), words(HintOn::Detail));
}

#[test]
fn the_lists_column_follows_the_mocks_order() {
    // derived: `openKeymap` in design/mock/index.html lists Rows, Open, Filter, Logs, YAML, Delete
    // (confirms); Select row and Shell are left out until they exist.
    let words: Vec<_> = listed(Group::Lists).map(|b| b.label).collect();
    assert_eq!(
        words,
        [
            "Rows",
            "Open",
            "Filter",
            "Logs",
            "YAML",
            "Delete (confirms)"
        ]
    );
}

#[test]
fn the_bar_ends_with_search() {
    let words: Vec<_> = hints(HintOn::Pods).map(|b| b.short).collect();
    assert_eq!(words.last(), Some(&"Search"));
}
