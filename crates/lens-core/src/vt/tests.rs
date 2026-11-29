//! Tests of the VT model.
//!
//! Provenance: every expected value is `derived` by hand from ECMA-48 (5th edition, December
//! 1991), the xterm control sequences document (invisible-island.net/xterm/ctlseqs), the DEC
//! ANSI parser model (`vt100.net/emu/dec_ansi_parser`), RFC 3629 (UTF-8) or UAX #11 (East Asian
//! Width), named next to each test. The documents were cited from the author's reading of them
//! and were not re-fetched while writing the tests, so section numbers are left out: sequences
//! are named by their mnemonic and the document's own heading.

use super::*;

fn grid(cols: u16, rows: u16) -> TermGrid {
    TermGrid::new(TermSize::new(cols, rows))
}

fn fed(cols: u16, rows: u16, input: &str) -> TermGrid {
    let mut g = grid(cols, rows);
    g.feed(input.as_bytes());
    g
}

/// The text of a row, the right halves of wide characters skipped, trailing spaces removed.
fn row(g: &TermGrid, r: u16) -> String {
    let mut s = String::new();
    for c in 0..g.size().cols {
        if let Some(cell) = g.cell(r, c)
            && !cell.is_tail()
        {
            s.push(cell.ch);
        }
    }
    s.trim_end().to_owned()
}

fn rows(g: &TermGrid) -> Vec<String> {
    (0..g.size().rows).map(|r| row(g, r)).collect()
}

fn at(g: &TermGrid, r: u16, c: u16) -> (u16, u16) {
    let cur = g.cursor();
    let _ = (r, c);
    (cur.row, cur.col)
}

fn check(g: &TermGrid) {
    if let Err(e) = g.term.check() {
        panic!("invariant broken: {e}");
    }
}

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

// ---- SGR ----

fn attr(g: &TermGrid, r: u16, c: u16) -> TermCell {
    g.cell(r, c).unwrap_or(TermCell::BLANK)
}

#[test]
fn sgr_sixteen_colours() {
    // provenance: derived from ECMA-48 SGR 30..37 (foreground black, red, green, yellow, blue,
    // magenta, cyan, white), 40..47 (background) and xterm's aixterm bright colours 90..97 and
    // 100..107, which are indexed colours 8..15; 39 and 49 are the default colours.
    let g = fed(10, 1, "\x1b[31;42mA\x1b[91;104mB\x1b[39;49mC");
    assert_eq!(attr(&g, 0, 0).fg, TermColor::Indexed(1));
    assert_eq!(attr(&g, 0, 0).bg, TermColor::Indexed(2));
    assert_eq!(attr(&g, 0, 1).fg, TermColor::Indexed(9));
    assert_eq!(attr(&g, 0, 1).bg, TermColor::Indexed(12));
    assert_eq!(attr(&g, 0, 2).fg, TermColor::Default);
    assert_eq!(attr(&g, 0, 2).bg, TermColor::Default);
}

#[test]
fn sgr_256_and_truecolour() {
    // provenance: derived from xterm ctlseqs "CSI 38 ; 5 ; Ps m" (indexed) and "CSI 38 ; 2 ; Pr ;
    // Pg ; Pb m" (direct colour), and the colon forms "38:5:Ps" and "38:2:Pi:Pr:Pg:Pb" (an
    // optional colour space id after the 2); 48 is the background.
    let g = fed(
        10,
        1,
        "\x1b[38;5;208mA\x1b[48;2;1;2;3mB\x1b[38:2::10:20:30mC\x1b[48:5:99mD\x1b[38:2:7:8:9mE",
    );
    assert_eq!(attr(&g, 0, 0).fg, TermColor::Indexed(208));
    assert_eq!(attr(&g, 0, 1).bg, TermColor::Rgb(1, 2, 3));
    assert_eq!(attr(&g, 0, 1).fg, TermColor::Indexed(208));
    assert_eq!(attr(&g, 0, 2).fg, TermColor::Rgb(10, 20, 30));
    assert_eq!(attr(&g, 0, 3).bg, TermColor::Indexed(99));
    assert_eq!(attr(&g, 0, 4).fg, TermColor::Rgb(7, 8, 9));
    assert_eq!(g.ignored_sequences(), 0);
}

#[test]
fn a_bad_extended_colour_is_ignored_and_counted() {
    // provenance: derived from the xterm grammar above: a channel over 255 or a missing argument
    // is not a colour, so the colour is not set and the sequence is counted, not guessed.
    let g = fed(5, 1, "\x1b[38;5;300mA\x1b[38;2;1;2mB\x1b[38;5mC");
    assert_eq!(attr(&g, 0, 0).fg, TermColor::Default);
    assert_eq!(attr(&g, 0, 1).fg, TermColor::Default);
    assert_eq!(attr(&g, 0, 2).fg, TermColor::Default);
    assert_eq!(g.ignored_sequences(), 3);
    assert_eq!(row(&g, 0), "ABC");
}

