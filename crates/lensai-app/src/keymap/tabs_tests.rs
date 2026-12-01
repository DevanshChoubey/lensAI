//! The tab keys' table. provenance: derived from the mock's `KEYMAP` (design/mock/index.html,
//! lines 2774 and 2775) and the UX recheck's UXR-T3 and UXR-K1 rows (docs/plans/ux-recheck.md).

use super::*;

fn keys_event(modifiers: Modifiers, key: Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Runs one frame with `events` and returns what the tab keys took.
fn take_with(events: Vec<egui::Event>, in_dock: bool) -> Vec<TabPress> {
    let mut h = egui_kittest::Harness::new_ui_state(
        move |ui, taken: &mut Vec<TabPress>| {
            taken.extend(take_tab_keys(ui.ctx(), in_dock));
        },
        Vec::new(),
    );
    h.input_mut().events.extend(events);
    h.step();
    h.state().clone()
}

#[test]
fn the_sections_are_the_mocks() {
    let words: Vec<Vec<(&str, &str)>> = SECTIONS
        .iter()
        .map(|s| s.rows.iter().map(|r| (r.display, r.label)).collect())
        .collect();
    assert_eq!(SECTIONS[0].title, "Tabs (not in the terminal)");
    assert_eq!(
        words[0],
        [
            ("Ctrl+W, Ctrl+F4", "Close tab"),
            ("Ctrl+Shift+T", "Reopen closed tab"),
            ("Ctrl+Tab, Ctrl+PgDn", "Next tab"),
            ("Ctrl+Shift+Tab, Ctrl+PgUp", "Previous tab"),
            ("Ctrl+1…8, Ctrl+9", "Tab N, last tab"),
            ("Ctrl+Shift+PgUp/PgDn", "Move tab"),
            ("Middle click", "Close tab"),
            ("Right click", "Tab menu"),
        ]
    );
    // Wave 19 U21 adds the Sidebar section between the tabs and the dock.
    assert_eq!(SECTIONS[1].title, "Sidebar");
    assert_eq!(
        words[1],
        [(
            "Ctrl+B",
            "Collapse the sidebar to icons, or show its labels"
        )]
    );
    assert_eq!(
        words[2],
        [
            ("Ctrl+Shift+W", "Close terminal tab (dock focused)"),
            ("Middle click", "Close terminal tab"),
        ]
    );
}

#[test]
fn no_two_presses_share_a_key() {
    let all: Vec<&Press> = SECTIONS
        .iter()
        .flat_map(|s| s.rows)
        .flat_map(|r| r.presses)
        .collect();
    for (i, a) in all.iter().enumerate() {
        for b in all.iter().skip(i.saturating_add(1)) {
            assert!(
                !(a.key == b.key && a.modifiers == b.modifiers),
                "{:?}",
                a.what
            );
        }
    }
}

// UXR-T3: Ctrl+9 is the last tab and Ctrl+3 the third; Ctrl+W is exact (Ctrl+Shift+W is the dock's).
#[test]
fn ctrl_digits_pick_tabs_and_ctrl_w_closes() {
    let taken = take_with(
        vec![
            keys_event(Modifiers::COMMAND, Key::Num3),
            keys_event(Modifiers::COMMAND, Key::Num9),
            keys_event(Modifiers::COMMAND, Key::W),
        ],
        false,
    );
    assert_eq!(
        taken,
        [
            TabPress::Tab(TabKey::Close),
            TabPress::Tab(TabKey::Pick(2)),
            TabPress::Tab(TabKey::Last),
        ]
    );
}

// "Tabs (not in the terminal)": with the dock focused, Ctrl+W is the shell's; Ctrl+Shift+W closes
// the terminal tab.
#[test]
fn in_the_dock_only_ctrl_shift_w_is_taken() {
    let ctrl_shift = Modifiers::COMMAND.plus(Modifiers::SHIFT);
    // The W is let go between the two presses, or egui counts the second as a repeat.
    let release = egui::Event::Key {
        key: Key::W,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    let taken = take_with(
        vec![
            keys_event(Modifiers::COMMAND, Key::W),
            release,
            keys_event(ctrl_shift, Key::W),
        ],
        true,
    );
    assert_eq!(taken, [TabPress::CloseDockTab]);
    let outside = take_with(vec![keys_event(ctrl_shift, Key::W)], false);
    assert_eq!(outside, Vec::new());
}
