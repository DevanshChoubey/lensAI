//! See the provenance note in `tests/mod.rs`.

use super::*;

// ---- text and C0 ----

#[test]
fn text_and_crlf_fill_rows() {
    // provenance: derived from ECMA-48 CR (carriage return: to the line's first position) and
    // LF (line feed: to the same position on the next line). A tty sends CR LF.
    let g = fed(10, 3, "hello\r\nworld");
    assert_eq!(rows(&g), ["hello", "world", ""]);
    assert_eq!(at(&g, 0, 0), (1, 5));
}

#[test]
fn a_bare_line_feed_keeps_the_column() {
    // provenance: derived from ECMA-48 LF: it moves to "the corresponding character position of
    // the following line" (with LNM reset, the default). The tty's onlcr adds the CR.
    let g = fed(10, 3, "ab\ncd");
    assert_eq!(rows(&g), ["ab", "  cd", ""]);
}

#[test]
fn backspace_overwrites_and_tab_goes_to_the_next_multiple_of_eight() {
    // provenance: derived from ECMA-48 BS (one position back) and HT (to the next tab stop;
    // the default stops of a terminal are every 8 columns, xterm ctlseqs "CSI Ps g").
    let g = fed(20, 2, "abc\x08X\tY");
    assert_eq!(row(&g, 0), "abX     Y");
    let g = fed(20, 2, "\x08\x08x");
    assert_eq!(row(&g, 0), "x");
    // A tab at the last stop stays on the last column.
    let g = fed(10, 1, "\t\t\tZ");
    assert_eq!(g.cell(0, 9).map(|c| c.ch), Some('Z'));
}

#[test]
fn autowrap_waits_for_the_next_character() {
    // provenance: derived from xterm ctlseqs DECAWM ("CSI ? 7 h", the default): the cursor stays
    // on the last column after writing it and wraps only when the next character comes.
    let g = fed(5, 3, "abcde");
    assert_eq!(at(&g, 0, 0), (0, 4));
    assert_eq!(rows(&g), ["abcde", "", ""]);
    let g = fed(5, 3, "abcdefg");
    assert_eq!(rows(&g), ["abcde", "fg", ""]);
    let g = fed(5, 3, "\x1b[?7labcdefg");
    assert_eq!(rows(&g), ["abcdg", "", ""]);
    // Turned on again it wraps.
    let g = fed(5, 3, "\x1b[?7l\x1b[?7habcdefg");
    assert_eq!(rows(&g), ["abcde", "fg", ""]);
}

#[test]
fn text_at_the_bottom_scrolls_the_screen_into_scrollback() {
    // provenance: derived from ECMA-48 LF and xterm's scrolling: a line feed on the last row
    // moves every line up, and the first line leaves the screen (into the scrollback).
    let g = fed(4, 2, "a\r\nb\r\nc");
    assert_eq!(rows(&g), ["b", "c"]);
    let back = g.scrollback(10);
    assert_eq!(back.len(), 1);
    assert_eq!(
        back.first().and_then(|l| l.first()).map(|c| c.ch),
        Some('a')
    );
}

// ---- cursor movement ----

#[test]
fn cup_and_hvp_are_one_based_and_default_to_one() {
    // provenance: derived from ECMA-48 CUP/HVP: parameters are row;column, 1-based, default 1;
    // 0 counts as the default.
    let g = fed(10, 5, "\x1b[3;5HX");
    assert_eq!(g.cell(2, 4).map(|c| c.ch), Some('X'));
    let g = fed(10, 5, "\x1b[3;5H\x1b[HY");
    assert_eq!(g.cell(0, 0).map(|c| c.ch), Some('Y'));
    let g = fed(10, 5, "\x1b[2;3f\x1b[0;0fZ");
    assert_eq!(g.cell(0, 0).map(|c| c.ch), Some('Z'));
    let g = fed(10, 5, "\x1b[2;3fW");
    assert_eq!(g.cell(1, 2).map(|c| c.ch), Some('W'));
    // Beyond the screen it stops at the edge.
    let g = fed(10, 5, "\x1b[99;99H");
    assert_eq!(at(&g, 0, 0), (4, 9));
}

#[test]
fn relative_moves_default_to_one_and_stop_at_the_edges() {
    // provenance: derived from ECMA-48 CUU, CUD, CUF, CUB: a count, default 1 (0 is the
    // default); the cursor stops at the edge of the screen.
    let g = fed(10, 10, "\x1b[5;5H\x1b[A");
    assert_eq!(at(&g, 0, 0), (3, 4));
    let g = fed(10, 10, "\x1b[5;5H\x1b[0A\x1b[2B\x1b[3C\x1b[D");
    assert_eq!(at(&g, 0, 0), (5, 6));
    let g = fed(10, 10, "\x1b[5;5H\x1b[99A\x1b[99D");
    assert_eq!(at(&g, 0, 0), (0, 0));
    let g = fed(10, 10, "\x1b[5;5H\x1b[99B\x1b[99C");
    assert_eq!(at(&g, 0, 0), (9, 9));
}

