//! The terminal's screen model (rule D5): bytes in, a grid of cells out. Terminal output is
//! untrusted input, so screens draw from this grid and never interpret bytes as markup.
//!
//! **Step 0 skeleton.** The public interface below is frozen so the dock and the Terminals
//! screen can be written against it. The parser is task X's (`vte`, or a hand-written one if the
//! owner declines the dependency). Until then [`TermGrid::feed`] drops every byte and counts it
//! as ignored, and [`TermGrid::unsupported`] says so, so a screen shows "not wired yet" instead
//! of a blank terminal that looks like a quiet shell (rule A1).

use crate::TermSize;
use serde::{Deserialize, Serialize};

/// A colour of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TermColor {
    /// The terminal's own foreground or background.
    Default,
    /// One of the 256 indexed colours (0 to 15 are the ANSI 16).
    Indexed(u8),
    /// A 24-bit colour.
    Rgb(u8, u8, u8),
}

/// The text attributes of a cell, as bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermAttrs(u8);

impl TermAttrs {
    /// No attributes.
    pub const NONE: Self = Self(0);
    /// Bold.
    pub const BOLD: Self = Self(1);
    /// Italic.
    pub const ITALIC: Self = Self(2);
    /// Underlined.
    pub const UNDERLINE: Self = Self(4);
    /// Foreground and background swapped.
    pub const INVERSE: Self = Self(8);

    /// Both sets of attributes.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every attribute of `other` is set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// One character cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermCell {
    /// The character; a space for an empty cell.
    pub ch: char,
    /// Foreground.
    pub fg: TermColor,
    /// Background.
    pub bg: TermColor,
    /// Bold, italic, underline and inverse.
    pub attrs: TermAttrs,
}

impl TermCell {
    /// An empty cell in the default colours.
    pub const BLANK: Self = Self {
        ch: ' ',
        fg: TermColor::Default,
        bg: TermColor::Default,
        attrs: TermAttrs::NONE,
    };
}

/// Where the cursor is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermCursor {
    /// 0-based row.
    pub row: u16,
    /// 0-based column.
    pub col: u16,
    /// Whether the program asked for it to be shown.
    pub visible: bool,
}

/// The grid a terminal's bytes are folded into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermGrid {
    size: TermSize,
    ignored_bytes: u64,
}

impl TermGrid {
    /// A blank grid of `size`.
    pub fn new(size: TermSize) -> Self {
        Self {
            size,
            ignored_bytes: 0,
        }
    }

    /// Folds `bytes` into the grid. Unknown sequences are ignored and counted, never drawn as
    /// garbage. Step 0: every byte is ignored (see the module docs).
    pub fn feed(&mut self, bytes: &[u8]) {
        let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.ignored_bytes = self.ignored_bytes.saturating_add(count);
    }

    /// Resizes the grid; what is on it is kept as far as it fits.
    pub fn resize(&mut self, size: TermSize) {
        self.size = size;
    }

    /// The grid's size.
    pub fn size(&self) -> TermSize {
        self.size
    }

    /// The cell at 0-based `row` and `col`; `None` outside the grid.
    pub fn cell(&self, row: u16, col: u16) -> Option<TermCell> {
        (row < self.size.rows && col < self.size.cols).then_some(TermCell::BLANK)
    }

    /// The cursor.
    pub fn cursor(&self) -> TermCursor {
        TermCursor {
            row: 0,
            col: 0,
            visible: true,
        }
    }

    /// The most recent `n` lines that scrolled off the top, oldest first. Empty until the parser
    /// is wired.
    pub fn scrollback(&self, _n: usize) -> Vec<Vec<TermCell>> {
        Vec::new()
    }

    /// The title the program set with `OSC 0` or `OSC 2`; `None` when it set none.
    pub fn title(&self) -> Option<&str> {
        None
    }

    /// How many bytes were ignored: unknown sequences, and in step 0 every byte.
    pub fn ignored_bytes(&self) -> u64 {
        self.ignored_bytes
    }

    /// Why the grid cannot show output yet, or `None` when it can. A screen shows this in place
    /// of the terminal text (rule A1).
    pub fn unsupported(&self) -> Option<&'static str> {
        Some("the terminal's escape-sequence parser is not wired yet")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skeleton_says_it_cannot_draw_and_counts_what_it_dropped() {
        // provenance: derived from rule A1: a grid that parses nothing must not look like a quiet
        // shell, so it reports unsupported and counts the bytes it ignored.
        let mut grid = TermGrid::new(TermSize::new(80, 24));
        grid.feed(b"hello\x1b[31m");
        assert!(grid.unsupported().is_some());
        assert_eq!(grid.ignored_bytes(), 10);
        assert_eq!(grid.cell(0, 0), Some(TermCell::BLANK));
        assert_eq!(grid.cell(24, 0), None);
        assert_eq!(grid.cell(0, 80), None);
    }
}