#[test]
fn sgr_attributes_and_resets() {
    // provenance: derived from ECMA-48 SGR: 1 bold, 2 faint, 3 italic, 4 underline, 7 negative
    // image (inverse), 9 crossed out; 22 normal intensity (not bold, not faint), 23 not italic,
    // 24 not underlined, 27 positive image, 29 not crossed out; 0 or no parameter resets all.
    let g = fed(
        8,
        1,
        "\x1b[1;3;4;7mA\x1b[22;23;24;27mB\x1b[2;9mC\x1b[29mD\x1b[1;31m\x1b[mE\x1b[1m\x1b[0mF",
    );
    let a = attr(&g, 0, 0);
    for want in [
        TermAttrs::BOLD,
        TermAttrs::ITALIC,
        TermAttrs::UNDERLINE,
        TermAttrs::INVERSE,
    ] {
        assert!(a.attrs.contains(want), "{want:?}");
    }
    assert_eq!(attr(&g, 0, 1).attrs, TermAttrs::NONE);
    let c = attr(&g, 0, 2).attrs;
    assert!(c.contains(TermAttrs::DIM) && c.contains(TermAttrs::STRIKETHROUGH));
    assert_eq!(attr(&g, 0, 3).attrs, TermAttrs::DIM);
    assert_eq!(
        attr(&g, 0, 4),
        TermCell {
            ch: 'E',
            ..TermCell::BLANK
        }
    );
    assert_eq!(
        attr(&g, 0, 5),
        TermCell {
            ch: 'F',
            ..TermCell::BLANK
        }
    );
}

#[test]
fn underline_styles_with_colons() {
    // provenance: derived from xterm ctlseqs "CSI 4 : Ps m": 0 no underline, 1..5 styles; every
    // style draws as an underline here.
    let g = fed(4, 1, "\x1b[4:3mA\x1b[4:0mB\x1b[4mC");
    assert!(attr(&g, 0, 0).attrs.contains(TermAttrs::UNDERLINE));
    assert_eq!(attr(&g, 0, 1).attrs, TermAttrs::NONE);
    assert!(attr(&g, 0, 2).attrs.contains(TermAttrs::UNDERLINE));
}

#[test]
fn sgr_codes_that_are_not_drawn_are_counted_and_the_rest_applied() {
    // provenance: derived from ECMA-48 SGR 5 (slow blink) and 8 (concealed display), which the
    // grid cannot represent: they are counted as ignored, and the other codes in the same
    // sequence still apply.
    let g = fed(3, 1, "\x1b[1;5;32mA");
    assert_eq!(g.ignored_sequences(), 1);
    assert!(attr(&g, 0, 0).attrs.contains(TermAttrs::BOLD));
    assert_eq!(attr(&g, 0, 0).fg, TermColor::Indexed(2));
}

// ---- scroll regions ----

#[test]
fn a_scroll_region_scrolls_only_its_own_lines() {
    // provenance: derived from xterm ctlseqs DECSTBM ("CSI Ps ; Ps r": top and bottom margins,
    // the cursor goes home): a line feed on the bottom margin scrolls the lines inside the
    // region, and the lines outside it do not move. Nothing goes to the scrollback.
    let mut g = fed(3, 5, "h\r\n1\r\n2\r\n3\r\nf");
    g.feed(b"\x1b[2;4r");
    assert_eq!(at(&g, 0, 0), (0, 0));
    g.feed(b"\x1b[4;1H\n");
    assert_eq!(rows(&g), ["h", "2", "3", "", "f"]);
    assert_eq!(g.scrollback_len(), 0);
    // Reverse index at the top margin scrolls down inside the region.
    g.feed(b"\x1b[2;1H\x1bM");
    assert_eq!(rows(&g), ["h", "", "2", "3", "f"]);
}

#[test]
fn an_invalid_region_is_ignored_and_counted() {
    // provenance: derived from xterm ctlseqs DECSTBM: the top must be above the bottom and the
    // bottom must be on the screen; otherwise the sequence is ignored. "CSI r" resets it.
    let mut g = fed(3, 5, "");
    g.feed(b"\x1b[4;2r\x1b[2;99r\x1b[3;3r");
    assert_eq!(g.ignored_sequences(), 3);
    g.feed(b"\x1b[2;3r\x1br");
    assert_eq!(g.ignored_sequences(), 4);
    g.feed(b"\x1b[r\x1b[5;1H\n");
    // The full screen scrolls again, so the first line went to the scrollback.
    assert_eq!(g.scrollback_len(), 1);
}

// ---- scrollback ----

