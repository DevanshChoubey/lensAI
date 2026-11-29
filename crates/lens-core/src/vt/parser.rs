//! The byte-level parser: a state machine after the DEC ANSI parser model
//! (`vt100.net/emu/dec_ansi_parser`) with UTF-8 decoding in the ground state.
//!
//! It turns bytes into [`Event`]s and knows nothing of the screen, so a different parser (the
//! `vte` crate, whose callbacks are the same shape: print, execute, CSI, ESC, OSC) can replace it
//! without touching [`super::TermGrid`]'s callers.
//!
//! Only the 7-bit forms are recognised: a C1 control is never honoured, whether sent as a raw
//! byte (which is not valid UTF-8 anyway) or as an encoded character. DCS, SOS, PM and APC
//! strings are skipped to their terminator without being stored. Parameters, intermediates and
//! OSC text are bounded, so hostile output cannot make the parser allocate without bound.

/// Most parameters kept for one CSI sequence; a sequence with more is ignored.
pub(super) const MAX_PARAMS: usize = 32;
/// Most OSC payload bytes kept; a longer one is ignored.
const MAX_OSC: usize = 2048;
/// The replacement character printed for invalid UTF-8.
const REPLACEMENT: char = '\u{FFFD}';

/// One CSI parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Param {
    /// The value; an empty parameter is 0; values over 65535 stay at 65535.
    pub(super) value: u16,
    /// Whether it was joined to the previous parameter with `:` (a sub-parameter).
    pub(super) colon: bool,
}

/// A complete CSI sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Csi {
    /// The private marker (`<`, `=`, `>` or `?`) when the sequence had one.
    pub(super) marker: Option<u8>,
    params: [Param; MAX_PARAMS],
    count: usize,
    /// Intermediate bytes (`0x20..=0x2F`), at most two.
    pub(super) inter: [u8; 2],
    pub(super) n_inter: usize,
    /// The final byte.
    pub(super) fin: u8,
    /// Bytes the sequence took, for the ignored count.
    pub(super) len: usize,
}

impl Csi {
    fn new() -> Self {
        Self {
            marker: None,
            params: [Param::default(); MAX_PARAMS],
            count: 0,
            inter: [0; 2],
            n_inter: 0,
            fin: 0,
            len: 0,
        }
    }

    /// The parameters present.
    pub(super) fn params(&self) -> &[Param] {
        self.params.get(..self.count).unwrap_or(&[])
    }

    /// Parameter `i` when present (an empty one is 0).
    pub(super) fn get(&self, i: usize) -> Option<u16> {
        self.params().get(i).map(|p| p.value)
    }

    /// Parameter `i`, or `default` when absent or 0 (the ECMA-48 default rule).
    pub(super) fn num(&self, i: usize, default: u16) -> u16 {
        self.get(i).filter(|v| *v != 0).unwrap_or(default)
    }
}

/// A complete ESC sequence (not CSI, OSC or a string).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Esc {
    pub(super) inter: [u8; 2],
    pub(super) n_inter: usize,
    pub(super) fin: u8,
    pub(super) len: usize,
}

/// What the parser found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Event {
    /// A printable character.
    Print(char),
    /// A C0 control to execute.
    Execute(u8),
    /// A complete CSI sequence.
    Csi(Csi),
    /// A complete ESC sequence.
    Esc(Esc),
    /// A complete OSC string, without its terminator.
    Osc { data: Vec<u8>, len: usize },
    /// Bytes that formed something not to be interpreted: a string to skip, an aborted or
    /// malformed sequence.
    Ignored { len: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    Osc,
    /// DCS, SOS, PM and APC: skipped to the terminator.
    SkipString,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Utf8 {
    need: u8,
    seen: u8,
    acc: u32,
}

/// The parser. All its state is bounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Parser {
    state: State,
    utf8: Utf8,
    csi: Csi,
    /// Any parameter byte or separator was seen.
    any_param: bool,
    /// The sequence was malformed (too many parameters or intermediates).
    overflow: bool,
    esc_inter: [u8; 2],
    esc_n_inter: usize,
    osc: Vec<u8>,
    /// An ESC arrived inside a string: `\` ends it, anything else aborts it.
    string_esc: bool,
    seq_len: usize,
}

