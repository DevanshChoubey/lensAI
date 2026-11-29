//! What each parsed event does to the screen. The sequences are those of ECMA-48 (5th edition,
//! 1991) and the xterm control sequences document (invisible-island.net/xterm/ctlseqs). Anything
//! not listed here is reported as not handled, and the caller counts it as ignored.

use super::parser::{Csi, Esc, Event, Param};
use super::screen::{MAX_TITLE, Pen, Term};
use super::{TermAttrs, TermColor};

impl Term {
    /// Applies one parsed event.
    pub(super) fn handle(&mut self, event: Event) {
        match event {
            Event::Print(ch) => self.print(ch),
            Event::Execute(byte) => {
                if !self.execute(byte) {
                    self.ignore(1);
                }
            }
            Event::Csi(csi) => {
                if !self.csi(&csi) {
                    self.ignore(csi.len);
                }
            }
            Event::Esc(esc) => {
                if !self.esc(esc) {
                    self.ignore(esc.len);
                }
            }
            Event::Osc { data, len } => {
                if !self.osc(&data) {
                    self.ignore(len);
                }
            }
            Event::Ignored { len } => self.ignore(len),
        }
    }

    /// C0 controls. Returns whether the control is one this model handles.
    fn execute(&mut self, byte: u8) -> bool {
        match byte {
            // NUL is padding, BEL has no screen effect here.
            0x00 | 0x07 => {}
            0x08 => self.backspace(),
            0x09 => self.tab_forward(1),
            // LF, VT and FF all move down; the tty driver adds the carriage return.
            0x0A..=0x0C => self.index(),
            0x0D => self.carriage_return(),
            _ => return false,
        }
        true
    }

    fn esc(&mut self, esc: Esc) -> bool {
        let inter = esc.inter.get(..esc.n_inter).unwrap_or(&[]);
        match (inter, esc.fin) {
            ([], b'7') => self.save_cursor(),
            ([], b'8') => self.restore_cursor(),
            ([], b'D') => self.index(),
            ([], b'E') => {
                self.index();
                self.carriage_return();
            }
            ([], b'M') => self.reverse_index(),
            ([], b'c') => self.full_reset(),
            // G0 designation: the DEC special graphics set (xterm ctlseqs, "ESC ( C").
            ([b'('], b'0') => self.graphics = true,
            ([b'('], b'B') => self.graphics = false,
            _ => return false,
        }
        true
    }