#[test]
fn the_scrollback_is_bounded_and_counts_dropped_lines() {
    // provenance: derived from rule D3 (bounded buffers count what they drop): a 2-row grid
    // fed six lines scrolls four lines off the top; with a limit of 3 the oldest is dropped and
    // counted.
    let mut g = TermGrid::with_scrollback_limit(TermSize::new(4, 2), 3);
    g.feed(b"1\r\n2\r\n3\r\n4\r\n5\r\n6");
    assert_eq!(rows(&g), ["5", "6"]);
    assert_eq!(g.scrollback_len(), 3);
    assert_eq!(g.scrollback_dropped(), 1);
    let text: Vec<char> = g
        .scrollback(10)
        .iter()
        .filter_map(|l| l.first().map(|c| c.ch))
        .collect();
    assert_eq!(text, ['2', '3', '4']);
    // `scrollback(n)` is the most recent n, oldest first.
    let two: Vec<char> = g
        .scrollback(2)
        .iter()
        .filter_map(|l| l.first().map(|c| c.ch))
        .collect();
    assert_eq!(two, ['3', '4']);
}

#[test]
fn a_zero_limit_keeps_nothing_and_counts_everything() {
    // provenance: derived from rule D3: with no room, every scrolled line is dropped and counted.
    let mut g = TermGrid::with_scrollback_limit(TermSize::new(4, 2), 0);
    g.feed(b"1\r\n2\r\n3\r\n4");
    assert_eq!(g.scrollback_len(), 0);
    assert_eq!(g.scrollback_dropped(), 2);
}

#[test]
fn clearing_the_scrollback_is_not_a_drop() {
    // provenance: derived from xterm ctlseqs "CSI 3 J" (erase saved lines): the program asked
    // for it, so it is not counted as dropped by the bound (rule D3 is about silent loss).
    let mut g = fed(4, 2, "1\r\n2\r\n3");
    assert_eq!(g.scrollback_len(), 1);
    g.feed(b"\x1b[3J");
    assert_eq!(g.scrollback_len(), 0);
    assert_eq!(g.scrollback_dropped(), 0);
    assert_eq!(rows(&g), ["", ""]);
}

// ---- alternate screen and modes ----

#[test]
fn the_alternate_screen_leaves_the_shell_screen_untouched() {
    // provenance: derived from xterm ctlseqs "CSI ? 1049 h" (save the cursor as DECSC and
    // switch to the alternate screen, cleared first) and "CSI ? 1049 l" (back to the normal
    // screen and restore the cursor). The alternate screen has no scrollback.
    let mut g = fed(6, 3, "$ ls\r\nfile\r\n$ top");
    let before = rows(&g);
    let cursor = g.cursor();
    g.feed(b"\x1b[?1049h");
    assert!(g.is_alternate_screen());
    assert_eq!(rows(&g), ["", "", ""]);
    g.feed(b"\x1b[Hone\r\ntwo\r\nthree\r\nfour\r\nfive");
    assert_eq!(rows(&g), ["three", "four", "five"]);
    assert_eq!(g.scrollback_len(), 0);
    g.feed(b"\x1b[?1049l");
    assert!(!g.is_alternate_screen());
    assert_eq!(rows(&g), before);
    assert_eq!(g.cursor(), cursor);
    // Entering it again starts blank.
    g.feed(b"\x1b[?1049h");
    assert_eq!(rows(&g), ["", "", ""]);
}

#[test]
fn modes_47_and_1047() {
    // provenance: derived from xterm ctlseqs: "CSI ? 47 h/l" switches to and from the alternate
    // screen without clearing or saving the cursor; "CSI ? 1047 l" clears the alternate screen
    // before switching back (so the next entry shows it blank only with 1049; 47 keeps it).
    let mut g = fed(4, 2, "n");
    g.feed(b"\x1b[?47hA\x1b[?47l");
    assert_eq!(rows(&g), ["n", ""]);
    // The cursor is shared (47 saves nothing), so the A went after the n's column.
    g.feed(b"\x1b[?47h");
    assert_eq!(rows(&g), [" A", ""]);
    g.feed(b"\x1b[?1047l");
    assert_eq!(rows(&g), ["n", ""]);
    g.feed(b"\x1b[?47h");
    assert_eq!(rows(&g), ["", ""]);
}

#[test]
fn cursor_visibility_and_mode_flags() {
    // provenance: derived from xterm ctlseqs: "CSI ? 25 l/h" hides and shows the cursor (DECTCEM),
    // "CSI ? 2004 h/l" sets bracketed paste mode, "CSI ? 1 h/l" is application cursor keys
    // (DECCKM).
    let mut g = grid(4, 2);
    assert!(g.cursor().visible && !g.bracketed_paste() && !g.application_cursor_keys());
    g.feed(b"\x1b[?25l\x1b[?2004h\x1b[?1h");
    assert!(!g.cursor().visible && g.bracketed_paste() && g.application_cursor_keys());
    g.feed(b"\x1b[?25h\x1b[?2004l\x1b[?1l");
    assert!(g.cursor().visible && !g.bracketed_paste() && !g.application_cursor_keys());
    assert_eq!(g.ignored_sequences(), 0);
}