#[test]
fn cha_vpa_cnl_cpl_and_tab_moves() {
    // provenance: derived from ECMA-48 CHA (column), VPA (row), CNL/CPL (n lines down/up to
    // column 1), CHT (forward n tab stops) and CBT (back n tab stops, stops every 8 columns).
    let g = fed(20, 10, "\x1b[4;4H\x1b[10G");
    assert_eq!(at(&g, 0, 0), (3, 9));
    let g = fed(20, 10, "\x1b[4;4H\x1b[7d");
    assert_eq!(at(&g, 0, 0), (6, 3));
    let g = fed(20, 10, "\x1b[4;4H\x1b[2E");
    assert_eq!(at(&g, 0, 0), (5, 0));
    let g = fed(20, 10, "\x1b[4;4H\x1b[2F");
    assert_eq!(at(&g, 0, 0), (1, 0));
    let g = fed(30, 2, "\x1b[2I");
    assert_eq!(at(&g, 0, 0), (0, 16));
    let g = fed(30, 2, "\x1b[25G\x1b[Z");
    assert_eq!(at(&g, 0, 0), (0, 16));
    let g = fed(30, 2, "\x1b[17G\x1b[Z");
    assert_eq!(at(&g, 0, 0), (0, 8));
}

#[test]
fn save_and_restore_cursor_keep_the_pen() {
    // provenance: derived from xterm ctlseqs DECSC ("ESC 7") and DECRC ("ESC 8"): they save and
    // restore the cursor position and the character attributes. CSI s and CSI u do the same.
    let g = fed(10, 5, "\x1b[2;3H\x1b[31m\x1b7\x1b[5;5H\x1b[0m\x1b8X");
    let cell = g.cell(1, 2);
    assert_eq!(cell.map(|c| c.ch), Some('X'));
    assert_eq!(cell.map(|c| c.fg), Some(TermColor::Indexed(1)));
    let g = fed(10, 5, "\x1b[2;3H\x1b[s\x1b[5;5H\x1b[uX");
    assert_eq!(g.cell(1, 2).map(|c| c.ch), Some('X'));
    // Nothing saved: home.
    let g = fed(10, 5, "\x1b[3;3H\x1b8X");
    assert_eq!(g.cell(0, 0).map(|c| c.ch), Some('X'));
}

#[test]
fn index_next_line_and_reverse_index() {
    // provenance: derived from ECMA-48 IND/NEL/RI (ESC D, ESC E, ESC M): down, down to column
    // 1, up; at the margin the text scrolls instead.
    let g = fed(6, 3, "ab\x1bDcd\x1bEef");
    assert_eq!(rows(&g), ["ab", "  cd", "ef"]);
    let g = fed(6, 3, "ab\x1bMX");
    assert_eq!(rows(&g), ["  X", "ab", ""]);
}

// ---- erase and edit ----

fn filled() -> TermGrid {
    // Three rows "aaaaa", "bbbbb", "ccccc".
    fed(5, 3, "aaaaa\r\nbbbbb\r\nccccc")
}

#[test]
fn erase_in_display() {
    // provenance: derived from ECMA-48 ED: 0 = cursor to end of the screen (inclusive), 1 = start
    // of the screen to the cursor (inclusive), 2 = the whole screen.
    let mut g = filled();
    g.feed(b"\x1b[2;3H\x1b[J");
    assert_eq!(rows(&g), ["aaaaa", "bb", ""]);
    let mut g = filled();
    g.feed(b"\x1b[2;3H\x1b[1J");
    assert_eq!(rows(&g), ["", "   bb", "ccccc"]);
    let mut g = filled();
    g.feed(b"\x1b[2J");
    assert_eq!(rows(&g), ["", "", ""]);
    // The cursor does not move.
    assert_eq!(at(&g, 0, 0), (2, 4));
}

