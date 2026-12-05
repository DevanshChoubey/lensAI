//! The terminal under the strip: the selected tab's grid, its banner lines, its keyboard.

use super::keys::{Typed, from_event};
use super::menu;
use super::no_shell;
use super::paint::{self, CursorAt, Grid, Metrics};
use super::palette::TermPalette;
use super::tab::Tab;
use super::tab::TabId;
use super::{Dock, grid_id};
use crate::shell::{ContentCtx, format_hms};
use egui::{EventFilter, Rect, Sense, Ui, Vec2};
use kubecortex_api::TermWriteError;
use kubecortex_core::{TermCell, TermColor, TermState};

/// The padding of the terminal (`.term{padding:12px 16px}`).
const PAD: Vec2 = Vec2::new(16.0, 12.0);

/// Why typed input was not sent, in words.
pub(super) fn refusal(error: TermWriteError) -> &'static str {
    match error {
        TermWriteError::Full => "Input not sent: the terminal is busy. Type it again.",
        TermWriteError::Closed => "Input not sent: the session is closed.",
        TermWriteError::TooLong => "Input not sent: it is too long to send at once.",
    }
}

/// `text` broken into lines of at most `cols` characters, at spaces where it can and inside a
/// word only when the word alone is longer than a line (the mock's `.term` keeps a notice's words
/// whole).
fn wrap_words(text: &str, cols: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut length = 0_usize;
    for word in text.split_whitespace() {
        let mut word_chars: Vec<char> = word.chars().collect();
        while word_chars.len() > cols {
            if length > 0 {
                lines.push(std::mem::take(&mut line));
                length = 0;
            }
            let rest = word_chars.split_off(cols);
            lines.push(word_chars.iter().collect());
            word_chars = rest;
        }
        let needed = word_chars.len() + usize::from(length > 0);
        if length + needed > cols && length > 0 {
            lines.push(std::mem::take(&mut line));
            length = 0;
        }
        if length > 0 {
            line.push(' ');
            length += 1;
        }
        line.extend(word_chars.iter());
        length += word_chars.len();
    }
    if length > 0 {
        lines.push(line);
    }
    lines
}

/// Lines of `text` in `color`, wrapped to `cols` columns at word breaks.
pub(super) fn banner(text: &str, color: TermColor, cols: u16) -> Vec<Vec<TermCell>> {
    wrap_words(text, usize::from(cols.max(1)))
        .iter()
        .map(|line| {
            line.chars()
                .map(|ch| TermCell {
                    ch,
                    fg: color,
                    ..TermCell::BLANK
                })
                .collect()
        })
        .collect()
}

/// The words a banner says for a session that is not live, if it needs one, and the colour: the
/// reason an ended session gives (rule C5), kept below the text it ended with.
fn session_banner(tab: &Tab, ctx: &ContentCtx<'_>) -> Option<(String, TermColor)> {
    const WARN: TermColor = TermColor::Indexed(3);
    const BAD: TermColor = TermColor::Indexed(1);
    const MUTED: TermColor = TermColor::Indexed(8);
    if let Some(words) = super::ai::ended_words(tab, ctx.view.zone) {
        return Some((words, WARN));
    }
    match tab.state() {
        // `NoShell` is drawn as its own card by `no_shell`, never as a banner.
        TermState::Open | TermState::NoShell(_) => None,
        TermState::Connecting => Some(("Connecting…".to_owned(), MUTED)),
        TermState::Ended { at, reason } => Some((
            format!(
                "Session ended at {}: {reason}. Nothing more is received; the text above is kept until you close the tab.",
                format_hms(at, ctx.view.zone)
            ),
            WARN,
        )),
        TermState::Failed(error) => Some((format!("The terminal could not start: {error}"), BAD)),
    }
}

/// The lines on show: an AI tab's head, the tab's, then the banner after its last used row.
fn lines_of(tab: &Tab, ctx: &ContentCtx<'_>) -> Vec<Vec<TermCell>> {
    let size = tab.size();
    let head = super::ai::head(tab, ctx.view.zone, size.cols);
    let mut lines = tab.visible(size.rows);
    if !head.is_empty() && tab.scroll() == 0 {
        let used = lines
            .iter()
            .rposition(|line| !paint::line_text(line).is_empty())
            .map_or(0, |last| last + 1);
        lines.truncate(used);
        lines.splice(0..0, head);
    }
    if tab.scroll() > 0 {
        return lines;
    }
    let Some((text, color)) = session_banner(tab, ctx) else {
        return lines;
    };
    let used = lines
        .iter()
        .rposition(|line| !paint::line_text(line).is_empty())
        .map_or(0, |last| last + 1);
    let added = banner(&text, color, size.cols);
    let rows = usize::from(size.rows);
    lines.truncate(used);
    lines.extend(added);
    let excess = lines.len().saturating_sub(rows);
    lines.drain(..excess);
    lines
}