#[test]
fn several_modes_in_one_sequence_apply_and_unknown_ones_are_counted() {
    // provenance: derived from xterm ctlseqs: "CSI ? Pm h" takes several modes. 1000 (mouse
    // tracking) is not supported here, so the sequence is counted while 25 and 2004 still apply.
    let mut g = grid(4, 2);
    g.feed(b"\x1b[?25l\x1b[?1000;25h\x1b[?2004;1000h");
    assert_eq!(g.ignored_sequences(), 2);
    assert!(g.cursor().visible && g.bracketed_paste());
}

#[test]
fn queries_are_answered_through_replies() {
    // provenance: derived from ECMA-48 DSR ("CSI 5 n" -> "CSI 0 n", "CSI 6 n" -> CPR "CSI r ; c R"
    // with 1-based row and column) and xterm ctlseqs "CSI c" (primary DA; a VT102 answers
    // "CSI ? 6 c").
    let mut g = fed(20, 10, "\x1b[3;5H\x1b[6n\x1b[5n\x1b[c");
    assert_eq!(g.take_replies(), b"\x1b[3;5R\x1b[0n\x1b[?6c");
    assert_eq!(g.take_replies(), Vec::<u8>::new());
    // Replies are bounded.
    let flood = "\x1b[6n".repeat(2000);
    g.feed(flood.as_bytes());
    assert!(g.take_replies().len() <= 4096);
}

#[test]
fn soft_and_full_reset() {
    // provenance: derived from xterm ctlseqs RIS ("ESC c": full reset) and DECSTR ("CSI ! p":
    // soft reset: modes, pen, margins, saved cursor; the screen is kept).
    let mut g = fed(5, 3, "abc\x1b[31m\x1b[?25l\x1b[2;3r");
    g.feed(b"\x1b[!p");
    assert!(g.cursor().visible);
    assert_eq!(row(&g, 0), "abc");
    g.feed(b"\x1b[1;1HX");
    assert_eq!(attr(&g, 0, 0).fg, TermColor::Default);
    g.feed(b"\x1bc");
    assert_eq!(rows(&g), ["", "", ""]);
    assert_eq!((g.cursor().row, g.cursor().col), (0, 0));
}

// ---- strings: OSC, DCS, APC ----

#[test]
fn osc_sets_the_title_with_bel_or_st() {
    // provenance: derived from xterm ctlseqs "OSC Ps ; Pt BEL" and "OSC Ps ; Pt ST" (ST is
    // ESC \): Ps 0 sets icon name and title, 2 the title. Control characters are removed.
    let g = fed(10, 2, "\x1b]0;kubectl: staging-eu\x07");
    assert_eq!(g.title(), Some("kubectl: staging-eu"));
    let g = fed(10, 2, "\x1b]2;a\x01bc\x1b\\X");
    assert_eq!(g.title(), Some("abc"));
    assert_eq!(row(&g, 0), "X");
    assert_eq!(g.ignored_sequences(), 0);
    assert_eq!(grid(3, 3).title(), None);
    // An empty title clears it.
    let g = fed(10, 2, "\x1b]0;x\x07\x1b]0;\x07");
    assert_eq!(g.title(), None);
}

#[test]
fn a_long_title_is_cut_and_a_long_osc_is_ignored() {
    // provenance: derived from rule D5 (bounded untrusted input): a title is kept to 256
    // characters; an OSC string over 2048 bytes is ignored whole and counted.
    let long = format!("\x1b]0;{}\x07", "t".repeat(300));
    let g = fed(10, 2, &long);
    assert_eq!(g.title().map(|t| t.chars().count()), Some(256));
    let huge = format!("\x1b]0;{}\x07", "t".repeat(5000));
    let g = fed(10, 2, &huge);
    assert_eq!(g.title(), None);
    assert_eq!(g.ignored_sequences(), 1);
    assert_eq!(g.ignored_bytes(), 5000 + 5);
}

#[test]
fn other_osc_sequences_are_ignored_and_counted() {
    // provenance: derived from xterm ctlseqs: OSC 52 sets the clipboard, OSC 8 is a hyperlink and
    // OSC 7 the working directory. None is honoured here (a program must not write the user's
    // clipboard through terminal output), so they are counted and nothing is drawn.
    let g = fed(
        10,
        1,
        "a\x1b]52;c;aGk=\x07\x1b]8;;http://example.com\x1b\\b\x1b]7;file:///tmp\x07",
    );
    assert_eq!(row(&g, 0), "ab");
    assert_eq!(g.ignored_sequences(), 3);
    assert_eq!(g.title(), None);
}

