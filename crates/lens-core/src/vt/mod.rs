//! The terminal's screen model (rule D5): bytes in, a grid of cells out. Terminal output is
//! untrusted input, so screens draw from this grid and never interpret bytes as markup.
//!
//! [`TermGrid`] folds a byte stream into a grid with a cursor, an alternate screen, scroll
//! regions, colours and attributes, and a bounded scrollback. The parser is hand-written
//! (`parser.rs`) and sits behind this interface, so the `vte` crate could replace it without
//! changing a caller.
//!
//! What is covered: printable text (UTF-8, wide characters take two cells), C0 CR LF VT FF BS HT,
//! cursor movement (CUU CUD CUF CUB CNL CPL CHA HPA VPA HVP CUP CHT CBT), erase (ED EL ECH),
//! insert and delete (ICH DCH IL DL), scroll (SU SD, IND NEL RI), repeat (REP), SGR (the 16,
//! 256 and 24-bit colours; bold, dim, italic, underline, inverse, strikethrough and their
//! resets), DECSTBM, save and restore cursor (DECSC DECRC), the DEC line-drawing set for G0,
//! DECSET and DECRST 1, 7, 25, 47, 1047, 1048, 1049 and 2004, DSR 5 and 6 and primary DA
//! (answered through [`TermGrid::take_replies`]), RIS and DECSTR, and OSC 0 and 2 (title).
//!
//! Everything else is ignored and counted, never drawn: unknown CSI, ESC and OSC sequences, DCS,
//! SOS, PM and APC strings, SGR codes this model does not draw (blink, conceal and the like),
//! other modes (mouse, focus, origin), zero-width characters, C1 controls and unhandled C0
//! controls. See [`TermGrid::ignored_sequences`] and [`TermGrid::ignored_bytes`].

mod handlers;
mod parser;
mod screen;
mod width;

#[cfg(test)]
mod tests;

use crate::TermSize;
use parser::Parser;
use screen::Term;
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
    /// Underlined (any underline style).
    pub const UNDERLINE: Self = Self(4);
    /// Foreground and background swapped.
    pub const INVERSE: Self = Self(8);
    /// Dim (faint).
    pub const DIM: Self = Self(16);
    /// Struck through.
    pub const STRIKETHROUGH: Self = Self(32);

    /// Both sets of attributes.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// These attributes without those of `other`.
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Whether every attribute of `other` is set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// One character cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermCell {
    /// The character; a space for an empty cell. [`TermCell::TAIL`] in the right half of a wide
    /// character: draw nothing there.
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

    /// The `ch` of the right half of a wide (two-cell) character; the left half holds the
    /// character. NUL is never printable, so it cannot be mistaken for text.
    pub const TAIL: char = '\0';

    /// Whether this is the right half of a wide character.
    pub const fn is_tail(&self) -> bool {
        self.ch == Self::TAIL
    }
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

/// How many lines of scrollback a grid keeps unless told otherwise.
pub const DEFAULT_SCROLLBACK_LINES: usize = screen::DEFAULT_SCROLLBACK;

/// The grid a terminal's bytes are folded into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermGrid {
    parser: Parser,
    term: Term,
}

fn to_u16(v: usize) -> u16 {
    u16::try_from(v).unwrap_or(u16::MAX)
}

impl TermGrid {
    /// A blank grid of `size`, clamped to at most 1000 columns and 1000 rows (output and resize
    /// requests are untrusted, rule D5), with [`DEFAULT_SCROLLBACK_LINES`] of scrollback.
    pub fn new(size: TermSize) -> Self {
        Self {
            parser: Parser::new(),
            term: Term::new(usize::from(size.cols), usize::from(size.rows)),
        }
    }

    /// A blank grid that keeps at most `lines` lines of scrollback.
    pub fn with_scrollback_limit(size: TermSize, lines: usize) -> Self {
        let mut grid = Self::new(size);
        grid.term.scrollback_limit = lines;
        grid
    }

