//! The per-dialog draw steps of [`Confirmations::show`]: node shell, apply, Helm and reveal.

use super::view::Press;
use super::{
    ApplyEnd, Confirmations, HelmEnd, NodeShellEnd, TOAST_FOR, Toast, apply_view, helm_view,
    node_shell_view, reveal_view,
};
use crate::theme::Theme;
use egui::Context;
use kubecortex_api::Api;
use std::time::{Duration, SystemTime};

impl Confirmations {
    /// Polls and draws the node-shell dialog; a session that opened, or a close, ends it.
    pub(super) fn show_node_shell(&mut self, ctx: &Context, theme: &Theme, api: &Api) {
        let Some(mut dialog) = self.node_shell.take() else {
            return;
        };
        if let Some(session) = dialog.poll() {
            self.node_shell_end = Some(NodeShellEnd::Opened(session));
            return;
        }
        // A ticket may answer at any moment: look again soon.
        ctx.request_repaint_after(Duration::from_millis(100));
        let reaction = node_shell_view::draw(&mut dialog, ctx, theme);
        match reaction.pressed {
            Some(Press::Confirm) => dialog.confirm(api),
            Some(Press::Cancel) if !dialog.is_in_flight() => {
                self.node_shell_end = Some(NodeShellEnd::Dismissed);
                return;
            }
            Some(Press::Cancel | Press::Next) | None => {}
        }
        self.node_shell = Some(dialog);
    }

    /// Polls and draws the apply dialog. A conflict, a done and a close end it, and the Edit YAML
    /// screen takes how it ended.
    pub(super) fn show_apply(&mut self, ctx: &Context, theme: &Theme, api: &Api, now: SystemTime) {
        let Some(mut dialog) = self.apply.take() else {
            return;
        };
        let end = dialog.poll();
        if end.is_none() {
            // A ticket may answer at any moment: look again soon.
            ctx.request_repaint_after(Duration::from_millis(100));
            let reaction = apply_view::draw(&mut dialog, ctx, theme);
            match reaction.pressed {
                Some(Press::Confirm) => dialog.confirm(api),
                Some(Press::Cancel) if !dialog.is_in_flight() => {
                    self.apply_end = Some(dialog.into_dismissed());
                    return;
                }
                Some(Press::Cancel | Press::Next) | None => {}
            }
        }
        match end {
            Some(ApplyEnd::Applied { summary }) => {
                self.toast = Some(Toast {
                    text: summary.clone(),
                    until: now + TOAST_FOR,
                });
                self.apply_end = Some(ApplyEnd::Applied { summary });
            }
            Some(other) => self.apply_end = Some(other),
            None => self.apply = Some(dialog),
        }
    }

    /// Polls and draws the Helm dialog; an answer that closes it goes to the app.
    pub(super) fn show_helm(&mut self, ctx: &Context, theme: &Theme, api: &Api) {
        let Some(dialog) = &mut self.helm else {
            return;
        };
        if let Some(end) = dialog.poll() {
            self.helm = None;
            self.helm_end = Some(end);
            return;
        }
        // A ticket may answer at any moment: look again soon.
        ctx.request_repaint_after(Duration::from_millis(100));
        let reaction = helm_view::draw(dialog, ctx, theme);
        match reaction.pressed {
            Some(Press::Confirm) => dialog.confirm(api),
            Some(Press::Cancel) if !dialog.is_in_flight() => {
                self.helm = None;
                self.helm_end = Some(HelmEnd::Dismissed);
            }
            Some(Press::Cancel | Press::Next) | None => {}
        }
    }

    /// Polls and draws the reveal dialog, and wakes the frame when the countdown next changes.
    pub(super) fn show_reveal(&mut self, ctx: &Context, theme: &Theme, api: &Api, now: SystemTime) {
        self.reveals.poll();
        if let Some(dialog) = &mut self.reveals.dialog {
            // A ticket may answer at any moment: look again soon.
            ctx.request_repaint_after(Duration::from_millis(100));
            let reaction = reveal_view::draw(dialog, ctx, theme);
            match reaction.pressed {
                Some(Press::Confirm) => dialog.confirm(api),
                Some(Press::Cancel) if !dialog.is_in_flight() => self.reveals.dialog = None,
                Some(Press::Cancel | Press::Next) | None => {}
            }
        }
        if let Some(wait) = self.reveals.next_tick(now) {
            ctx.request_repaint_after(wait);
        }
    }
}
