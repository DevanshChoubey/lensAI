//! The Insights screens (Wave 40, `SCREENS.vulns` and `SCREENS.cost` in `design/mock/index.html`):
//! Vulnerabilities from Trivy Operator's reports and Cost from `OpenCost`. Both read an optional
//! tool, so each says "Not installed" in one compact line when it is absent (never a banner), and
//! both are snapshots: read once per context, read again on F5 (rule C5: every figure and state
//! comes from `kubecortex-api`; these files only lay it out).

pub(crate) mod cost;
pub(crate) mod vulns;

use crate::theme::Palette;
use egui::{Key, RichText, Ui};
use kubecortex_api::{Ticket, TicketPoll};
use kubecortex_core::QueryResult;

/// One read kept by a screen: the answer, the request in flight, and whether F5 asked again.
pub(super) struct Kept<T> {
    /// The answer, kept on screen while the next one is read.
    pub read: Option<QueryResult<T>>,
    /// The request in flight.
    pub ticket: Option<Ticket<QueryResult<T>>>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            read: None,
            ticket: None,
        }
    }
}

impl<T> Kept<T> {
    /// Takes an answer that arrived. Returns whether a request is still in flight.
    pub(super) fn poll(&mut self) -> bool {
        if let Some(ticket) = &mut self.ticket {
            match ticket.poll() {
                TicketPoll::Pending => return true,
                TicketPoll::Ready(read) => {
                    self.read = Some(read);
                    self.ticket = None;
                }
                TicketPoll::Lost => self.ticket = None,
            }
        }
        false
    }

    /// Whether to ask now: nothing was read and nothing is in flight, or F5 was pressed.
    pub(super) fn wants_read(&self, ui: &Ui) -> bool {
        self.ticket.is_none() && (self.read.is_none() || ui.ctx().input(|i| i.key_pressed(Key::F5)))
    }
}

impl<T: Clone> Clone for Kept<T> {
    /// A copy keeps what was read and drops the request in flight.
    fn clone(&self) -> Self {
        Self {
            read: self.read.clone(),
            ticket: None,
        }
    }
}

/// A block of `width` points in a row.
pub(super) fn cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            add(ui);
        },
    );
}

/// A cell `width` points wide whose content ends at its right edge: the mock's `.num` columns,
/// where figures line up by their last digit.
pub(super) fn num_cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Max),
        |ui| {
            ui.set_width(width);
            add(ui);
        },
    );
}

/// Muted wrapped text.
pub(super) fn muted(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(p.ink_3)).wrap());
}

/// Column widths as shares of the row, after the margins and gaps.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn widths(total: f32, shares: &[f32]) -> Vec<f32> {
    let gaps = 8.0 * f32::from(u8::try_from(shares.len()).unwrap_or(8));
    let usable = (total - 24.0 - gaps).max(120.0);
    shares.iter().map(|s| (usable * s).max(48.0)).collect()
}
