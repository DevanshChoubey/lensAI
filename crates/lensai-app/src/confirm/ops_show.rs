//! Opening, polling and drawing the operator dialog, beside the other dialogs of
//! [`super::Confirmations`].

use super::ops::{OpsDialog, OpsEnd, OpsOpen};
use super::view::Press;
use super::{Confirmations, ContextChip, TOAST_FOR, Toast, ops_view};
use crate::theme::Theme;
use egui::{Color32, Context};
use lensai_api::Api;
use std::time::{Duration, SystemTime};

impl Confirmations {
    /// Opens the operator confirmation. Nothing is sent until the user confirms. Returns false,
    /// and does nothing, while another dialog is open.
    pub fn request_ops(&mut self, open: OpsOpen) -> bool {
        if self.is_open() {
            return false;
        }
        let chip = self
            .chips
            .get(&open.context)
            .cloned()
            .unwrap_or_else(|| ContextChip {
                name: open.context.as_str().to_owned(),
                color: Color32::GRAY,
            });
        self.ops = Some(OpsDialog::open(open, chip));
        true
    }

    /// How the operator dialog ended, once.
    pub fn take_ops_end(&mut self) -> Option<OpsEnd> {
        self.ops_end.take()
    }

    /// The open operator dialog's verb and stage name, for tests.
    #[cfg(test)]
    pub(crate) fn ops_open(&self) -> Option<&str> {
        self.ops.as_ref().map(|d| d.verb.as_str())
    }

    pub(super) fn show_ops(&mut self, ctx: &Context, theme: &Theme, api: &Api, now: SystemTime) {
        let Some(dialog) = &mut self.ops else {
            return;
        };
        if let Some(summary) = dialog.poll() {
            self.ops = None;
            self.ops_end = Some(OpsEnd::Done);
            self.toast = Some(Toast {
                text: summary,
                until: now + TOAST_FOR,
            });
            return;
        }
        // A ticket may answer at any moment: look again soon.
        ctx.request_repaint_after(Duration::from_millis(100));
        let reaction = ops_view::draw(dialog, ctx, theme);
        match reaction.pressed {
            Some(Press::Confirm) => dialog.confirm(api),
            Some(Press::Next) => dialog.next(api),
            Some(Press::Cancel) if !dialog.is_in_flight() => {
                self.ops = None;
                self.ops_end = Some(OpsEnd::Dismissed);
            }
            Some(Press::Cancel) | None => {}
        }
    }
}