#[test]
fn dcs_sos_pm_and_apc_strings_are_skipped_and_counted() {
    // provenance: derived from ECMA-48 and the DEC parser model: DCS (ESC P), SOS (ESC X), PM
    // (ESC ^) and APC (ESC _) strings run to ST and carry data no screen draws. Bytes inside,
    // including BEL (which ends only an OSC) and printable text, are not interpreted.
    let g = fed(
        10,
        1,
        "a\x1bP1;2|data\x07 31m\x1b\\b\x1b_Gf=100;AAAA\x1b\\c\x1bXs\x1b\\\x1b^p\x1b\\d",
    );
    assert_eq!(row(&g, 0), "abcd");
    assert_eq!(g.ignored_sequences(), 4);
}

#[test]
fn an_escape_inside_a_string_ends_it_and_starts_a_new_sequence() {
    // provenance: derived from the DEC parser model (`vt100.net/emu/dec_ansi_parser`): ESC in a
    // string state leaves it for the escape state, so an ESC that is not followed by `\` aborts
    // the string and what follows is read as a new sequence. The aborted string is counted.
    let g = fed(10, 1, "\x1bPabc\x1b[31mZ");
    assert_eq!(row(&g, 0), "Z");
    assert_eq!(attr(&g, 0, 0).fg, TermColor::Indexed(1));
    assert_eq!(g.ignored_sequences(), 1);
    let g = fed(10, 1, "\x1b]0;title\x1b[32mZ");
    assert_eq!(g.title(), None);
    assert_eq!(attr(&g, 0, 0).fg, TermColor::Indexed(2));
    assert_eq!(g.ignored_sequences(), 1);
}

// ---- unknown and malformed sequences ----

#[test]
fn unknown_sequences_are_never_drawn() {
    // provenance: derived from the rule that unknown sequences are ignored and counted: a CSI
    // with an unassigned final byte, a private marker, an intermediate, an ESC with a final that
    // is not handled, and a stray ST.
    let g = fed(
        10,
        1,
        "a\x1b[99zb\x1b[?7777zc\x1b[1 qd\x1bZe\x1b\\f\x1b[>0cg",
    );
    assert_eq!(row(&g, 0), "abcdefg");
    assert_eq!(g.ignored_sequences(), 6);
    // Bytes counted: 5 + 8 + 5 + 2 + 2 + 5.
    assert_eq!(g.ignored_bytes(), 27);
}

#[test]
fn escape_cancel_and_substitute_abandon_a_sequence() {
    // provenance: derived from ECMA-48 CAN and SUB and the DEC parser model: CAN (0x18) and SUB
    // (0x1A) cancel a sequence in progress; ESC inside a sequence starts a new one.
    let g = fed(10, 1, "a\x1b[31\x18b\x1b[3\x1a\x1b[32mc");
    assert_eq!(row(&g, 0), "abc");
    assert_eq!(attr(&g, 0, 2).fg, TermColor::Indexed(2));
    assert_eq!(g.ignored_sequences(), 2);
}

#[test]
fn c0_controls_inside_a_sequence_are_executed() {
    // provenance: derived from the DEC parser model: C0 controls are executed in the middle of a
    // CSI without ending it.
    let g = fed(10, 2, "\x1b[3\n1mA");
    assert_eq!(row(&g, 1), "A");
    assert_eq!(attr(&g, 1, 0).fg, TermColor::Indexed(1));
}

#[test]
fn too_many_parameters_make_the_sequence_ignored() {
    // provenance: derived from rule D5 (bounded untrusted input): a CSI with more than 32
    // parameters is ignored whole, so nothing is half applied.
    let many = format!("\x1b[{}m", "1;".repeat(40));
    let g = fed(5, 1, &format!("{many}A"));
    assert_eq!(g.ignored_sequences(), 1);
    assert_eq!(attr(&g, 0, 0).attrs, TermAttrs::NONE);
}

#[test]
fn a_sequence_split_across_feeds_continues() {
    // provenance: derived from the stream nature of a pty: reads end anywhere.
    let mut g = grid(10, 1);
    g.feed(b"\x1b[3");
    g.feed(b"1;1");
    g.feed(b"m");
    g.feed(b"A");
    assert_eq!(attr(&g, 0, 0).fg, TermColor::Indexed(1));
    assert!(attr(&g, 0, 0).attrs.contains(TermAttrs::BOLD));
    let mut g = grid(10, 1);
    let bytes = "é日".as_bytes();
    for b in bytes {
        g.feed(std::slice::from_ref(b));
    }
    assert_eq!(row(&g, 0), "é日");
}

// ---- characters ----

#[test]
fn utf8_is_decoded_and_bad_utf8_becomes_the_replacement_character() {
    // provenance: derived from RFC 3629: 'é' is C3 A9; a lone continuation byte, a lead byte
    // cut short by ASCII, an overlong encoding (C0 80) and an encoded surrogate (ED A0 80) are
    // invalid and each is shown as U+FFFD, never as the wrong character.
    let mut g = grid(20, 1);
    g.feed(b"\xc3\xa9");
    g.feed(b"\x80");
    g.feed(b"\xe2\x82x");
    g.feed(b"\xc0\x80");
    g.feed(b"\xed\xa0\x80");
    assert_eq!(row(&g, 0), "é\u{FFFD}\u{FFFD}x\u{FFFD}\u{FFFD}\u{FFFD}");
}

