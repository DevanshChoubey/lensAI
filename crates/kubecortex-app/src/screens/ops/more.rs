//! What an operator's object has beyond its pane's own content: labels, annotations, owner and the
//! rest, read when the pane opens (Wave 25). A pane that draws the object's conditions itself says
//! so, and they are not drawn twice. The panes' heads and small tables are here too.

use super::{OpsFeed, common};
use crate::screens::table::{self, Column};
use crate::screens::{beside_pane, object_details};
use crate::shell::ContentCtx;
use crate::theme;
use egui::{
    Align, Align2, CornerRadius, FontId, Frame, Layout, Margin, RichText, Sense, Ui, UiBuilder,
    vec2,
};
use kubecortex_core::{
    CustomRef, DetailsTarget, ObjectRef, ResourceKind, ScalableKind, WorkloadRef,
};

/// Section titles a pane draws itself.
pub(super) const CONDITIONS: &[&str] = &["Conditions"];

/// [`common::table`] sized to its rows, for a table inside a panel or a pane section (the list tables
/// fill the space left).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn table_fit(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    spec: (&'static str, &[Column]),
    rows: &[common::Row],
    current: Option<&str>,
) -> (Option<usize>, Option<usize>) {
    let width = ui.available_width();
    let mut columns = spec.1.to_vec();
    let hidden = beside_pane::fit_small(&mut columns, width);
    let rows_height =
        table::row_height(ui.ctx()) * f32::from(u16::try_from(rows.len()).unwrap_or(u16::MAX));
    let height = table::HEADER_HEIGHT + rows_height + 2.0;
    // Scoped by the table's id: sibling tables in one pane would otherwise share row ids.
    let events = ui.push_id(spec.0, |ui| {
        ui.allocate_ui(egui::vec2(width, height), |ui| {
            ui.set_height(height);
            common::table(ui, ctx, (spec.0, &columns), rows, current)
        })
        .inner
    });
    beside_pane::hidden_note(ui, &ctx.theme, &hidden);
    events.inner
}

/// `paneHead`: the icon, "<kind> in <namespace> on <context>", the name, the pills under it and
/// the actions.
pub(super) fn head(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (icon, crumb, name): (&str, &str, &str),
    pills: impl FnOnce(&mut Ui),
    actions: impl FnOnce(&mut Ui),
) {
    let p = ctx.theme.palette;
    Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(10), p.accent_soft);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    icon,
                    FontId::proportional(19.0),
                    p.accent,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let context = ctx.context().map_or("this context", |c| c.name.as_str());
                    let crumb = RichText::new(format!("{crumb} on {context}"));
                    // A row of its own, as high as the crumb of a built-in kind's pane.
                    ui.horizontal(|ui| ui.label(crumb.size(12.0).color(p.ink_3)));
                    ui.add(
                        egui::Label::new(
                            RichText::new(name)
                                .font(theme::semibold_font(15.0))
                                .color(p.ink),
                        )
                        .wrap(),
                    );
                });
            });
            head_row(ui, (8.0, 21.0), pills);
            head_row(ui, (12.0, ctx.theme.spacing.control_height), actions);
        });
}

/// A row of pills or buttons of `height`, `gap` under what is above it. One with nothing in it takes no room.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn head_row(ui: &mut Ui, (gap, height): (f32, f32), add: impl FnOnce(&mut Ui)) {
    let mut room = ui.available_rect_before_wrap();
    room.min.y += gap;
    room.max.y = room.min.y + height;
    let layout = Layout::left_to_right(Align::Center).with_main_wrap(true);
    let mut row = ui.new_child(UiBuilder::new().max_rect(room).layout(layout));
    row.spacing_mut().item_spacing = vec2(6.0, 6.0);
    add(&mut row);
    if row.min_rect().width() > 0.0 {
        ui.advance_cursor_after_rect(row.min_rect());
    }
}

/// Draws the details of a custom object, without the sections in `skip`.
pub(super) fn custom(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (group, kind): (&str, &str),
    (namespace, name): (Option<&str>, &str),
    skip: &[&str],
) {
    let Some((_, context)) = feed.api else {
        return;
    };
    let of = CustomRef {
        context: context.clone(),
        group: group.to_owned(),
        kind: kind.to_owned(),
        namespace: namespace.map(str::to_owned),
        name: name.to_owned(),
    };
    show(ui, ctx, feed, DetailsTarget::Custom(of), skip);
}

/// Draws the details of a workload. The app has no pane for a `ReplicaSet` of its own.
pub(super) fn workload(ui: &mut Ui, ctx: &ContentCtx<'_>, feed: &OpsFeed<'_>, of: &WorkloadRef) {
    let Some((_, context)) = feed.api else {
        return;
    };
    let kind = match of.kind {
        ScalableKind::Deployment => ResourceKind::Deployment,
        ScalableKind::StatefulSet => ResourceKind::StatefulSet,
        ScalableKind::ReplicaSet | ScalableKind::Rollout => {
            let what = (of.kind.group(), of.kind.kind_name());
            return custom(ui, ctx, feed, what, (Some(&of.namespace), &of.name), &[]);
        }
    };
    let of = ObjectRef {
        context: context.clone(),
        namespace: Some(of.namespace.clone()),
        kind,
        name: of.name.clone(),
    };
    show(ui, ctx, feed, DetailsTarget::Object(of), &[]);
}

fn show(ui: &mut Ui, ctx: &ContentCtx<'_>, feed: &OpsFeed<'_>, of: DetailsTarget, skip: &[&str]) {
    if let Some((api, context)) = feed.api {
        let read = object_details::read(ui.ctx(), api, ctx.view.now, of);
        object_details::show_without(ui, ctx, (context, &read), skip);
    }
}
