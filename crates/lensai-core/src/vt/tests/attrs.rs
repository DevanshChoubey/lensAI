//! See the provenance note in `tests/mod.rs`.

use super::*;

// ---- SGR ----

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
    // provenance: derived from xterm ctlseqs DECSTBM and xterm's behaviour: a top that is not
    // above the bottom is ignored; a bottom past the last row is cut to the last row. "CSI r"
    // resets the region.
    let mut g = fed(3, 5, "");
    g.feed(b"\x1b[4;2r\x1b[3;3r\x1b[9;99r");
    assert_eq!(g.ignored_sequences(), 3);
    // Clamped, not ignored: rows 2 to 5.
    g.feed(b"\x1b[2;99r");
    assert_eq!(g.ignored_sequences(), 3);
    g.feed(b"\x1b[5;1H\n");
    assert_eq!(g.scrollback_len(), 0);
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