#[test]
fn a_four_byte_character_and_an_escape_cutting_one_short() {
    // provenance: derived from RFC 3629: U+1F642 is F0 9F 99 82 (width 2 per UAX #11). An ESC
    // arriving inside a multi-byte character shows U+FFFD and then starts the sequence.
    let g = fed(6, 1, "\u{1F642}");
    assert_eq!(g.cell(0, 0).map(|c| c.ch), Some('\u{1F642}'));
    assert!(g.cell(0, 1).is_some_and(|c| c.is_tail()));
    let mut g = grid(6, 1);
    g.feed(b"\xe2\x82\x1b[31mA");
    assert_eq!(row(&g, 0), "\u{FFFD}A");
    assert_eq!(attr(&g, 0, 1).fg, TermColor::Indexed(1));
}

#[test]
fn a_wide_character_takes_two_cells() {
    // provenance: derived from UAX #11: U+65E5 (CJK ideograph) and U+FF21 (fullwidth A) are
    // wide, so each takes two cells; the cursor advances by two; 'é' takes one.
    let g = fed(8, 1, "日Aé");
    assert_eq!(g.cell(0, 0).map(|c| c.ch), Some('日'));
    assert!(g.cell(0, 1).is_some_and(|c| c.is_tail()));
    assert_eq!(g.cell(0, 2).map(|c| c.ch), Some('A'));
    assert_eq!(g.cell(0, 3).map(|c| c.ch), Some('é'));
    assert_eq!(at(&g, 0, 0), (0, 4));
    let g = fed(8, 1, "\u{FF21}");
    assert_eq!(at(&g, 0, 0), (0, 2));
}

#[test]
fn a_wide_character_that_does_not_fit_wraps() {
    // provenance: derived from xterm behaviour for a wide character in the last column (it wraps
    // to the next line whole; the last cell stays blank), with autowrap on.
    let g = fed(4, 2, "abc日");
    assert_eq!(rows(&g), ["abc", "日"]);
    assert_eq!(g.cell(0, 3).map(|c| c.ch), Some(' '));
}

#[test]
fn overwriting_half_of_a_wide_character_blanks_the_other_half() {
    // provenance: derived from the rule that a cell grid must never hold half a wide character
    // (it would draw wrongly): overwriting either half blanks the other.
    let g = fed(6, 1, "日\x1b[1;2Hx");
    assert_eq!(g.cell(0, 0).map(|c| c.ch), Some(' '));
    assert_eq!(g.cell(0, 1).map(|c| c.ch), Some('x'));
    let g = fed(6, 1, "日\x1b[1;1Hx");
    assert_eq!(g.cell(0, 0).map(|c| c.ch), Some('x'));
    assert_eq!(g.cell(0, 1).map(|c| c.ch), Some(' '));
    // Erasing or deleting through one half does too.
    let g = fed(6, 1, "a日b\x1b[1;3H\x1b[K");
    assert_eq!(row(&g, 0), "a");
    let g = fed(6, 1, "a日b\x1b[1;2H\x1b[P");
    assert_eq!(row(&g, 0), "a b");
    let g = fed(6, 1, "a日b\x1b[1;1H\x1b[P");
    assert_eq!(row(&g, 0), "日b");
}

#[test]
fn zero_width_characters_are_counted_not_drawn() {
    // provenance: derived from UAX #11 / Unicode: U+0301 (combining acute) takes no cell. A cell
    // holds one character, so the mark cannot be drawn and is counted instead of being lost
    // silently.
    let g = fed(6, 1, "e\u{0301}x");
    assert_eq!(row(&g, 0), "ex");
    assert_eq!(g.ignored_sequences(), 1);
    assert_eq!(g.ignored_bytes(), 2);
}

#[test]
fn the_line_drawing_set_maps_to_box_characters() {
    // provenance: derived from xterm ctlseqs "ESC ( 0" (DEC Special Character and Line Drawing
    // Set: l q k x m j are the corners and lines) and "ESC ( B" (back to US ASCII).
    let g = fed(10, 3, "\x1b(0lqk\r\nx x\r\nmqj\x1b(Bx");
    assert_eq!(rows(&g), ["┌─┐", "│ │", "└─┘x"]);
}

// ---- resize ----