/// Draws the selected tab, takes its keys, and sizes every tab to the pane.
#[expect(
    clippy::too_many_lines,
    reason = "the tab body: the grid, the AI tab's card, the banner and the ended row"
)]
pub(super) fn show(ui: &mut Ui, dock: &mut Dock, ctx: &ContentCtx<'_>) {
    let pal = TermPalette::new();
    let area = ui.available_rect_before_wrap();
    let metrics = Metrics::of(ui);
    let inner = Rect::from_min_max(area.min + PAD, area.max - PAD);
    let size = metrics.cells_in(inner.size());
    dock.size = size;
    for tab in &mut dock.tabs {
        tab.resize(size);
    }
    let id = grid_id();
    let response = ui.interact(area, id, Sense::click());
    if response.clicked() {
        response.request_focus();
    }
    let modal = crate::keymap::modal_open(ui.ctx());
    if modal {
        ui.memory_mut(|memory| memory.surrender_focus(id));
    } else if dock.focus_wanted && dock.selected.is_some() {
        response.request_focus();
        dock.focus_wanted = false;
    }
    let has_focus = response.has_focus();
    if has_focus {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
    }
    let hovered = response.hovered();
    let selected = dock.selected;
    let Some(tab) = dock.tabs.iter_mut().find(|t| Some(t.id) == selected) else {
        empty(ui, area, &pal);
        return;
    };
    if let Some(pick) = super::ai::missing_card(ui, inner, tab, &pal) {
        match pick {
            super::ai::MissingPick::EditTools => dock.events.push(super::DockEvent::EditCliTools),
            super::ai::MissingPick::Close(id) => dock.ask_close(&[id]),
        }
        ui.advance_cursor_after_rect(area);
        return;
    }
    if tab.ai().is_some_and(|ai| ai.missing.is_some()) {
        ui.advance_cursor_after_rect(area);
        return;
    }
    if let TermState::NoShell(found) = tab.state() {
        let event = no_shell::show(ui, inner, &found, &pal);
        dock.events.extend(event);
        ui.advance_cursor_after_rect(area);
        return;
    }
    if has_focus && !modal {
        take_keys(ui, tab);
    }
    if hovered {
        let points = ui.input(|i| i.smooth_scroll_delta.y);
        tab.scroll_by(metrics.lines_in(points));
    }
    let mut lines = lines_of(tab, ctx);
    // An ended session keeps two rows under its banner for Reconnect, Close tab and Copy all
    // text (UXR-K4).
    let ended = menu::ended_now(tab);
    if ended {
        let room = usize::from(tab.size().rows).saturating_sub(2);
        let excess = lines.len().saturating_sub(room);
        lines.drain(..excess);
    }
    let cursor = tab.grid().cursor();
    let live = tab.state().is_live();
    let at = (live && cursor.visible && tab.scroll() == 0).then_some(CursorAt {
        row: cursor.row,
        col: cursor.col,
        solid: has_focus,
    });
    let grid = Grid {
        lines: &lines,
        cursor: at,
        id: id.with("row"),
    };
    paint::paint(ui, inner, &grid, &pal, &metrics);
    if ended {
        let id = tab.id;
        let ai = tab.ai().is_some();
        ended_row(ui, dock, inner, (lines.len(), ai), &metrics, id);
    }
    ui.advance_cursor_after_rect(area);
}

/// The ended session's buttons, on the row after its last line.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn ended_row(
    ui: &mut Ui,
    dock: &mut Dock,
    inner: Rect,
    (used, ai): (usize, bool),
    metrics: &Metrics,
    id: TabId,
) {
    let rows = f32::from(u16::try_from(used).unwrap_or(u16::MAX));
    let top = inner.top() + rows * metrics.row_h + 4.0;
    let rect = Rect::from_min_max(egui::pos2(inner.left(), top), inner.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    if let Some(choice) = menu::ended_actions(&mut child, id, ai) {
        dock.choose(ui, choice);
    }
}

/// What the terminal says before any tab is open.
fn empty(ui: &mut Ui, area: Rect, pal: &TermPalette) {
    // The mock's words with no session open (UXR-K5).
    let text = "No terminal sessions. New terminal opens kubectl bound to the current context; Shell on a pod opens one in its container.";
    ui.painter().text(
        area.min + PAD,
        egui::Align2::LEFT_TOP,
        text,
        egui::FontId::monospace(12.0),
        pal.dim(pal.fg),
    );
    ui.advance_cursor_after_rect(area);
}

/// Sends this frame's typing to the program and removes it from the frame's events, so nothing
/// else reacts to it.
fn take_keys(ui: &Ui, tab: &mut Tab) {
    let modes = tab.modes();
    let events = ui.input(|i| i.events.clone());
    let live = tab.state().is_live();
    for event in &events {
        match from_event(event, modes) {
            Some(Typed::Bytes(bytes)) if live => {
                tab.send(&bytes);
            }
            Some(Typed::Page(pages)) => {
                let rows = isize::try_from(tab.size().rows).unwrap_or(0);
                tab.scroll_by(isize::try_from(pages).unwrap_or(0).saturating_mul(rows));
            }
            Some(Typed::Bytes(_)) | None => {}
        }
    }
    ui.input_mut(|i| i.events.retain(|e| from_event(e, modes).is_none()));
}

#[cfg(test)]
mod tests {
    use super::wrap_words;

    // derived: the mock's `.term` shows the session-ended notice as words on a line; a break falls
    // between words. Hand-wrapped at 20 columns: "Session ended at" (16) + " 14:09:12:" would be
    // 26, so it breaks after "at"; "14:09:12: the pod" is 17; adding " was" gives 21, so it breaks.
    #[test]
    fn a_notice_breaks_between_words() {
        assert_eq!(
            wrap_words("Session ended at 14:09:12: the pod was deleted", 20),
            vec!["Session ended at", "14:09:12: the pod", "was deleted"]
        );
    }

    // derived: a word longer than the line is the only thing cut inside, at the line width.
    #[test]
    fn a_word_longer_than_a_line_is_cut_at_the_width() {
        assert_eq!(
            wrap_words("ab abcdefghij", 4),
            vec!["ab", "abcd", "efgh", "ij"]
        );
    }

    // derived: nothing to say is no lines.
    #[test]
    fn empty_text_is_no_lines() {
        assert_eq!(wrap_words("   ", 10), Vec::<String>::new());
    }
}
