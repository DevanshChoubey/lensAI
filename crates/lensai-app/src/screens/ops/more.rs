//! What an operator's object has beyond its pane's own content: labels, annotations, owner and the
//! rest, read when the pane opens (Wave 25). A pane that draws the object's conditions itself says
//! so, and they are not drawn twice.

use super::OpsFeed;
use crate::screens::object_details;
use crate::shell::ContentCtx;
use egui::Ui;
use lensai_core::{CustomRef, DetailsTarget, ObjectRef, ResourceKind, ScalableKind, WorkloadRef};

/// Section titles a pane draws itself.
pub(super) const CONDITIONS: &[&str] = &["Conditions"];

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
