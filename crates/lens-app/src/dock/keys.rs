//! Keyboard input as the bytes a program on a terminal expects (xterm's encoding).
//!
//! Printable characters arrive as `Event::Text` and are sent as typed (UTF-8). Named keys arrive
//! as `Event::Key` and are encoded here. On Linux, Windows and macOS egui turns Ctrl+C, Ctrl+X
//! and Ctrl+V into `Event::Copy`, `Cut` and `Paste` and sends no key event for them, so those
//! three are mapped here too: Copy is the interrupt byte (there is no text selection to copy
//! yet), Cut is Ctrl+X, and Paste is the pasted text, wrapped in the bracketed-paste markers when
//! the program turned them on.
//!
//! Named keys are looked up in tables, not matched with a wildcard (rule A3): a key that is not
//! in a table sends nothing.

use egui::{Event, Key, Modifiers};

/// What the grid says about how keys are encoded.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Modes {
    /// `CSI ? 1 h`: arrows and Home/End are sent as `ESC O x`.
    pub(super) application_cursor: bool,
    /// `CSI ? 2004 h`: a paste is wrapped in `ESC [ 200 ~` and `ESC [ 201 ~`.
    pub(super) bracketed_paste: bool,
}

/// Keys that send a fixed byte string whatever the modifiers.
const FIXED: &[(Key, &[u8])] = &[
    (Key::Enter, b"\r"),
    (Key::Backspace, &[0x7f]),
    (Key::Escape, &[0x1b]),
    (Key::Tab, b"\t"),
];

/// Cursor keys, with the final byte of `CSI x` and `SS3 x`.
const CURSOR: &[(Key, u8)] = &[
    (Key::ArrowUp, b'A'),
    (Key::ArrowDown, b'B'),
    (Key::ArrowRight, b'C'),
    (Key::ArrowLeft, b'D'),
    (Key::Home, b'H'),
    (Key::End, b'F'),
];

/// Keys that send `CSI n ~`.
const TILDE: &[(Key, u8)] = &[
    (Key::Insert, 2),
    (Key::Delete, 3),
    (Key::PageUp, 5),
    (Key::PageDown, 6),
    (Key::F5, 15),
    (Key::F6, 17),
    (Key::F7, 18),
    (Key::F8, 19),
    (Key::F9, 20),
    (Key::F10, 21),
    (Key::F11, 23),
    (Key::F12, 24),
];

/// F1 to F4 send `SS3 P` to `SS3 S`.
const SS3: &[(Key, u8)] = &[(Key::F1, b'P'), (Key::F2, b'Q'), (Key::F3, b'R'), (Key::F4, b'S')];

/// The control character for Ctrl+`key`: the letters give 1 to 26, and the punctuation that
/// shells use gives the rest of the C0 range.
const CONTROL: &[(Key, u8)] = &[
    (Key::A, 1),
    (Key::B, 2),
    (Key::C, 3),
    (Key::D, 4),
    (Key::E, 5),
    (Key::F, 6),
    (Key::G, 7),
    (Key::H, 8),
    (Key::I, 9),
    (Key::J, 10),
    (Key::K, 11),
    (Key::L, 12),
    (Key::M, 13),
    (Key::N, 14),
    (Key::O, 15),
    (Key::P, 16),
    (Key::Q, 17),
    (Key::R, 18),
    (Key::S, 19),
    (Key::T, 20),
    (Key::U, 21),
    (Key::V, 22),
    (Key::W, 23),
    (Key::X, 24),
    (Key::Y, 25),
    (Key::Z, 26),
    (Key::Space, 0),
    (Key::OpenBracket, 0x1b),
    (Key::Backslash, 0x1c),
    (Key::CloseBracket, 0x1d),
];

fn find<T: Copy>(table: &[(Key, T)], key: Key) -> Option<T> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// xterm's modifier parameter: 1 plus Shift (1), Alt (2), Ctrl (4).
fn modifier_param(modifiers: Modifiers) -> u8 {
    1 + u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.ctrl)
}

/// The bytes for a key press, or `None` when it sends nothing (a letter without Ctrl is typed
/// through `Event::Text`, and an unknown key is ignored).
pub(super) fn encode_key(key: Key, modifiers: Modifiers, modes: Modes) -> Option<Vec<u8>> {
    let param = modifier_param(modifiers);
    let plain = param == 1;
    if let Some(bytes) = find(FIXED, key) {
        let mut out = Vec::new();
        if modifiers.alt {
            out.push(0x1b);
        }
        if key == Key::Tab && modifiers.shift {
            return Some(b"\x1b[Z".to_vec());
        }
        out.extend_from_slice(bytes);
        return Some(out);
    }
    if let Some(last) = find(CURSOR, key) {
        return Some(if plain && modes.application_cursor {
            vec![0x1b, b'O', last]
        } else if plain {
            vec![0x1b, b'[', last]
        } else {
            format!("\x1b[1;{param}{}", char::from(last)).into_bytes()
        });
    }
    if let Some(number) = find(TILDE, key) {
        return Some(if plain {
            format!("\x1b[{number}~").into_bytes()
        } else {
            format!("\x1b[{number};{param}~").into_bytes()
        });
    }
    if let Some(last) = find(SS3, key) {
        return Some(if plain {
            vec![0x1b, b'O', last]
        } else {
            format!("\x1b[1;{param}{}", char::from(last)).into_bytes()
        });
    }
    if modifiers.ctrl && !modifiers.alt {
        return find(CONTROL, key).map(|byte| vec![byte]);
    }
    None
}