#[test]
fn resize_keeps_the_top_left_and_the_cursor_inside() {
    // provenance: derived from the documented contract (kept as far as it fits, top left, no
    // reflow): a grid resized smaller cuts columns and the bottom rows (the cursor is not at
    // the bottom), a larger one gets blanks.
    let mut g = fed(6, 3, "abcdef\r\nghijkl");
    g.feed(b"\x1b[1;6H");
    g.resize(TermSize::new(3, 2));
    assert_eq!(rows(&g), ["abc", "ghi"]);
    assert_eq!(at(&g, 0, 0), (0, 2));
    check(&g);
    g.resize(TermSize::new(5, 4));
    assert_eq!(rows(&g), ["abc", "ghi", "", ""]);
    assert_eq!(g.size(), TermSize::new(5, 4));
    check(&g);
}

#[test]
fn a_shorter_screen_pushes_the_top_lines_up_when_the_cursor_is_at_the_bottom() {
    // provenance: derived from the contract above and xterm's behaviour: with the cursor on the
    // last row, shrinking the screen scrolls the top lines into the scrollback so the cursor's
    // line stays visible.
    let mut g = fed(4, 3, "a\r\nb\r\nc");
    g.resize(TermSize::new(4, 2));
    assert_eq!(rows(&g), ["b", "c"]);
    assert_eq!(g.scrollback_len(), 1);
    assert_eq!(at(&g, 0, 0).0, 1);
    check(&g);
}

#[test]
fn resize_cuts_wide_characters_cleanly_and_resets_the_region() {
    // provenance: derived from the no-half-wide-characters rule and xterm: a resize drops the
    // scroll region.
    let mut g = fed(6, 3, "ab日\x1b[2;3r");
    g.resize(TermSize::new(3, 3));
    assert_eq!(row(&g, 0), "ab");
    check(&g);
    g.feed(b"\x1b[3;1H\n");
    assert_eq!(g.scrollback_len(), 1);
}

#[test]
fn sizes_are_never_zero_and_never_huge() {
    // provenance: derived from rule D5 (bounded memory): TermSize is at least 1 by 1; the grid
    // clamps at 1000 by 1000 whatever is asked.
    let g = TermGrid::new(TermSize::new(0, 0));
    assert_eq!(g.size(), TermSize::new(1, 1));
    let g = TermGrid::new(TermSize {
        cols: u16::MAX,
        rows: u16::MAX,
    });
    assert_eq!(g.size(), TermSize::new(1000, 1000));
    let mut g = grid(4, 4);
    g.resize(TermSize {
        cols: u16::MAX,
        rows: 3,
    });
    assert_eq!(g.size(), TermSize::new(1000, 3));
    // One cell wide: a wide character cannot fit and is counted.
    let mut g = grid(1, 2);
    g.feed("日a".as_bytes());
    assert_eq!(row(&g, 0), "a");
    assert_eq!(g.ignored_sequences(), 1);
}

#[test]
fn cell_is_none_outside_the_grid() {
    // provenance: derived from the interface contract in step 0.
    let g = grid(80, 24);
    assert_eq!(g.cell(0, 0), Some(TermCell::BLANK));
    assert_eq!(g.cell(24, 0), None);
    assert_eq!(g.cell(0, 80), None);
    assert!(g.unsupported().is_none());
}

// ---- a realistic transcript ----

#[test]
fn a_top_like_full_screen_redraw() {
    // provenance: derived by hand from what `top` sends (terminfo xterm-256color: smcup =
    // "ESC [ ? 1049 h ESC [ 22 ; 0 ; 0 t", home = "ESC [ H", ed = "ESC [ J", el = "ESC [ K",
    // sgr0 = "ESC ( B ESC [ m", rev = "ESC [ 7 m", civis = "ESC [ ? 25 l"). The window-title
    // stack sequences "CSI 22 ; 0 ; 0 t" are not supported and are counted.
    let mut g = fed(20, 4, "$ top\r\n");
    g.feed(b"\x1b[?1049h\x1b[22;0;0t\x1b[?25l\x1b[H\x1b[J");
    g.feed(b"top - up 3 days\x1b[K\r\n");
    g.feed(b"\x1b[7m PID  CMD\x1b(B\x1b[m\x1b[K\r\n");
    g.feed(b"\x1b[1m 42\x1b(B\x1b[m  init\x1b[K\r\n");
    assert_eq!(rows(&g), ["top - up 3 days", " PID  CMD", " 42  init", ""]);
    assert!(attr(&g, 1, 1).attrs.contains(TermAttrs::INVERSE));
    assert_eq!(attr(&g, 1, 11).attrs, TermAttrs::NONE);
    assert!(attr(&g, 2, 1).attrs.contains(TermAttrs::BOLD));
    assert!(!g.cursor().visible);
    // A second frame redraws in place.
    g.feed(b"\x1b[H\x1b[2;1H\x1b[K\x1b[3;1H\x1b[Kdone");
    assert_eq!(row(&g, 2), "done");
    g.feed(b"\x1b[?25h\x1b[?1049l");
    assert_eq!(rows(&g), ["$ top", "", "", ""]);
    assert_eq!(g.ignored_sequences(), 1);
    check(&g);
}

