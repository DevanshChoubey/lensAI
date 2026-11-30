//! Tests of the VT model.
//!
//! Provenance: every expected value is `derived` by hand from the documents named next to each
//! test: ECMA-48 (5th edition, 1991), the xterm control sequences document
//! (<https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>), the DEC ANSI parser model
//! (`vt100.net/emu/dec_ansi_parser`), RFC 3629 (UTF-8) and UAX #11 (East Asian Width).
//!
//! Read on 2026-11-29: the xterm document's entries for DECSTBM, DECSET 1, 7, 25, 47, 1047,
//! 1048, 1049 and 2004, CUU, CUD, REP and primary DA (first 100,000 characters of the page).
//! Not re-read: ECMA-48, the DEC parser model, RFC 3629, UAX #11, and the xterm details beyond
//! those entries (the clamp of an oversized DECSTBM bottom margin, and background colour
//! erase, are xterm's behaviour as the author knows it). Tests that rest on those are
//! `derived` from the author's earlier reading and a reviewer should re-check them; sequences
//! are named by mnemonic, with no section numbers.

use super::*;

mod attrs;
mod basic;
mod fuzz;
mod input;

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

fn attr(g: &TermGrid, r: u16, c: u16) -> TermCell {
    g.cell(r, c).unwrap_or(TermCell::BLANK)
}
