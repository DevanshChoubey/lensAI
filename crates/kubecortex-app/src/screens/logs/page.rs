//! The page of a workload's logs: its name, the way back, and the logs view.

use super::{LogsCtx, LogsView};
use crate::shell::{ContentCtx, ROW_HEIGHT};
use crate::theme;
use egui::{Align, Frame, Layout, Margin, RichText, Ui};
use kubecortex_api::Api;
use kubecortex_core::ObjectRef;

/// The logs of one workload, over the whole content.
pub(crate) struct LogsPage {
    object: ObjectRef,
    view: LogsView,
}

impl LogsPage {
    /// Starts reading the logs of every pod of `object`.
    pub(crate) fn open(api: &Api, object: ObjectRef, zone: crate::shell::ClockZone) -> Self {
        Self {
            view: LogsView::of_workload(api, object.clone(), zone),
            object,
        }
    }

    /// The workload.
    pub(crate) fn object(&self) -> &ObjectRef {
        &self.object
    }

    /// Draws the page. `true` when its Close button was pressed.
    pub(crate) fn show(&mut self, ui: &mut Ui, ctx: &ContentCtx<'_>, api: &Api) -> bool {
        let p = ctx.theme.palette;
        let mut close = false;
        ui.add_space(9.0);
        Frame::new()
            .inner_margin(Margin::symmetric(24, 0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(ROW_HEIGHT);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(
                        RichText::new(format!("Logs: {}", self.object.name))
                            .font(theme::semibold_font(15.0))
                            .color(p.ink),
                    );
                    let namespace = self.object.namespace.as_deref().unwrap_or_default();
                    ui.label(
                        RichText::new(format!("{} in {namespace}", self.object.kind))
                            .size(12.0)
                            .color(p.ink_3),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = super::widgets::button(ui, &p, "Close logs", false, true)
                            .on_hover_text("Back (Esc)")
                            .clicked();
                    });
                });
            });
        ui.add_space(6.0);
        let cx = LogsCtx {
            theme: ctx.theme,
            context: ctx.context().map_or("this context", |c| c.name.as_str()),
            containers: &[],
            api,
        };
        self.view.show(ui, &cx);
        close
    }
}
