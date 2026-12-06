//! One terminal tab: the session, the grid its bytes are folded into, and what the screen needs
//! to draw and to answer.
//!
//! A tab is pumped every frame whether or not it is on show and whether or not the dock is open:
//! bytes are read from the session's ring, folded into the grid, and the grid's answers to the
//! program's queries (cursor position, device attributes) are written back, so a program that
//! asks is never left waiting for a hidden tab (rule D2). Nothing blocks (rule D1).

use super::keys::Modes;
use kubecortex_api::{TermWriteError, TerminalSession};
use kubecortex_core::{TermCell, TermGrid, TermSize, TermState, TerminalKind};
use std::time::SystemTime;

/// A tab's identity: stable while tabs open and close around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TabId(pub(super) u64);

/// One open terminal.
pub(crate) struct Tab {
    pub(super) id: TabId,
    session: TerminalSession,
    grid: TermGrid,
    /// The offset to read from next.
    read: u64,
    /// Bytes the ring dropped before they were read (rule D3).
    missed: u64,
    /// When the tab was opened, by the app's clock.
    opened: SystemTime,
    /// Lines the view is scrolled back from the bottom.
    scroll: usize,
    /// The size the grid has, in cells.
    size: TermSize,
    /// The size the session was last told, when the last attempt got through.
    told: Option<TermSize>,
    /// Why the last input was not sent, shown until the next input goes through.
    input_error: Option<TermWriteError>,
    /// What an AI CLI tab adds: its files and the lines drawn above the tool (see `ai`).
    ai: Option<super::ai::AiTab>,
}

impl Tab {
    pub(super) fn new(
        id: TabId,
        session: TerminalSession,
        size: TermSize,
        opened: SystemTime,
    ) -> Self {
        Self {
            id,
            session,
            grid: TermGrid::new(size),
            read: 0,
            missed: 0,
            opened,
            scroll: 0,
            size,
            told: Some(size),
            input_error: None,
            ai: None,
        }
    }

    /// A tab for an AI CLI session, holding its files until it closes.
    pub(super) fn with_ai(mut self, ai: super::ai::AiTab) -> Self {
        self.ai = Some(ai);
        self
    }

    /// What an AI CLI tab adds, when this is one.
    pub(super) fn ai(&self) -> Option<&super::ai::AiTab> {
        self.ai.as_ref()
    }

    /// What an AI CLI tab adds, to change it (Run again).
    pub(super) fn ai_mut(&mut self) -> Option<&mut super::ai::AiTab> {
        self.ai.as_mut()
    }

    /// Puts a new session in the tab ("Run again"): the old text goes, the size stays.
    pub(super) fn restart(&mut self, session: TerminalSession) {
        self.session = session;
        self.grid = TermGrid::new(self.size);
        self.read = 0;
        self.missed = 0;
        self.scroll = 0;
        self.told = Some(self.size);
        self.input_error = None;
    }

    /// What the tab is attached to.
    pub(crate) fn kind(&self) -> &TerminalKind {
        self.session.kind()
    }

    /// Where the session is in its life.
    pub(crate) fn state(&self) -> TermState {
        self.session.state()
    }

    /// When the tab was opened.
    pub(crate) fn opened(&self) -> SystemTime {
        self.opened
    }

    /// The grid.
    pub(super) fn grid(&self) -> &TermGrid {
        &self.grid
    }

    /// The size the grid has now.
    pub(super) fn size(&self) -> TermSize {
        self.size
    }

    /// Output bytes that were dropped before they could be drawn (rule D3): the ring evicted
    /// them while the tab was not being read.
    pub(super) fn dropped(&self) -> u64 {
        self.missed
    }

    /// Why the last typed input was not sent, if it was not.
    pub(super) fn input_error(&self) -> Option<TermWriteError> {
        self.input_error
    }

    /// How the keys are encoded for the program on this tab.
    pub(super) fn modes(&self) -> Modes {
        Modes {
            application_cursor: self.grid.application_cursor_keys(),
            bracketed_paste: self.grid.bracketed_paste(),
        }
    }

    /// How many lines the view is scrolled back.
    pub(super) fn scroll(&self) -> usize {
        self.scroll
    }

    /// Reads what arrived, folds it into the grid, and answers the program's queries. Cheap when
    /// nothing arrived.
    pub(super) fn pump(&mut self) {
        let output = self.session.read_from(self.read);
        self.read = output.next;
        self.missed = self.missed.saturating_add(output.missed);
        if !output.bytes.is_empty() {
            let before = self.grid.scrollback_len();
            self.grid.feed(&output.bytes);
            if self.scroll > 0 {
                // Keep the lines being read where they are while new ones arrive below.
                let grown = self.grid.scrollback_len().saturating_sub(before);
                self.scroll = self.scroll.saturating_add(grown);
            }
            self.clamp_scroll();
            self.answer_queries();
        }
        self.retell_size();
    }