    /// Folds `bytes` into the grid. Unknown sequences are ignored and counted, never drawn as
    /// garbage. A sequence split across calls is continued by the next call.
    pub fn feed(&mut self, bytes: &[u8]) {
        let Self { parser, term } = self;
        for &byte in bytes {
            parser.advance(byte, &mut |event| term.handle(event));
        }
    }

    /// Resizes the grid; what is on it is kept as far as it fits (top left, not reflowed). The
    /// scroll region returns to the whole screen.
    pub fn resize(&mut self, size: TermSize) {
        self.term
            .resize(usize::from(size.cols), usize::from(size.rows));
    }

    /// The grid's size, after clamping.
    pub fn size(&self) -> TermSize {
        TermSize::new(to_u16(self.term.cols), to_u16(self.term.rows))
    }

    /// The cell at 0-based `row` and `col` of the screen being shown; `None` outside the grid.
    pub fn cell(&self, row: u16, col: u16) -> Option<TermCell> {
        self.term
            .screen()
            .get(usize::from(row))
            .and_then(|line| line.get(usize::from(col)))
            .copied()
    }

    /// The cursor.
    pub fn cursor(&self) -> TermCursor {
        TermCursor {
            row: to_u16(self.term.row),
            col: to_u16(self.term.col),
            visible: self.term.visible,
        }
    }

    /// The most recent `n` lines that scrolled off the top, oldest first. Each keeps the width
    /// it had when it left the screen. Only a full-screen scroll on the normal screen saves a
    /// line, and the alternate screen has none.
    pub fn scrollback(&self, n: usize) -> Vec<Vec<TermCell>> {
        let skip = self.term.scrollback.len().saturating_sub(n);
        self.term.scrollback.iter().skip(skip).cloned().collect()
    }

    /// How many lines the scrollback holds.
    pub fn scrollback_len(&self) -> usize {
        self.term.scrollback.len()
    }

    /// How many lines were dropped from the scrollback because it was full (rule D3). Lines the
    /// program erased with `CSI 3 J` are not counted: it asked for that.
    pub fn scrollback_dropped(&self) -> u64 {
        self.term.dropped_lines
    }

    /// The title the program set with `OSC 0` or `OSC 2`, control characters removed and cut to
    /// 256 characters; `None` when it set none. It is program text: draw it, never act on it.
    pub fn title(&self) -> Option<&str> {
        self.term.title.as_deref()
    }

    /// Whether the alternate screen is showing (full-screen programs such as `top`).
    pub fn is_alternate_screen(&self) -> bool {
        self.term.on_alt
    }

    /// Whether the program turned bracketed paste on (`CSI ? 2004 h`): a paste is then wrapped
    /// in `ESC [ 200 ~` and `ESC [ 201 ~` by the caller.
    pub fn bracketed_paste(&self) -> bool {
        self.term.bracketed_paste
    }

    /// Whether the program turned application cursor keys on (`CSI ? 1 h`): the arrow keys are
    /// then sent as `ESC O A` to `ESC O D` instead of `ESC [ A` to `ESC [ D`.
    pub fn application_cursor_keys(&self) -> bool {
        self.term.app_cursor
    }

    /// The answers to the queries seen so far (cursor position, status, device attributes),
    /// which the caller must send back to the program as input. Empties the queue; at most 4 KiB
    /// is held, and a query that does not fit is dropped.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.term.replies)
    }

    /// How many bytes were ignored: unknown sequences and characters that were not drawn.
    pub fn ignored_bytes(&self) -> u64 {
        self.term.ignored_bytes
    }

    /// How many sequences (or undrawn characters) were ignored.
    pub fn ignored_sequences(&self) -> u64 {
        self.term.ignored_sequences
    }

    /// Why the grid cannot show output, or `None` when it can. A screen shows this in place of
    /// the terminal text (rule A1). The parser is wired, so this is always `None`; it stays so
    /// the screens written against the step 0 interface keep compiling.
    pub fn unsupported(&self) -> Option<&'static str> {
        None
    }
}