impl Parser {
    pub(super) fn new() -> Self {
        Self {
            state: State::Ground,
            utf8: Utf8 {
                need: 0,
                seen: 0,
                acc: 0,
            },
            csi: Csi::new(),
            any_param: false,
            overflow: false,
            esc_inter: [0; 2],
            esc_n_inter: 0,
            osc: Vec::new(),
            string_esc: false,
            seq_len: 0,
        }
    }

    fn in_sequence(&self) -> bool {
        self.state != State::Ground
    }

    fn go_ground(&mut self) {
        self.state = State::Ground;
        self.seq_len = 0;
        self.osc.clear();
        self.string_esc = false;
    }

    fn begin_escape(&mut self) {
        self.state = State::Escape;
        self.seq_len = 1;
        self.esc_inter = [0; 2];
        self.esc_n_inter = 0;
        self.overflow = false;
        self.string_esc = false;
    }

    /// Feeds one byte; calls `emit` for each event it completes.
    pub(super) fn advance(&mut self, byte: u8, emit: &mut impl FnMut(Event)) {
        if matches!(self.state, State::Osc | State::SkipString) {
            self.string_byte(byte, emit);
            return;
        }
        if byte == 0x18 || byte == 0x1A {
            // CAN and SUB cancel whatever is in progress.
            self.flush_utf8(emit);
            if self.in_sequence() {
                emit(Event::Ignored {
                    len: self.seq_len.saturating_add(1),
                });
            }
            self.go_ground();
            return;
        }
        if byte == 0x1B {
            self.flush_utf8(emit);
            if self.in_sequence() {
                emit(Event::Ignored { len: self.seq_len });
            }
            self.begin_escape();
            return;
        }
        match self.state {
            State::Ground => self.ground(byte, emit),
            State::Escape => self.escape(byte, emit),
            State::EscapeIntermediate => self.escape_intermediate(byte, emit),
            State::CsiEntry | State::CsiParam => self.csi_param(byte, emit),
            State::CsiIntermediate => self.csi_intermediate(byte, emit),
            State::CsiIgnore => self.csi_ignore(byte, emit),
            State::Osc | State::SkipString => {}
        }
    }

    fn flush_utf8(&mut self, emit: &mut impl FnMut(Event)) {
        if self.utf8.need > 0 {
            self.utf8.need = 0;
            emit(Event::Print(REPLACEMENT));
        }
    }

    fn ground(&mut self, byte: u8, emit: &mut impl FnMut(Event)) {
        if self.utf8.need > 0 {
            if byte & 0xC0 == 0x80 {
                self.utf8.acc = (self.utf8.acc << 6) | u32::from(byte & 0x3F);
                self.utf8.seen += 1;
                if self.utf8.seen == self.utf8.need {
                    self.finish_utf8(emit);
                }
                return;
            }
            self.flush_utf8(emit);
        }
        match byte {
            0x00..=0x1F => emit(Event::Execute(byte)),
            0x20..=0x7E => emit(Event::Print(char::from(byte))),
            0x7F => {}
            0xC2..=0xDF => self.start_utf8(1, u32::from(byte & 0x1F)),
            0xE0..=0xEF => self.start_utf8(2, u32::from(byte & 0x0F)),
            0xF0..=0xF4 => self.start_utf8(3, u32::from(byte & 0x07)),
            0x80..=0xC1 | 0xF5..=0xFF => emit(Event::Print(REPLACEMENT)),
        }
    }