    fn osc(&mut self, data: &[u8]) -> bool {
        let (number, text) = match data.iter().position(|b| *b == b';') {
            Some(at) => (
                data.get(..at).unwrap_or(&[]),
                data.get(at + 1..).unwrap_or(&[]),
            ),
            None => (data, &[][..]),
        };
        match number {
            // 0 sets the icon name and the title, 2 the title (xterm ctlseqs, "OSC Ps ; Pt").
            b"0" | b"2" => {
                let title: String = String::from_utf8_lossy(text)
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_TITLE)
                    .collect();
                self.title = (!title.is_empty()).then_some(title);
                true
            }
            _ => false,
        }
    }

    // ---- CSI ----

    fn csi(&mut self, csi: &Csi) -> bool {
        let inter = csi.inter.get(..csi.n_inter).unwrap_or(&[]);
        match (csi.marker, inter) {
            (None, []) => self.csi_cursor(csi) || self.csi_erase_edit(csi) || self.csi_other(csi),
            (Some(b'?'), []) => match csi.fin {
                b'h' => self.modes(csi, true),
                b'l' => self.modes(csi, false),
                _ => false,
            },
            (None, [b'!']) if csi.fin == b'p' => {
                self.soft_reset();
                true
            }
            _ => false,
        }
    }

    fn csi_cursor(&mut self, csi: &Csi) -> bool {
        let n = usize::from(csi.num(0, 1));
        match csi.fin {
            // CUU stops at the top margin when the cursor is inside the region, else at the
            // screen's edge (xterm ctlseqs, "CSI Ps A"); CUD likewise at the bottom margin.
            b'A' => {
                let limit = if self.row >= self.top { self.top } else { 0 };
                self.row = self.row.saturating_sub(n).max(limit);
                self.wrap_pending = false;
            }
            b'B' | b'e' => {
                let limit = if self.row <= self.bottom {
                    self.bottom
                } else {
                    self.rows - 1
                };
                self.row = self.row.saturating_add(n).min(limit);
                self.wrap_pending = false;
            }
            b'C' | b'a' => self.move_to(self.row, self.col.saturating_add(n)),
            b'D' => self.move_to(self.row, self.col.saturating_sub(n)),
            b'E' => self.move_to(self.row.saturating_add(n), 0),
            b'F' => self.move_to(self.row.saturating_sub(n), 0),
            b'G' | b'`' => self.move_to(self.row, n.saturating_sub(1)),
            b'd' => self.move_to(n.saturating_sub(1), self.col),
            b'H' | b'f' => {
                let col = usize::from(csi.num(1, 1));
                self.move_to(n.saturating_sub(1), col.saturating_sub(1));
            }
            b'I' => self.tab_forward(n),
            b'Z' => self.tab_back(n),
            _ => return false,
        }
        true
    }

    fn csi_erase_edit(&mut self, csi: &Csi) -> bool {
        let n = usize::from(csi.num(0, 1));
        let mode = csi.get(0).unwrap_or(0);
        let (row, col, cols, rows) = (self.row, self.col, self.cols, self.rows);
        match csi.fin {
            b'J' => match mode {
                0 => {
                    self.erase_cells(row, col, cols);
                    self.erase_rows(row + 1, rows);
                }
                1 => {
                    self.erase_rows(0, row);
                    self.erase_cells(row, 0, col + 1);
                }
                2 => self.erase_rows(0, rows),
                3 => {
                    self.erase_rows(0, rows);
                    self.scrollback.clear();
                }
                _ => return false,
            },
            b'K' => match mode {
                0 => self.erase_cells(row, col, cols),
                1 => self.erase_cells(row, 0, col + 1),
                2 => self.erase_cells(row, 0, cols),
                _ => return false,
            },
            b'X' => self.erase_cells(row, col, col.saturating_add(n)),
            b'@' => self.insert_chars(n),
            b'P' => self.delete_chars(n),
            b'L' => self.insert_lines(n),
            b'M' => self.delete_lines(n),
            b'S' => self.scroll_up(self.top, self.bottom, n),
            b'T' => self.scroll_down(self.top, self.bottom, n),
            _ => return false,
        }
        true
    }

    fn csi_other(&mut self, csi: &Csi) -> bool {
        match csi.fin {
            b'm' => self.sgr(csi),
            b'r' => self.set_margins(csi),
            b's' if csi.params().is_empty() => {
                self.save_cursor();
                true
            }
            b'u' if csi.params().is_empty() => {
                self.restore_cursor();
                true
            }
            b'b' => {
                // REP: repeat the last printed character, at most one line's worth (an 8-byte
                // sequence must not cost a screenful of work, rule D5).
                let n = usize::from(csi.num(0, 1)).min(self.cols);
                if let Some(ch) = self.last_char {
                    for _ in 0..n {
                        self.print(ch);
                    }
                }
                true
            }
            b'n' => self.status_report(csi),
            b'c' if csi.get(0).unwrap_or(0) == 0 => {
                // Primary device attributes: answer as a VT102 (xterm ctlseqs, "CSI Ps c").
                self.reply(b"\x1b[?6c");
                true
            }
            _ => false,
        }
    }

    fn status_report(&mut self, csi: &Csi) -> bool {
        match csi.get(0) {
            Some(5) => {
                self.reply(b"\x1b[0n");
                true
            }
            Some(6) => {
                let text = format!("\x1b[{};{}R", self.row + 1, self.col + 1);
                self.reply(text.as_bytes());
                true
            }
            _ => false,
        }
    }

    /// DECSTBM: `CSI top ; bottom r`. A bottom past the last row is cut to it; a pair whose top
    /// is not above the bottom is refused; a valid one homes the cursor.
    fn set_margins(&mut self, csi: &Csi) -> bool {
        let top = usize::from(csi.num(0, 1));
        let bottom = match csi.get(1).filter(|v| *v != 0) {
            Some(v) => usize::from(v).min(self.rows),
            None => self.rows,
        };
        if top >= bottom {
            return false;
        }
        self.top = top.saturating_sub(1);
        self.bottom = bottom.saturating_sub(1);
        self.move_to(0, 0);
        true
    }

    /// DECSET and DECRST. Returns false when any listed mode is not supported; the supported
    /// ones are still applied.
    fn modes(&mut self, csi: &Csi, on: bool) -> bool {
        let mut all = true;
        for param in csi.params() {
            match param.value {
                1 => self.app_cursor = on,
                7 => self.autowrap = on,
                25 => self.visible = on,
                // 47 and 1047 switch screens; 1047 clears the alternate screen when it is left.
                47 => self.set_alt(on, false),
                1047 => {
                    if !on && self.on_alt {
                        self.set_alt(true, true);
                    }
                    self.set_alt(on, false);
                }
                // 1048 saves or restores the cursor; 1049 is 1048 and 1047 together.
                1048 => {
                    if on {
                        self.save_cursor();
                    } else {
                        self.restore_cursor();
                    }
                }
                1049 => {
                    if on {
                        self.saved_1049 = self.snapshot();
                        self.set_alt(true, true);
                    } else {
                        self.set_alt(false, false);
                        let saved = self.saved_1049;
                        self.apply(saved);
                    }
                }
                2004 => self.bracketed_paste = on,
                _ => all = false,
            }
        }
        all && !csi.params().is_empty()
    }

    // ---- SGR ----

    fn sgr(&mut self, csi: &Csi) -> bool {
        let params = csi.params();
        if params.is_empty() {
            self.pen = Pen::DEFAULT;
            return true;
        }
        let mut all = true;
        let mut i = 0;
        while i < params.len() {
            let Some(p) = params.get(i) else {
                break;
            };
            i += 1;
            match p.value {
                38 | 48 | 58 => {
                    let (colour, used) = extended_colour(params.get(i..).unwrap_or(&[]));
                    i += used;
                    match (p.value, colour) {
                        (38, Some(c)) => self.pen.fg = c,
                        (48, Some(c)) => self.pen.bg = c,
                        // 58 sets the underline colour, which the grid does not keep.
                        (_, _) => all = false,
                    }
                    if colour.is_none() {
                        // The arguments are unreadable, so where the next attribute starts is
                        // not known: stop rather than guess.
                        return false;
                    }
                }
                4 => {
                    // `4:0` is no underline and `4:n` a style; every style draws as underline.
                    let style = params.get(i).filter(|n| n.colon).map(|n| n.value);
                    if style.is_some() {
                        i += 1;
                    }
                    self.set_attr(TermAttrs::UNDERLINE, style != Some(0));
                }
                v => all &= self.sgr_one(v),
            }
        }
        all
    }

    fn set_attr(&mut self, attr: TermAttrs, on: bool) {
        self.pen.attrs = if on {
            self.pen.attrs.with(attr)
        } else {
            self.pen.attrs.without(attr)
        };
    }

    /// One SGR code with no arguments; false when this model does not draw it.
    fn sgr_one(&mut self, code: u16) -> bool {
        match code {
            0 => self.pen = Pen::DEFAULT,
            1 => self.set_attr(TermAttrs::BOLD, true),
            2 => self.set_attr(TermAttrs::DIM, true),
            3 => self.set_attr(TermAttrs::ITALIC, true),
            7 => self.set_attr(TermAttrs::INVERSE, true),
            9 => self.set_attr(TermAttrs::STRIKETHROUGH, true),
            22 => {
                self.set_attr(TermAttrs::BOLD, false);
                self.set_attr(TermAttrs::DIM, false);
            }
            23 => self.set_attr(TermAttrs::ITALIC, false),
            24 => self.set_attr(TermAttrs::UNDERLINE, false),
            27 => self.set_attr(TermAttrs::INVERSE, false),
            29 => self.set_attr(TermAttrs::STRIKETHROUGH, false),
            30..=37 => self.pen.fg = TermColor::Indexed(small(code - 30)),
            39 => self.pen.fg = TermColor::Default,
            40..=47 => self.pen.bg = TermColor::Indexed(small(code - 40)),
            49 => self.pen.bg = TermColor::Default,
            90..=97 => self.pen.fg = TermColor::Indexed(small(code - 90 + 8)),
            100..=107 => self.pen.bg = TermColor::Indexed(small(code - 100 + 8)),
            // Blink, conceal, double underline, overline, fonts and the rest are not drawn.
            _ => return false,
        }
        true
    }
}