#[test]
fn erase_in_line_and_erase_characters() {
    // provenance: derived from ECMA-48 EL (0 cursor to end, 1 start to cursor inclusive, 2 the
    // whole line) and ECH (erase n characters from the cursor, the cursor stays).
    let mut g = filled();
    g.feed(b"\x1b[2;3H\x1b[K");
    assert_eq!(rows(&g), ["aaaaa", "bb", "ccccc"]);
    let mut g = filled();
    g.feed(b"\x1b[2;3H\x1b[1K");
    assert_eq!(rows(&g), ["aaaaa", "   bb", "ccccc"]);
    let mut g = filled();
    g.feed(b"\x1b[2;3H\x1b[2K");
    assert_eq!(rows(&g), ["aaaaa", "", "ccccc"]);
    let mut g = filled();
    g.feed(b"\x1b[2;2H\x1b[2X");
    assert_eq!(rows(&g), ["aaaaa", "b  bb", "ccccc"]);
    assert_eq!(at(&g, 0, 0), (1, 1));
    // ECH past the end stops at the line's end.
    let mut g = filled();
    g.feed(b"\x1b[2;4H\x1b[99X");
    assert_eq!(rows(&g), ["aaaaa", "bbb", "ccccc"]);
}

#[test]
fn insert_and_delete_characters() {
    // provenance: derived from ECMA-48 ICH (insert n blanks at the cursor, the rest shifts right
    // and falls off the end) and DCH (delete n, the rest shifts left, blanks come in at the end).
    let mut g = fed(6, 1, "abcdef");
    g.feed(b"\x1b[1;3H\x1b[2@");
    assert_eq!(row(&g, 0), "ab  cd");
    let mut g = fed(6, 1, "abcdef");
    g.feed(b"\x1b[1;3H\x1b[2P");
    assert_eq!(row(&g, 0), "abef");
    let mut g = fed(6, 1, "abcdef");
    g.feed(b"\x1b[1;3H\x1b[99P");
    assert_eq!(row(&g, 0), "ab");
    check(&g);
}

#[test]
fn insert_and_delete_lines_work_inside_the_region() {
    // provenance: derived from ECMA-48 IL and DL: lines at and below the cursor move down (or
    // up), blank lines come in, and lines pushed past the bottom margin are lost. With a scroll
    // region (xterm ctlseqs DECSTBM) only the lines of the region move; outside it they do
    // nothing.
    let mut g = fed(3, 4, "a\r\nb\r\nc\r\nd");
    g.feed(b"\x1b[2;1H\x1b[L");
    assert_eq!(rows(&g), ["a", "", "b", "c"]);
    let mut g = fed(3, 4, "a\r\nb\r\nc\r\nd");
    g.feed(b"\x1b[2;1H\x1b[M");
    assert_eq!(rows(&g), ["a", "c", "d", ""]);
    let mut g = fed(3, 4, "a\r\nb\r\nc\r\nd");
    g.feed(b"\x1b[1;3r\x1b[2;1H\x1b[L");
    assert_eq!(rows(&g), ["a", "", "b", "d"]);
    // The cursor is outside the region (row 4): nothing happens.
    let mut g = fed(3, 4, "a\r\nb\r\nc\r\nd");
    g.feed(b"\x1b[1;3r\x1b[4;1H\x1b[L");
    assert_eq!(rows(&g), ["a", "b", "c", "d"]);
    // DL never goes to the scrollback.
    let mut g = fed(3, 3, "a\r\nb\r\nc");
    g.feed(b"\x1b[1;1H\x1b[M");
    assert_eq!(g.scrollback_len(), 0);
}

#[test]
fn scroll_up_and_down() {
    // provenance: derived from ECMA-48 SU and SD: the lines of the (scrolling region of the)
    // screen move up or down n lines; blank lines come in.
    let mut g = fed(3, 3, "a\r\nb\r\nc");
    g.feed(b"\x1b[S");
    assert_eq!(rows(&g), ["b", "c", ""]);
    let mut g = fed(3, 3, "a\r\nb\r\nc");
    g.feed(b"\x1b[2T");
    assert_eq!(rows(&g), ["", "", "a"]);
}

#[test]
fn repeat_prints_the_last_character_again() {
    // provenance: derived from ECMA-48 REP: repeat the preceding graphic character n times.
    let g = fed(10, 1, "a\x1b[3b");
    assert_eq!(row(&g, 0), "aaaa");
}

#[test]
fn erasing_uses_the_current_background() {
    // provenance: derived from xterm's "background colour erase" (ctlseqs: erase operations use
    // the current background, bce): after SGR 44 an EL fills the line with blue cells.
    let g = fed(4, 1, "\x1b[44m\x1b[K");
    for c in 0..4 {
        assert_eq!(g.cell(0, c).map(|x| x.bg), Some(TermColor::Indexed(4)));
        assert_eq!(g.cell(0, c).map(|x| x.ch), Some(' '));
    }
}