// ---- fuzz-style ----

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        // The constants of Knuth's MMIX LCG; any fixed generator would do.
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const TOKENS: &[&[u8]] = &[
    b"\x1b[",
    b"\x1b]",
    b"\x1bP",
    b"\x1b_",
    b"\x1b(",
    b"\x1b\\",
    b"\x07",
    b"\x18",
    b"\x1a",
    b"\x1b",
    b";",
    b":",
    b"?",
    b"!",
    b" ",
    b"0",
    b"1",
    b"9",
    b"38;5;",
    b"38;2;",
    b"4:3",
    b"m",
    b"H",
    b"J",
    b"K",
    b"r",
    b"h",
    b"l",
    b"A",
    b"B",
    b"C",
    b"D",
    b"L",
    b"M",
    b"P",
    b"X",
    b"@",
    b"S",
    b"T",
    b"b",
    b"n",
    b"c",
    b"1049",
    b"47",
    b"1047",
    b"25",
    b"2004",
    b"99999",
    b"\r",
    b"\n",
    b"\t",
    b"\x08",
    "日".as_bytes(),
    "é".as_bytes(),
    b"\xe2\x82",
    b"\xff",
    b"\x80",
    b"text",
];

fn random_bytes(rng: &mut Lcg, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        if rng.below(4) == 0 {
            out.push(u8::try_from(rng.below(256)).unwrap_or(0));
        } else {
            let at = usize::try_from(rng.below(TOKENS.len() as u64)).unwrap_or(0);
            if let Some(token) = TOKENS.get(at) {
                out.extend_from_slice(token);
            }
        }
    }
    out
}

#[test]
fn arbitrary_bytes_never_panic_and_keep_the_grid_consistent() {
    // provenance: derived from rule D5 and B2: terminal output is untrusted and the model must
    // not panic on any input. A fixed-seed generator feeds random bytes and token soup in random
    // chunks, with random resizes, and the grid's invariants (row and column counts, cursor and
    // region in range, no half wide characters, scrollback within its limit) are checked.
    for seed in 1..=8_u64 {
        let mut rng = Lcg(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut g = TermGrid::with_scrollback_limit(TermSize::new(40, 12), 50);
        for step in 0..400 {
            let len = usize::try_from(rng.below(300)).unwrap_or(0) + 1;
            let bytes = random_bytes(&mut rng, len);
            for chunk in bytes.chunks(usize::try_from(rng.below(40)).unwrap_or(0) + 1) {
                g.feed(chunk);
            }
            if step % 40 == 0 {
                let cols = u16::try_from(rng.below(90)).unwrap_or(1);
                let rows = u16::try_from(rng.below(40)).unwrap_or(1);
                g.resize(TermSize::new(cols, rows));
            }
            let _ = g.take_replies();
            check(&g);
        }
        // Pathological sizes (no bytes at the largest: each full-screen op is a million cells,
        // slow in a debug build).
        if seed == 1 {
            g.resize(TermSize {
                cols: u16::MAX,
                rows: u16::MAX,
            });
            assert_eq!(g.size(), TermSize::new(1000, 1000));
        }
        g.resize(TermSize::new(200, 100));
        g.feed(&random_bytes(&mut rng, 500));
        g.resize(TermSize::new(0, 0));
        g.feed(&random_bytes(&mut rng, 500));
        check(&g);
    }
}

#[test]
fn every_short_escape_sequence_is_survived() {
    // provenance: derived from rule D5: all two-byte and three-byte escape openers with every
    // final byte, in a grid of one cell and of a normal size.
    for (cols, rows) in [(1, 1), (80, 24)] {
        let mut g = grid(cols, rows);
        for opener in [
            &b"\x1b"[..],
            b"\x1b[",
            b"\x1b[?",
            b"\x1b[1;2",
            b"\x1b]",
            b"\x1bP",
            b"\x1b(",
        ] {
            for last in 0..=255_u8 {
                g.feed(opener);
                g.feed(&[last]);
                g.feed(b"\x1b\\x");
            }
        }
        check(&g);
    }
}

#[test]
fn the_ignored_byte_count_never_goes_down_and_big_input_is_cheap() {
    // provenance: derived from rule D3: counters only grow. 1 MiB of unknown sequences leaves
    // the parser in a sane state and counts every sequence.
    let mut g = grid(80, 24);
    let unit = b"\x1b[99z";
    let big: Vec<u8> = unit
        .iter()
        .copied()
        .cycle()
        .take(unit.len() * 100_000)
        .collect();
    let mut last = 0;
    for chunk in big.chunks(4096) {
        g.feed(chunk);
        assert!(g.ignored_bytes() >= last);
        last = g.ignored_bytes();
    }
    assert_eq!(g.ignored_sequences(), 100_000);
    assert_eq!(g.ignored_bytes(), 500_000);
    g.feed(b"ok");
    assert_eq!(row(&g, 0), "ok");
}