fn small(v: u16) -> u8 {
    u8::try_from(v).unwrap_or(u8::MAX)
}

/// Reads the arguments of SGR 38, 48 or 58 from the parameters after it: `5;n` or
/// `2;r;g;b` with semicolons, `5:n` or `2:[colourspace:]r:g:b` with colons. Returns the colour
/// (None when the arguments are missing or out of range) and how many parameters were used.
fn extended_colour(rest: &[Param]) -> (Option<TermColor>, usize) {
    let colon = rest.first().is_some_and(|p| p.colon);
    let take = if colon {
        rest.iter().take_while(|p| p.colon).count()
    } else {
        match rest.first().map(|p| p.value) {
            Some(5) => 2,
            Some(2) => 4,
            _ => 1,
        }
    };
    let used = take.min(rest.len());
    let args: Vec<u16> = rest
        .get(..used)
        .unwrap_or(&[])
        .iter()
        .map(|p| p.value)
        .collect();
    let byte = |v: Option<&u16>| v.and_then(|v| u8::try_from(*v).ok());
    let colour = match args.as_slice() {
        [5, n] => byte(Some(n)).map(TermColor::Indexed),
        // With a colon the colour space id may sit between the 2 and the channels.
        [2, r, g, b] | [2, _, r, g, b] if colon || args.len() == 4 => {
            match (byte(Some(r)), byte(Some(g)), byte(Some(b))) {
                (Some(r), Some(g), Some(b)) => Some(TermColor::Rgb(r, g, b)),
                _ => None,
            }
        }
        _ => None,
    };
    (colour, used)
}
