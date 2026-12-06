//! Opening, polling and drawing the operator dialog, beside the other dialogs of
//! [`super::Confirmations`].

use super::ops::{OpsDialog, OpsEnd, OpsOpen};
use super::ops_bulk::{BulkDialog, BulkOpen, DONE_NOTE};
use super::view::Press;
use super::{Confirmations, ContextChip, TOAST_FOR, Toast, ops_bulk_view, ops_view};
use crate::theme::Theme;
use egui::{Color32, Context};
use kubecortex_api::Api;
use std::time::{Duration, SystemTime};

impl Confirmations {
    /// Opens the operator confirmation. Nothing is sent until the user confirms. Returns false,
    /// and does nothing, while another dialog is open.
    pub fn request_ops(&mut self, open: OpsOpen) -> bool {
        if self.is_open() {
            return false;
        }
        let chip = self.chip(&open.context);
        self.ops = Some(OpsDialog::open(open, chip));
        true
    }

    /// The debug container a confirmed plan has added, once: its pod and its name.
    pub fn take_debug_added(&mut self) -> Option<(kubecortex_core::ObjectRef, String)> {
        self.debug_added.take()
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

    /// The names the open bulk sync confirmation lists, for tests.
    #[cfg(test)]
    pub(crate) fn ops_bulk(&self) -> Option<Vec<String>> {
        self.bulk.as_ref().map(BulkDialog::names)
    }

    /// Opens the bulk sync confirmation. Nothing is sent until the user confirms. Returns false,
    /// and does nothing, while another dialog is open.
    pub fn request_bulk(&mut self, open: BulkOpen) -> bool {
        if self.is_open() {
            return false;
        }
        let chip = self.chip(&open.context);
        self.bulk = Some(BulkDialog::open(open, &chip));
        true
    }

    /// The context as the dialogs name it.
    pub(crate) fn chip(&self, context: &kubecortex_core::ContextId) -> ContextChip {
        self.chips
            .get(context)
            .cloned()
            .unwrap_or_else(|| ContextChip {
                name: context.as_str().to_owned(),
                color: Color32::GRAY,
            })
    }

    pub(super) fn show_bulk(&mut self, ctx: &Context, theme: &Theme, api: &Api, now: SystemTime) {
        let Some(dialog) = &mut self.bulk else {
            return;
        };
        if dialog.poll() {
            self.bulk = None;
            self.ops_end = Some(OpsEnd::Done);
            self.toast = Some(Toast {
                text: DONE_NOTE.to_owned(),
                until: now + TOAST_FOR,
            });
            return;
        }
        // A ticket may answer at any moment: look again soon.
        ctx.request_repaint_after(Duration::from_millis(100));
        let reaction = ops_bulk_view::draw(dialog, ctx, theme);
        match reaction.pressed {
            Some(Press::Confirm) => dialog.confirm(api),
            Some(Press::Cancel) if !dialog.is_in_flight() => {
                // Some may have gone through before the report: read the snapshots again.
                let end = if dialog.confirmed {
                    OpsEnd::Done
                } else {
                    OpsEnd::Dismissed
                };
                self.bulk = None;
                self.ops_end = Some(end);
            }
            Some(Press::Cancel | Press::Next) | None => {}
        }
    }

    pub(super) fn show_ops(&mut self, ctx: &Context, theme: &Theme, api: &Api, now: SystemTime) {
        let Some(dialog) = &mut self.ops else {
            return;
        };
        if let Some(summary) = dialog.poll() {
            self.debug_added = dialog.debug.take().map(|name| {
                let pod = kubecortex_core::ObjectRef {
                    context: dialog.context.clone(),
                    namespace: dialog.namespace.clone(),
                    kind: kubecortex_core::ResourceKind::Pod,
                    name: dialog.name.clone(),
                };
                (pod, name)
            });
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
        if reaction.resync {
            dialog.resync(api);
        }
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
