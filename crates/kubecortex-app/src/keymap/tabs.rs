//! The tab keys (UXR-T3) and the dock's close key (UXR-K1): the mock's keyboard map sections
//! "Tabs (not in the terminal)" and "Terminal dock" (`design/mock/index.html`, `KEYMAP`).
//!
//! They are their own small table, not rows of [`super::BINDINGS`], because they ask for the
//! shell's [`TabKey`] and the dock rather than an [`super::Action`] the screens match on. The one
//! table here is still read both ways: [`take_tab_keys`] consumes the keys and the `?` overlay
//! draws [`SECTIONS`], so no key is handled in one place and described in another. They are
//! chords, so they work while a text field has the keyboard; while the terminal has it the tab
//! keys are left alone (the shell in it keeps `Ctrl+W`) and only `Ctrl+Shift+W` is taken.

use super::{modal_open, pressed};
use crate::shell::TabKey;
use egui::{Context, Key, Modifiers};

/// What a tab key asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabPress {
    /// A key of the tab bar, for the shell.
    Tab(TabKey),
    /// Close the dock's selected terminal tab (`Ctrl+Shift+W`, the dock has the keyboard).
    CloseDockTab,
}

/// One key of the table.
#[derive(Debug, Clone, Copy)]
struct Press {
    modifiers: Modifiers,
    key: Key,
    what: TabPress,
}

/// One row of an overlay section: the keys as written and what they do. Its presses (none for a
/// mouse row) are the keys that row stands for.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    /// How the keys are written ("Ctrl+W, Ctrl+F4").
    pub display: &'static str,
    /// What it does.
    pub label: &'static str,
    presses: &'static [Press],
}

/// A section of the overlay: a heading and its rows.
#[derive(Debug, Clone, Copy)]
pub struct Section {
    /// The heading.
    pub title: &'static str,
    /// The rows, in the mock's order.
    pub rows: &'static [Row],
}

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

const fn tab(modifiers: Modifiers, key: Key, what: TabKey) -> Press {
    Press {
        modifiers,
        key,
        what: TabPress::Tab(what),
    }
}

const fn row(display: &'static str, label: &'static str, presses: &'static [Press]) -> Row {
    Row {
        display,
        label,
        presses,
    }
}

/// The tab bar's keys, then the dock's.
pub const SECTIONS: &[Section] = &[
    Section {
        title: "Tabs (not in the terminal)",
        rows: &[
            row(
                "Ctrl+W, Ctrl+F4",
                "Close tab",
                &[
                    tab(CTRL, Key::W, TabKey::Close),
                    tab(CTRL, Key::F4, TabKey::Close),
                ],
            ),
            row(
                "Ctrl+Shift+T",
                "Reopen closed tab",
                &[tab(CTRL_SHIFT, Key::T, TabKey::Reopen)],
            ),
            row(
                "Ctrl+Tab, Ctrl+PgDn",
                "Next tab",
                &[
                    tab(CTRL, Key::Tab, TabKey::Next),
                    tab(CTRL, Key::PageDown, TabKey::Next),
                ],
            ),
            row(
                "Ctrl+Shift+Tab, Ctrl+PgUp",
                "Previous tab",
                &[
                    tab(CTRL_SHIFT, Key::Tab, TabKey::Previous),
                    tab(CTRL, Key::PageUp, TabKey::Previous),
                ],
            ),
            row(
                "Ctrl+1…8, Ctrl+9",
                "Tab N, last tab",
                &[
                    tab(CTRL, Key::Num1, TabKey::Pick(0)),
                    tab(CTRL, Key::Num2, TabKey::Pick(1)),
                    tab(CTRL, Key::Num3, TabKey::Pick(2)),
                    tab(CTRL, Key::Num4, TabKey::Pick(3)),
                    tab(CTRL, Key::Num5, TabKey::Pick(4)),
                    tab(CTRL, Key::Num6, TabKey::Pick(5)),
                    tab(CTRL, Key::Num7, TabKey::Pick(6)),
                    tab(CTRL, Key::Num8, TabKey::Pick(7)),
                    tab(CTRL, Key::Num9, TabKey::Last),
                ],
            ),
            row(
                "Ctrl+Shift+PgUp/PgDn",
                "Move tab",
                &[
                    tab(CTRL_SHIFT, Key::PageUp, TabKey::MoveLeft),
                    tab(CTRL_SHIFT, Key::PageDown, TabKey::MoveRight),
                ],
            ),
            row("Middle click", "Close tab", &[]),
            row("Right click", "Tab menu", &[]),
        ],
    },
    Section {
        title: "Sidebar",
        rows: &[row(
            "Ctrl+B",
            "Collapse the sidebar to icons, or show its labels",
            &[tab(CTRL, Key::B, TabKey::ToggleSidebar)],
        )],
    },
    Section {
        title: "Terminal dock",
        rows: &[
            row(
                "Ctrl+Shift+W",
                "Close terminal tab (dock focused)",
                &[Press {
                    modifiers: CTRL_SHIFT,
                    key: Key::W,
                    what: TabPress::CloseDockTab,
                }],
            ),
            row("Middle click", "Close terminal tab", &[]),
        ],
    },
];

/// Consumes this frame's presses of the tab keys and returns what they ask for, one per press.
/// `in_dock` is whether the terminal dock has the keyboard: then only the dock's key is taken.
/// Nothing is taken while a modal is open.
pub fn take_tab_keys(ctx: &Context, in_dock: bool) -> Vec<TabPress> {
    if modal_open(ctx) {
        return Vec::new();
    }
    let wanted = |what: TabPress| matches!(what, TabPress::CloseDockTab) == in_dock;
    ctx.input_mut(|input| {
        let mut taken = Vec::new();
        let presses = SECTIONS.iter().flat_map(|s| s.rows).flat_map(|r| r.presses);
        for press in presses.filter(|p| wanted(p.what)) {
            input.events.retain(|event| {
                let hit = pressed(event, press.key, press.modifiers, false);
                if hit {
                    taken.push(press.what);
                }
                !hit
            });
        }
        taken
    })
}

#[cfg(test)]
#[path = "tabs_tests.rs"]
mod tests;
