//! The screen state the parsed events act on: two grids (normal and alternate), the cursor, the
//! scroll region, the pen, the modes and the bounded scrollback.
//!
//! Row and column indexing never panics: every access goes through `get`/`get_mut`, and the
//! invariants (every row has `cols` cells, there are `rows` rows) are re-established by
//! [`Term::resize`] and checked by the tests.

use super::width::char_width;
use super::{TermAttrs, TermCell, TermColor};
use std::collections::VecDeque;

/// Most columns or rows a grid takes, whatever size it is asked for (rule D5: output and
/// resize requests are untrusted, and a grid's memory must be bounded).
pub(super) const MAX_DIM: usize = 1000;
/// Lines of scrollback kept by default.
pub(super) const DEFAULT_SCROLLBACK: usize = 10_000;
/// Most bytes of replies (to DSR and DA queries) held for the caller to send.
const MAX_REPLIES: usize = 4096;
/// Most characters kept of a title.
pub(super) const MAX_TITLE: usize = 256;

/// The colours and attributes new text is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Pen {
    pub(super) fg: TermColor,
    pub(super) bg: TermColor,
    pub(super) attrs: TermAttrs,
}

impl Pen {
    pub(super) const DEFAULT: Self = Self {
        fg: TermColor::Default,
        bg: TermColor::Default,
        attrs: TermAttrs::NONE,
    };
}

/// What `ESC 7` and `CSI s` save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Saved {
    row: usize,
    col: usize,
    pen: Pen,
    wrap_pending: bool,
    graphics: bool,
}

impl Saved {
    const HOME: Self = Self {
        row: 0,
        col: 0,
        pen: Pen::DEFAULT,
        wrap_pending: false,
        graphics: false,
    };
}

type Rows = Vec<Vec<TermCell>>;

/// The whole terminal state.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "internal screen state: each bool is an independent DEC mode or cursor flag"
)]
pub(super) struct Term {
    pub(super) cols: usize,
    pub(super) rows: usize,
    pub(super) primary: Rows,
    pub(super) alt: Rows,
    pub(super) on_alt: bool,
    pub(super) row: usize,
    pub(super) col: usize,
    /// The last column was written; the next printable character wraps first (DECAWM).
    pub(super) wrap_pending: bool,
    pub(super) visible: bool,
    pub(super) pen: Pen,
    /// Scroll region, 0-based inclusive.
    pub(super) top: usize,
    pub(super) bottom: usize,
    pub(super) autowrap: bool,
    pub(super) bracketed_paste: bool,
    pub(super) app_cursor: bool,
    /// G0 is the DEC special graphics set (line drawing).
    pub(super) graphics: bool,
    pub(super) saved: Saved,
    pub(super) saved_1049: Saved,
    pub(super) scrollback: VecDeque<Vec<TermCell>>,
    pub(super) scrollback_limit: usize,
    pub(super) dropped_lines: u64,
    pub(super) title: Option<String>,
    pub(super) last_char: Option<char>,
    pub(super) replies: Vec<u8>,
    pub(super) ignored_bytes: u64,
    pub(super) ignored_sequences: u64,
}

fn blank_rows(rows: usize, cols: usize, blank: TermCell) -> Rows {
    vec![vec![blank; cols]; rows]
}

