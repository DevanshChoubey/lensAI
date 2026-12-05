//! The instance picked in a custom kind's panel, in full under the table (Wave 25).

use super::State;
use crate::screens::object_details;
use crate::shell::ContentCtx;
use crate::theme;
use egui::{
    Align, Button, Frame, Label, Layout, Margin, Rect, RichText, Stroke, Ui, UiBuilder, pos2,
};
use kubecortex_api::Api;
use kubecortex_core::{CrdKind, CustomRef};

/// The table's share of the panel while an instance is open under it.
const TABLE_SHARE: f32 = 0.5;

/// A panel lower than this has no room for both: the instance takes it.
const ROOM_FOR_BOTH: f32 = 1100.0;

/// The room the kind's panel keeps, and the instance's, which `selected` says is open. Where the
/// instance has all of it, the panel is not drawn.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn split(ui: &Ui, selected: bool) -> (Rect, Option<Rect>) {
    let room = ui.available_rect_before_wrap();
    if !selected {
        return (room, None);
    }
    if room.height() < ROOM_FOR_BOTH {
        return (room, Some(room));
    }
    let y = room.top() + room.height() * TABLE_SHARE;
    let above = Rect::from_min_max(room.min, pos2(room.right(), y));
    (
        above,
        Some(Rect::from_min_max(pos2(room.left(), y), room.max)),
    )
}

/// Draws the selected instance in `room`: its name, a way to close it, and its details.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    (api, crd): (&Api, &CrdKind),
    room: Rect,
) {
    let (Some((namespace, name)), Some(context)) = (state.selected.clone(), ctx.view.current)
    else {
        return;
    };
    let p = ctx.theme.palette;
    ui.painter()
        .hline(room.x_range(), room.top(), Stroke::new(1.0, p.line_2));
    let mut close = false;
    ui.scope_builder(UiBuilder::new().max_rect(room), |ui| {
        Frame::new()
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let heading = match &namespace {
                        Some(ns) => format!("{} in {ns}", crd.kind),
                        None => crd.kind.clone(),
                    };
                    ui.label(RichText::new(heading).size(12.0).color(p.ink_3));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let x = RichText::new(theme::icons::X).size(13.0).color(p.ink_2);
                        let button = ui.add(Button::new(x).frame(false));
                        button.widget_info(|| {
                            let what = "Close instance";
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, what)
                        });
                        close = button.on_hover_text("Close instance").clicked();
                    });
                });
                let title = RichText::new(&name).font(theme::semibold_font(15.0));
                ui.add(Label::new(title.color(p.ink)).wrap());
            });
        egui::ScrollArea::vertical()
            .id_salt("crd-instance")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let of = CustomRef {
                    context: context.clone(),
                    group: crd.group.clone(),
                    kind: crd.kind.clone(),
                    namespace,
                    name,
                };
                object_details::show_custom(ui, ctx, api, of);
            });
    });
    if close {
        state.selected = None;
    }
}