    /// Writes the grid's answers (cursor position, device attributes) back to the program.
    fn answer_queries(&mut self) {
        let replies = self.grid.take_replies();
        if replies.is_empty() {
            return;
        }
        if let Err(error) = self.session.write(&replies) {
            // An answer is not typed input: a full queue loses it, and the program asks again or
            // gives up. It is not the user's to be told about unless the session is gone.
            tracing::debug!(%error, "a terminal reply was not sent");
        }
    }

    /// Sends the grid's size to the session if the last attempt did not get through.
    fn retell_size(&mut self) {
        if self.told == Some(self.size) || !self.session.state().is_live() {
            return;
        }
        if self.session.resize(self.size).is_ok() {
            self.told = Some(self.size);
        }
    }

    /// The pane changed size: the grid and the session follow (retried while the queue is full).
    pub(super) fn resize(&mut self, size: TermSize) {
        if size == self.size {
            return;
        }
        self.grid.resize(size);
        self.size = size;
        self.told = None;
        self.clamp_scroll();
        self.retell_size();
    }

    /// Sends typed bytes. Returns whether they were queued; a refusal is kept to show.
    pub(super) fn send(&mut self, bytes: &[u8]) -> bool {
        match self.session.write(bytes) {
            Ok(()) => {
                self.input_error = None;
                self.scroll = 0;
                true
            }
            Err(error) => {
                self.input_error = Some(error);
                false
            }
        }
    }

    /// Scrolls the view back by `lines` (negative: towards the bottom).
    pub(super) fn scroll_by(&mut self, lines: isize) {
        let moved = if lines >= 0 {
            self.scroll.saturating_add(lines.unsigned_abs())
        } else {
            self.scroll.saturating_sub(lines.unsigned_abs())
        };
        self.scroll = moved;
        self.clamp_scroll();
    }

    /// The alternate screen has no scrollback, and the view never goes past what is held.
    fn clamp_scroll(&mut self) {
        let held = if self.grid.is_alternate_screen() {
            0
        } else {
            self.grid.scrollback_len()
        };
        self.scroll = self.scroll.min(held);
    }

    /// The `rows` lines on show: scrollback lines first when scrolled back, then the screen.
    pub(super) fn visible(&self, rows: u16) -> Vec<Vec<TermCell>> {
        let mut lines = self.grid.scrollback(self.scroll);
        for row in 0..rows {
            let line = (0..self.size.cols)
                .map(|col| self.grid.cell(row, col).unwrap_or(TermCell::BLANK))
                .collect();
            lines.push(line);
        }
        lines.truncate(usize::from(rows));
        lines
    }

    /// Closes the connection now. A node shell's debug pod is then deleted.
    pub(super) fn close(&mut self) {
        self.session.close();
    }

    /// Takes the session out of a tab that is being closed, so its pod deletion can be followed.
    pub(super) fn into_session(self) -> TerminalSession {
        self.session
    }
}

impl Tab {
    /// Every line the tab holds, the scrollback then the screen, as text with the trailing blank
    /// lines left off ("Copy all text", UXR-K1 and K4).
    pub(super) fn all_text(&self) -> String {
        let mut lines = self.grid.scrollback(self.grid.scrollback_len());
        for row in 0..self.size.rows {
            let line = (0..self.size.cols)
                .map(|col| self.grid.cell(row, col).unwrap_or(TermCell::BLANK))
                .collect();
            lines.push(line);
        }
        let mut text: Vec<String> = lines.iter().map(|l| super::paint::line_text(l)).collect();
        while text.last().is_some_and(String::is_empty) {
            text.pop();
        }
        text.join("\n")
    }

    /// Whether closing the tab asks first (the mock's `dockCloseReq`): a live pod shell, whose
    /// commands would stop, or a node shell, whose privileged pod is deleted. A local terminal
    /// and an ended session close at once.
    pub(super) fn asks_before_closing(&self) -> bool {
        match self.kind() {
            // Closing an AI CLI tab deletes its kubeconfig, so it always says so first (the
            // mock's `dockCloseReq` asks for the AI tab in every state).
            TerminalKind::NodeShell { .. } | TerminalKind::AiCli { .. } => true,
            TerminalKind::PodExec { .. } => self.state().is_live(),
            TerminalKind::Local { .. } => false,
        }
    }
}