impl Term {
    pub(super) fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.clamp(1, MAX_DIM);
        let rows = rows.clamp(1, MAX_DIM);
        Self {
            cols,
            rows,
            primary: blank_rows(rows, cols, TermCell::BLANK),
            alt: blank_rows(rows, cols, TermCell::BLANK),
            on_alt: false,
            row: 0,
            col: 0,
            wrap_pending: false,
            visible: true,
            pen: Pen::DEFAULT,
            top: 0,
            bottom: rows - 1,
            autowrap: true,
            bracketed_paste: false,
            app_cursor: false,
            graphics: false,
            saved: Saved::HOME,
            saved_1049: Saved::HOME,
            scrollback: VecDeque::new(),
            scrollback_limit: DEFAULT_SCROLLBACK,
            dropped_lines: 0,
            title: None,
            last_char: None,
            replies: Vec::new(),
            ignored_bytes: 0,
            ignored_sequences: 0,
        }
    }

    /// Counts a sequence (or character) that was recognised as not handled.
    pub(super) fn ignore(&mut self, len: usize) {
        self.ignored_sequences = self.ignored_sequences.saturating_add(1);
        self.ignored_bytes = self
            .ignored_bytes
            .saturating_add(u64::try_from(len).unwrap_or(u64::MAX));
    }

    pub(super) fn reply(&mut self, bytes: &[u8]) {
        if self.replies.len().saturating_add(bytes.len()) <= MAX_REPLIES {
            self.replies.extend_from_slice(bytes);
        }
    }

    /// The pen's background with default text: what erasing leaves (back colour erase).
    pub(super) fn blank(&self) -> TermCell {
        TermCell {
            ch: ' ',
            fg: TermColor::Default,
            bg: self.pen.bg,
            attrs: TermAttrs::NONE,
        }
    }

    pub(super) fn screen(&self) -> &Rows {
        if self.on_alt {
            &self.alt
        } else {
            &self.primary
        }
    }

    fn screen_mut(&mut self) -> &mut Rows {
        if self.on_alt {
            &mut self.alt
        } else {
            &mut self.primary
        }
    }

    fn line_mut(&mut self, row: usize) -> Option<&mut Vec<TermCell>> {
        self.screen_mut().get_mut(row)
    }

    // ---- cursor ----

    pub(super) fn move_to(&mut self, row: usize, col: usize) {
        self.row = row.min(self.rows - 1);
        self.col = col.min(self.cols - 1);
        self.wrap_pending = false;
    }

    pub(super) fn carriage_return(&mut self) {
        self.col = 0;
        self.wrap_pending = false;
    }

    /// Down one line, scrolling the region at its bottom margin (IND, LF).
    pub(super) fn index(&mut self) {
        self.wrap_pending = false;
        if self.row == self.bottom {
            self.scroll_up(self.top, self.bottom, 1);
        } else if self.row + 1 < self.rows {
            self.row += 1;
        }
    }

    /// Up one line, scrolling the region down at its top margin (RI).
    pub(super) fn reverse_index(&mut self) {
        self.wrap_pending = false;
        if self.row == self.top {
            self.scroll_down(self.top, self.bottom, 1);
        } else {
            self.row = self.row.saturating_sub(1);
        }
    }

    pub(super) fn backspace(&mut self) {
        self.col = self.col.saturating_sub(1);
        self.wrap_pending = false;
    }

    /// Moves to the next tab stop `n` times; stops are every 8 columns.
    pub(super) fn tab_forward(&mut self, n: usize) {
        for _ in 0..n.min(self.cols) {
            self.col = ((self.col / 8 + 1) * 8).min(self.cols - 1);
        }
        self.wrap_pending = false;
    }

    pub(super) fn tab_back(&mut self, n: usize) {
        for _ in 0..n.min(self.cols) {
            self.col = if self.col.is_multiple_of(8) {
                self.col.saturating_sub(8)
            } else {
                self.col / 8 * 8
            };
        }
        self.wrap_pending = false;
    }

    pub(super) fn save_cursor(&mut self) {
        self.saved = self.snapshot();
    }

    pub(super) fn restore_cursor(&mut self) {
        let saved = self.saved;
        self.apply(saved);
    }

    pub(super) fn snapshot(&self) -> Saved {
        Saved {
            row: self.row,
            col: self.col,
            pen: self.pen,
            wrap_pending: self.wrap_pending,
            graphics: self.graphics,
        }
    }

    pub(super) fn apply(&mut self, saved: Saved) {
        self.row = saved.row.min(self.rows - 1);
        self.col = saved.col.min(self.cols - 1);
        self.pen = saved.pen;
        self.wrap_pending = saved.wrap_pending;
        self.graphics = saved.graphics;
    }

    // ---- printing ----

    /// Maps a character through the DEC special graphics set when G0 is set to it.
    fn charset(&self, ch: char) -> char {
        if !self.graphics {
            return ch;
        }
        // xterm ctlseqs, "ESC ( 0": DEC Special Character and Line Drawing Set.
        match ch {
            '`' => '\u{25C6}',
            'a' => '\u{2592}',
            'f' => '\u{00B0}',
            'g' => '\u{00B1}',
            'j' => '\u{2518}',
            'k' => '\u{2510}',
            'l' => '\u{250C}',
            'm' => '\u{2514}',
            'n' => '\u{253C}',
            'o' => '\u{23BA}',
            'p' => '\u{23BB}',
            'q' => '\u{2500}',
            'r' => '\u{23BC}',
            's' => '\u{23BD}',
            't' => '\u{251C}',
            'u' => '\u{2524}',
            'v' => '\u{2534}',
            'w' => '\u{252C}',
            'x' => '\u{2502}',
            'y' => '\u{2264}',
            'z' => '\u{2265}',
            '{' => '\u{03C0}',
            '|' => '\u{2260}',
            '}' => '\u{00A3}',
            '~' => '\u{00B7}',
            other => other,
        }
    }

    /// Draws one printable character at the cursor.
    pub(super) fn print(&mut self, ch: char) {
        let ch = self.charset(ch);
        let width = char_width(ch);
        if width == 0 || width > self.cols {
            self.ignore(ch.len_utf8());
            return;
        }
        if self.wrap_pending && self.autowrap {
            self.carriage_return();
            self.index();
        }
        if self.col + width > self.cols {
            if self.autowrap {
                // A wide character does not fit in the last column: wrap first.
                self.erase_cells(self.row, self.col, self.cols);
                self.carriage_return();
                self.index();
            } else {
                self.col = self.cols - width;
            }
        }
        let (row, col, pen) = (self.row, self.col, self.pen);
        if let Some(line) = self.line_mut(row) {
            // Only the cells next to the write can lose a half: the character that began
            // before `col` (when `col` is a right half) and the one that ends after the write.
            let last = col + width - 1;
            if line.get(col).is_some_and(TermCell::is_tail) && col > 0 {
                blank_cell(line, col - 1);
            }
            if line
                .get(last)
                .is_some_and(|c| !c.is_tail() && char_width(c.ch) == 2)
            {
                blank_cell(line, last + 1);
            }
            let head = TermCell {
                ch,
                fg: pen.fg,
                bg: pen.bg,
                attrs: pen.attrs,
            };
            if let Some(cell) = line.get_mut(col) {
                *cell = head;
            }
            if width == 2
                && let Some(cell) = line.get_mut(col + 1)
            {
                *cell = TermCell {
                    ch: TermCell::TAIL,
                    ..head
                };
            }
        }
        self.last_char = Some(ch);
        self.col += width;
        if self.col >= self.cols {
            self.col = self.cols - 1;
            self.wrap_pending = self.autowrap;
        } else {
            self.wrap_pending = false;
        }
    }

    // ---- erasing and editing ----

    /// Blanks `from..to` of `row` (back colour erase).
    pub(super) fn erase_cells(&mut self, row: usize, from: usize, to: usize) {
        let blank = self.blank();
        let cols = self.cols;
        if let Some(line) = self.line_mut(row) {
            let to = to.min(cols);
            if let Some(span) = line.get_mut(from.min(to)..to) {
                span.fill(blank);
            }
            fix_wide(line);
        }
    }

    pub(super) fn erase_rows(&mut self, from: usize, to: usize) {
        for row in from..to.min(self.rows) {
            self.erase_cells(row, 0, self.cols);
        }
    }

    pub(super) fn insert_chars(&mut self, n: usize) {
        let (row, col, cols) = (self.row, self.col, self.cols);
        let blank = self.blank();
        let n = n.min(cols - col);
        if let Some(line) = self.line_mut(row)
            && col <= line.len()
        {
            line.splice(col..col, std::iter::repeat_n(blank, n));
            line.truncate(cols);
            fix_wide(line);
        }
        self.wrap_pending = false;
    }

    pub(super) fn delete_chars(&mut self, n: usize) {
        let (row, col, cols) = (self.row, self.col, self.cols);
        let blank = self.blank();
        let n = n.min(cols - col);
        if let Some(line) = self.line_mut(row) {
            let end = (col + n).min(line.len());
            if col <= end {
                line.drain(col..end);
                line.resize(cols, blank);
                fix_wide(line);
            }
        }
        self.wrap_pending = false;
    }

    /// Inserts `n` blank lines at the cursor, inside the region (IL).
    pub(super) fn insert_lines(&mut self, n: usize) {
        if (self.top..=self.bottom).contains(&self.row) {
            self.scroll_down(self.row, self.bottom, n);
            self.carriage_return();
        }
    }

    /// Deletes `n` lines at the cursor, inside the region (DL).
    pub(super) fn delete_lines(&mut self, n: usize) {
        if (self.top..=self.bottom).contains(&self.row) {
            self.scroll_up_no_save(self.row, self.bottom, n);
            self.carriage_return();
        }
    }

    // ---- scrolling ----

    /// Scrolls `top..=bottom` up by `n`. Lines leaving the top of a full-screen region on the
    /// normal screen go to the scrollback.
    pub(super) fn scroll_up(&mut self, top: usize, bottom: usize, n: usize) {
        let save = !self.on_alt && top == 0 && bottom + 1 == self.rows;
        let gone = self.rotate(top, bottom, n, true, save);
        for line in gone {
            self.push_scrollback(line);
        }
    }

    fn scroll_up_no_save(&mut self, top: usize, bottom: usize, n: usize) {
        self.rotate(top, bottom, n, true, false);
    }

    pub(super) fn scroll_down(&mut self, top: usize, bottom: usize, n: usize) {
        self.rotate(top, bottom, n, false, false);
    }

    /// Moves the lines of `top..=bottom` by `n`, blanking those that come in. Returns the lines
    /// that fell off the top when `keep` is set.
    fn rotate(&mut self, top: usize, bottom: usize, n: usize, up: bool, keep: bool) -> Rows {
        let n = n.min((bottom + 1).saturating_sub(top));
        if n == 0 {
            return Vec::new();
        }
        let blank = vec![self.blank(); self.cols];
        let mut gone = Vec::new();
        if let Some(region) = self.screen_mut().get_mut(top..=bottom) {
            if up {
                if keep {
                    gone = region.iter().take(n).cloned().collect();
                }
                region.rotate_left(n);
                for line in region.iter_mut().rev().take(n) {
                    line.clone_from(&blank);
                }
            } else {
                region.rotate_right(n);
                for line in region.iter_mut().take(n) {
                    line.clone_from(&blank);
                }
            }
        }
        gone
    }

    fn push_scrollback(&mut self, line: Vec<TermCell>) {
        if self.scrollback_limit == 0 {
            self.dropped_lines = self.dropped_lines.saturating_add(1);
            return;
        }
        while self.scrollback.len() >= self.scrollback_limit {
            self.scrollback.pop_front();
            self.dropped_lines = self.dropped_lines.saturating_add(1);
        }
        self.scrollback.push_back(line);
    }

    // ---- screens and resets ----

    /// Switches between the normal and alternate screens. The margins return to the full screen.
    pub(super) fn set_alt(&mut self, on: bool, clear: bool) {
        if on != self.on_alt {
            self.on_alt = on;
            self.top = 0;
            self.bottom = self.rows - 1;
            self.wrap_pending = false;
        }
        if clear {
            let blank = self.blank();
            let fresh = blank_rows(self.rows, self.cols, blank);
            *self.screen_mut() = fresh;
        }
    }

    /// The soft terminal reset (DECSTR): modes and pen back to their defaults; the screen stays.
    pub(super) fn soft_reset(&mut self) {
        self.pen = Pen::DEFAULT;
        self.top = 0;
        self.bottom = self.rows - 1;
        self.autowrap = true;
        self.app_cursor = false;
        self.visible = true;
        self.graphics = false;
        self.wrap_pending = false;
        self.saved = Saved::HOME;
    }

    /// The full reset (RIS): both screens cleared, the cursor home, everything at default. The
    /// scrollback and the title are kept.
    pub(super) fn full_reset(&mut self) {
        self.soft_reset();
        self.bracketed_paste = false;
        self.on_alt = false;
        self.primary = blank_rows(self.rows, self.cols, TermCell::BLANK);
        self.alt = blank_rows(self.rows, self.cols, TermCell::BLANK);
        self.row = 0;
        self.col = 0;
        self.saved_1049 = Saved::HOME;
        self.last_char = None;
    }

    /// Resizes both screens. The text stays at the top left and is not reflowed. When the
    /// normal screen gets shorter the top lines go to the scrollback if the cursor would fall
    /// off the bottom, else the bottom lines are cut.
    pub(super) fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.clamp(1, MAX_DIM);
        let rows = rows.clamp(1, MAX_DIM);
        while self.primary.len() > rows {
            if self.row + 1 > rows {
                if !self.primary.is_empty() {
                    let line = self.primary.remove(0);
                    self.push_scrollback(line);
                }
                self.row = self.row.saturating_sub(1);
            } else {
                self.primary.pop();
            }
        }
        self.alt.truncate(rows);
        let pad = |screen: &mut Rows| {
            for line in screen.iter_mut() {
                line.resize(cols, TermCell::BLANK);
                fix_wide(line);
            }
            while screen.len() < rows {
                screen.push(vec![TermCell::BLANK; cols]);
            }
        };
        pad(&mut self.primary);
        pad(&mut self.alt);
        self.cols = cols;
        self.rows = rows;
        self.top = 0;
        self.bottom = rows - 1;
        self.row = self.row.min(rows - 1);
        self.col = self.col.min(cols - 1);
        self.wrap_pending = false;
    }

    /// Checks the grid's invariants; for tests.
    #[cfg(test)]
    pub(super) fn check(&self) -> Result<(), String> {
        for (name, screen) in [("primary", &self.primary), ("alt", &self.alt)] {
            if screen.len() != self.rows {
                return Err(format!(
                    "{name} has {} rows, not {}",
                    screen.len(),
                    self.rows
                ));
            }
            for (r, line) in screen.iter().enumerate() {
                if line.len() != self.cols {
                    return Err(format!("{name} row {r} has {} cells", line.len()));
                }
                let mut fixed = line.clone();
                fix_wide(&mut fixed);
                if &fixed != line {
                    return Err(format!("{name} row {r} has a half wide character"));
                }
            }
        }
        if self.row >= self.rows || self.col >= self.cols {
            return Err(format!("cursor {},{} outside", self.row, self.col));
        }
        if self.top > self.bottom || self.bottom >= self.rows {
            return Err(format!("region {}..{}", self.top, self.bottom));
        }
        if self.scrollback.len() > self.scrollback_limit {
            return Err("scrollback over its limit".to_owned());
        }
        Ok(())
    }
}

/// Replaces the character at `at` with a space, keeping its colours.
fn blank_cell(line: &mut [TermCell], at: usize) {
    if let Some(cell) = line.get_mut(at) {
        *cell = TermCell {
            ch: ' ',
            attrs: TermAttrs::NONE,
            ..*cell
        };
    }
}

/// Blanks the halves of wide characters that lost their other half: a tail with no head before
/// it, and a wide head with no tail after it.
fn fix_wide(line: &mut [TermCell]) {
    let mut prev_is_head = false;
    let len = line.len();
    for i in 0..len {
        let Some(&cell) = line.get(i) else {
            break;
        };
        let next_is_tail = line.get(i + 1).is_some_and(|c| c.ch == TermCell::TAIL);
        let is_head = cell.ch != TermCell::TAIL && char_width(cell.ch) == 2;
        let broken = if cell.ch == TermCell::TAIL {
            !prev_is_head
        } else {
            is_head && !next_is_tail
        };
        if broken {
            if let Some(slot) = line.get_mut(i) {
                *slot = TermCell {
                    ch: ' ',
                    attrs: TermAttrs::NONE,
                    ..cell
                };
            }
            prev_is_head = false;
        } else {
            prev_is_head = is_head;
        }
    }
}
