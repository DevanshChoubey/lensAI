//! See the provenance note in `tests/mod.rs`.

use super::*;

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