    fn start_utf8(&mut self, need: u8, acc: u32) {
        self.utf8 = Utf8 { need, seen: 0, acc };
    }

    fn finish_utf8(&mut self, emit: &mut impl FnMut(Event)) {
        let min = match self.utf8.need {
            1 => 0x80,
            2 => 0x800,
            _ => 0x1_0000,
        };
        let ch = if self.utf8.acc >= min {
            char::from_u32(self.utf8.acc)
        } else {
            None
        };
        self.utf8.need = 0;
        emit(Event::Print(ch.unwrap_or(REPLACEMENT)));
    }

    /// A byte of 0x80 or more inside an escape or CSI sequence: the sequence is abandoned and
    /// the byte is read again as ground text.
    fn abort_and_reprocess(&mut self, byte: u8, emit: &mut impl FnMut(Event)) {
        emit(Event::Ignored { len: self.seq_len });
        self.go_ground();
        self.ground(byte, emit);
    }

    fn escape(&mut self, byte: u8, emit: &mut impl FnMut(Event)) {
        match byte {
            0x00..=0x1F => emit(Event::Execute(byte)),
            0x20..=0x2F => {
                self.seq_len += 1;
                self.esc_inter[0] = byte;
                self.esc_n_inter = 1;
                self.state = State::EscapeIntermediate;
            }
            b'[' => {
                self.seq_len += 1;
                self.csi = Csi::new();
                self.any_param = false;
                self.state = State::CsiEntry;
            }
            b']' => {
                self.seq_len += 1;
                self.osc.clear();
                self.state = State::Osc;
            }
            b'P' | b'X' | b'^' | b'_' => {
                self.seq_len += 1;
                self.state = State::SkipString;
            }
            0x30..=0x7E => self.finish_esc(byte, emit),
            0x7F => {}
            0x80..=0xFF => self.abort_and_reprocess(byte, emit),
        }
    }

    fn escape_intermediate(&mut self, byte: u8, emit: &mut impl FnMut(Event)) {
        match byte {
            0x00..=0x1F => emit(Event::Execute(byte)),
            0x20..=0x2F => {
                self.seq_len += 1;
                match self.esc_inter.get_mut(self.esc_n_inter) {
                    Some(slot) => {
                        *slot = byte;
                        self.esc_n_inter += 1;
                    }
                    None => self.overflow = true,
                }
            }
            0x30..=0x7E => self.finish_esc(byte, emit),
            0x7F => {}
            0x80..=0xFF => self.abort_and_reprocess(byte, emit),
        }
    }

    fn finish_esc(&mut self, fin: u8, emit: &mut impl FnMut(Event)) {
        let len = self.seq_len + 1;
        if self.overflow {
            emit(Event::Ignored { len });
        } else {
            emit(Event::Esc(Esc {
                inter: self.esc_inter,
                n_inter: self.esc_n_inter,
                fin,
                len,
            }));
        }
        self.go_ground();
    }

    fn csi_param(&mut self, byte: u8, emit: &mut impl FnMut(Event)) {
        match byte {
            0x00..=0x1F => emit(Event::Execute(byte)),
            0x30..=0x39 => {
                self.seq_len += 1;
                self.state = State::CsiParam;
                self.any_param = true;
                self.digit(byte - b'0');
            }
            0x3A | 0x3B => {
                self.seq_len += 1;
                self.state = State::CsiParam;
                self.any_param = true;
                self.separator(byte == 0x3A);
            }
            0x3C..=0x3F => {
                self.seq_len += 1;
                if self.state == State::CsiEntry {
                    self.csi.marker = Some(byte);
                    self.state = State::CsiParam;
                } else {
                    self.state = State::CsiIgnore;
                }
            }
            0x20..=0x2F => {
                self.seq_len += 1;
                self.csi.inter[0] = byte;
                self.csi.n_inter = 1;
                self.state = State::CsiIntermediate;
            }
            0x40..=0x7E => self.dispatch_csi(byte, emit),
            0x7F => {}
            0x80..=0xFF => self.abort_and_reprocess(byte, emit),
        }
    }