/// The bytes of a paste: the text, in the bracketed-paste markers when the program asked.
/// Line breaks become carriage returns, as a terminal sends Enter. A paste may not hold the end
/// marker (a program must not be able to be told the paste ended early by what is pasted).
pub(super) fn encode_paste(text: &str, modes: Modes) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if !modes.bracketed_paste {
        return text.into_bytes();
    }
    let safe = text.replace('\u{1b}', "");
    let mut out = b"\x1b[200~".to_vec();
    out.extend_from_slice(safe.as_bytes());
    out.extend_from_slice(b"\x1b[201~");
    out
}

/// What the dock does with one input event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Typed {
    /// Send these bytes to the session.
    Bytes(Vec<u8>),
    /// Scroll the scrollback this many pages up (negative: down); nothing is sent.
    Page(i32),
}

/// Turns one input event into what the terminal does with it, or `None` when it is not for the
/// terminal (a key release, a pointer move). Written as `if let` steps, not a `match`, because
/// egui's `Event` is not ours and grows (rule A3 is about our own enums).
pub(super) fn from_event(event: &Event, modes: Modes) -> Option<Typed> {
    if let Event::Text(text) = event {
        return Some(Typed::Bytes(text.clone().into_bytes()));
    }
    if let Event::Paste(text) = event {
        return Some(Typed::Bytes(encode_paste(text, modes)));
    }
    if matches!(event, Event::Copy) {
        // Ctrl+C: egui reports it as `Copy` and sends no key event.
        return Some(Typed::Bytes(vec![0x03]));
    }
    if matches!(event, Event::Cut) {
        return Some(Typed::Bytes(vec![0x18]));
    }
    let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if modifiers.shift && !modifiers.ctrl && !modifiers.alt {
        if *key == Key::PageUp {
            return Some(Typed::Page(1));
        }
        if *key == Key::PageDown {
            return Some(Typed::Page(-1));
        }
    }
    encode_key(*key, *modifiers, modes).map(Typed::Bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;
    const PLAIN: Modes = Modes {
        application_cursor: false,
        bracketed_paste: false,
    };

    fn key(k: Key, m: Modifiers) -> Option<Vec<u8>> {
        encode_key(k, m, PLAIN)
    }

    #[test]
    fn named_keys_send_what_xterm_sends() {
        // derived: xterm "Control Sequences" (invisible-island.net/xterm/ctlseqs/ctlseqs.html,
        // "PC-Style Function Keys" and "C0 Control", read 2026-11-29): Enter is CR, Backspace is
        // DEL (0x7f), Tab is HT, Escape is ESC, cursor keys are CSI A to D, Home CSI H, End CSI F,
        // Insert/Delete/PageUp/PageDown are CSI 2/3/5/6 ~, Shift+Tab is CSI Z.
        assert_eq!(key(Key::Enter, NONE), Some(b"\r".to_vec()));
        assert_eq!(key(Key::Backspace, NONE), Some(vec![0x7f]));
        assert_eq!(key(Key::Tab, NONE), Some(b"\t".to_vec()));
        assert_eq!(key(Key::Tab, Modifiers::SHIFT), Some(b"\x1b[Z".to_vec()));
        assert_eq!(key(Key::Escape, NONE), Some(vec![0x1b]));
        assert_eq!(key(Key::ArrowUp, NONE), Some(b"\x1b[A".to_vec()));
        assert_eq!(key(Key::ArrowDown, NONE), Some(b"\x1b[B".to_vec()));
        assert_eq!(key(Key::ArrowRight, NONE), Some(b"\x1b[C".to_vec()));
        assert_eq!(key(Key::ArrowLeft, NONE), Some(b"\x1b[D".to_vec()));
        assert_eq!(key(Key::Home, NONE), Some(b"\x1b[H".to_vec()));
        assert_eq!(key(Key::End, NONE), Some(b"\x1b[F".to_vec()));
        assert_eq!(key(Key::PageUp, NONE), Some(b"\x1b[5~".to_vec()));
        assert_eq!(key(Key::PageDown, NONE), Some(b"\x1b[6~".to_vec()));
        assert_eq!(key(Key::Delete, NONE), Some(b"\x1b[3~".to_vec()));
        assert_eq!(key(Key::F1, NONE), Some(b"\x1bOP".to_vec()));
        assert_eq!(key(Key::F5, NONE), Some(b"\x1b[15~".to_vec()));
    }

    #[test]
    fn application_cursor_keys_use_ss3() {
        // derived: ctlseqs, DECCKM ("CSI ? 1 h"): "Application Cursor Keys" send SS3 A to D (and
        // SS3 H, SS3 F for Home and End).
        let app = Modes {
            application_cursor: true,
            ..PLAIN
        };
        assert_eq!(
            encode_key(Key::ArrowUp, NONE, app),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(encode_key(Key::Home, NONE, app), Some(b"\x1bOH".to_vec()));
        // PageUp is not a cursor key and is unchanged.
        assert_eq!(
            encode_key(Key::PageUp, NONE, app),
            Some(b"\x1b[5~".to_vec())
        );
    }

    #[test]
    fn modified_cursor_keys_carry_the_modifier_parameter() {
        // derived: ctlseqs "PC-Style Function Keys": the modifier is 1 + Shift(1) + Alt(2) +
        // Ctrl(4), so Ctrl+Right is "CSI 1 ; 5 C" and Shift+Alt+Up is "CSI 1 ; 4 A".
        assert_eq!(
            key(Key::ArrowRight, Modifiers::CTRL),
            Some(b"\x1b[1;5C".to_vec())
        );
        assert_eq!(
            key(Key::ArrowUp, Modifiers::SHIFT | Modifiers::ALT),
            Some(b"\x1b[1;4A".to_vec())
        );
        assert_eq!(
            key(Key::Delete, Modifiers::CTRL),
            Some(b"\x1b[3;5~".to_vec())
        );
    }

    #[test]
    fn control_letters_send_the_c0_characters() {
        // derived: ASCII: Ctrl+A is 0x01 ... Ctrl+Z is 0x1a; Ctrl+[ is ESC; Ctrl+Space is NUL.
        assert_eq!(key(Key::A, Modifiers::CTRL), Some(vec![1]));
        assert_eq!(key(Key::D, Modifiers::CTRL), Some(vec![4]));
        assert_eq!(key(Key::Z, Modifiers::CTRL), Some(vec![26]));
        assert_eq!(key(Key::OpenBracket, Modifiers::CTRL), Some(vec![0x1b]));
        assert_eq!(key(Key::Space, Modifiers::CTRL), Some(vec![0]));
    }

    #[test]
    fn plain_letters_are_left_to_text_events() {
        // A letter key without Ctrl sends nothing here: its character arrives as Event::Text, so
        // sending it from both would type it twice.
        assert_eq!(key(Key::A, NONE), None);
        assert_eq!(key(Key::A, Modifiers::SHIFT), None);
        assert_eq!(key(Key::Num1, NONE), None);
    }

    #[test]
    fn alt_prefixes_escape() {
        // derived: ctlseqs: with "metaSendsEscape", Alt+Backspace is ESC DEL.
        assert_eq!(
            key(Key::Backspace, Modifiers::ALT),
            Some(vec![0x1b, 0x7f])
        );
    }

    #[test]
    fn paste_is_bracketed_only_when_the_program_asked() {
        // derived: ctlseqs "Bracketed Paste Mode": with CSI ? 2004 h the terminal sends
        // "ESC [ 200 ~" before and "ESC [ 201 ~" after pasted text.
        assert_eq!(encode_paste("ls", PLAIN), b"ls".to_vec());
        let on = Modes {
            bracketed_paste: true,
            ..PLAIN
        };
        assert_eq!(encode_paste("ls", on), b"\x1b[200~ls\x1b[201~".to_vec());
        assert_eq!(encode_paste("a\nb", PLAIN), b"a\rb".to_vec());
    }

    #[test]
    fn a_paste_cannot_carry_the_end_marker() {
        // derived: a paste containing "ESC [ 201 ~" would end the bracket early and let the rest
        // run as typed commands; ESC is dropped from a bracketed paste (rule D5).
        let on = Modes {
            bracketed_paste: true,
            ..PLAIN
        };
        let out = encode_paste("x\u{1b}[201~rm -rf", on);
        assert_eq!(out, b"\x1b[200~x[201~rm -rf\x1b[201~".to_vec());
        assert_eq!(out.windows(6).filter(|w| *w == b"\x1b[201~").count(), 1);
    }

    #[test]
    fn events_map_to_input() {
        // derived: egui-winit sends Ctrl+C as Event::Copy, Ctrl+X as Cut, Ctrl+V as Paste and no
        // key event for any of them (egui-winit 0.36 `on_keyboard_input`).
        assert_eq!(
            from_event(&Event::Text("é".to_owned()), PLAIN),
            Some(Typed::Bytes("é".as_bytes().to_vec()))
        );
        assert_eq!(
            from_event(&Event::Copy, PLAIN),
            Some(Typed::Bytes(vec![3]))
        );
        assert_eq!(from_event(&Event::Cut, PLAIN), Some(Typed::Bytes(vec![24])));
        let release = Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: NONE,
        };
        assert_eq!(from_event(&release, PLAIN), None);
        let page_up = Event::Key {
            key: Key::PageUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        };
        assert_eq!(from_event(&page_up, PLAIN), Some(Typed::Page(1)));
    }
}