    fn digit(&mut self, d: u8) {
        if let Some(p) = self.csi.params.get_mut(self.csi.count) {
            let v = u32::from(p.value) * 10 + u32::from(d);
            p.value = u16::try_from(v).unwrap_or(u16::MAX);
        } else {
            self.overflow = true;
        }
    }

    fn separator(&mut self, colon: bool) {
        self.csi.count += 1;
        match self.csi.params.get_mut(self.csi.count) {
            Some(p) => p.colon = colon,
            None => self.overflow = true,
        }
    }

    fn csi_intermediate(&mut self, byte: u8, emit: &mut impl FnMut(Event)) {
        match byte {
            0x00..=0x1F => emit(Event::Execute(byte)),
            0x20..=0x2F => {
                self.seq_len += 1;
                match self.csi.inter.get_mut(self.csi.n_inter) {
                    Some(slot) => {
                        *slot = byte;
                        self.csi.n_inter += 1;
                    }
                    None => self.overflow = true,
                }
            }
            0x30..=0x3F => {
                self.seq_len += 1;
                self.state = State::CsiIgnore;
            }
            0x40..=0x7E => self.dispatch_csi(byte, emit),
            0x7F => {}
            0x80..=0xFF => self.abort_and_reprocess(byte, emit),
        }
    }

    fn csi_ignore(&mut self, byte: u8, emit: &mut impl FnMut(Event)) {
        match byte {
            0x00..=0x1F => emit(Event::Execute(byte)),
            0x40..=0x7E => {
                emit(Event::Ignored {
                    len: self.seq_len + 1,
                });
                self.go_ground();
            }
            0x20..=0x3F => self.seq_len += 1,
            0x7F => {}
            0x80..=0xFF => self.abort_and_reprocess(byte, emit),
        }
    }

    fn dispatch_csi(&mut self, fin: u8, emit: &mut impl FnMut(Event)) {
        let len = self.seq_len + 1;
        if self.overflow {
            emit(Event::Ignored { len });
        } else {
            let mut csi = self.csi.clone();
            csi.count = if self.any_param { csi.count + 1 } else { 0 };
            csi.fin = fin;
            csi.len = len;
            emit(Event::Csi(csi));
        }
        self.go_ground();
    }

    /// A byte inside an OSC string or a skipped DCS, SOS, PM or APC string.
    fn string_byte(&mut self, byte: u8, emit: &mut impl FnMut(Event)) {
        if self.string_esc {
            self.string_esc = false;
            if byte == b'\\' {
                self.finish_string(emit);
            } else {
                // ESC followed by anything else abandons the string and starts a new sequence.
                emit(Event::Ignored { len: self.seq_len });
                self.begin_escape();
                if byte != 0x1B {
                    self.escape(byte, emit);
                }
            }
            return;
        }
        match byte {
            0x07 if self.state == State::Osc => self.finish_string(emit),
            0x1B => {
                self.seq_len += 1;
                self.string_esc = true;
            }
            0x18 | 0x1A => {
                emit(Event::Ignored {
                    len: self.seq_len + 1,
                });
                self.go_ground();
            }
            _ => {
                self.seq_len += 1;
                if self.state == State::Osc {
                    if self.osc.len() < MAX_OSC {
                        self.osc.push(byte);
                    } else {
                        self.overflow = true;
                    }
                }
            }
        }
    }

    fn finish_string(&mut self, emit: &mut impl FnMut(Event)) {
        let len = self.seq_len + 1;
        if self.state == State::Osc && !self.overflow {
            emit(Event::Osc {
                data: std::mem::take(&mut self.osc),
                len,
            });
        } else {
            emit(Event::Ignored { len });
        }
        self.overflow = false;
        self.go_ground();
    }
}
