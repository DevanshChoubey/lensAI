//! Wave 40: the buttons of a `CronJob` pane (Trigger now, Suspend or Resume) and of a workload
//! pane's Set image. What is offered where is the Api's verdict (`Api::production_gate`, rule
//! A11): Trigger is disabled with the reason on a production context; the rest open a pull
//! request draft there.

use crate::jobs::{self, Job};
use crate::theme::Theme;
use egui::{Button, CornerRadius, RichText, Stroke, Ui, vec2};
use kubecortex_api::{Api, ChangeKind, ProductionVerdict};
use kubecortex_core::{Cell, KindList, KindRow, ObjectRef, ResourceKind};

/// Whether the `CronJob` in `row` is suspended: `None` when its Suspended cell cannot be read.
pub(crate) fn suspended(row: &KindRow) -> Option<bool> {
    let at = KindList::CronJobs
        .columns()
        .iter()
        .position(|c| *c == "Suspended")?;
    match row.cells.get(at)? {
        Cell::Text(t) if t == "Yes" => Some(true),
        Cell::Text(t) if t == "No" => Some(false),
        Cell::Text(_)
        | Cell::Count { .. }
        | Cell::Status { .. }
        | Cell::Number(_)
        | Cell::Time(_)
        | Cell::Duration(_)
        | Cell::None
        | Cell::Unknown { .. } => None,
    }
}

fn button(theme: &Theme, job: Job) -> Button<'static> {
    let p = theme.palette;
    Button::new(RichText::new(job.words()).color(p.ink))
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height))
}

/// Trigger now. On a production context it is not offered (rule A11, Decision 1): drawn muted
/// with the reason on hover, and still clickable, so a press opens the dialog that says why
/// (rule F7: no disabled placeholder).
fn trigger_button(ui: &mut Ui, theme: &Theme, api: &Api, object: &ObjectRef) {
    let reason = match api.production_gate(&object.context, ChangeKind::CronJobTrigger) {
        ProductionVerdict::Allowed => None,
        ProductionVerdict::Unsupported { reason } => Some(reason),
        ProductionVerdict::PullRequest => Some(
            "Not offered on production: this changes the cluster outside Git, and production \
             changes are PR-only."
                .to_owned(),
        ),
    };
    let response = match &reason {
        None => ui.add(button(theme, Job::Trigger)),
        Some(why) => {
            let p = theme.palette;
            let muted = Button::new(RichText::new(Job::Trigger.words()).color(p.ink_3))
                .fill(p.sheet)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(CornerRadius::same(theme.radii.m))
                .min_size(vec2(0.0, theme.spacing.control_height));
            ui.add(muted).on_hover_text(why)
        }
    };
    if response.clicked() {
        jobs::ask(ui.ctx(), Job::Trigger, object);
    }
}

/// The Wave 40 buttons of `object`: `suspended` is what its row says, for a `CronJob`.
pub(crate) fn buttons(
    ui: &mut Ui,
    theme: &Theme,
    api: &Api,
    object: &ObjectRef,
    suspended: Option<bool>,
) {
    match object.kind {
        ResourceKind::CronJob => {
            trigger_button(ui, theme, api, object);
            let job = match suspended {
                Some(true) => Some(Job::Resume),
                Some(false) => Some(Job::Suspend),
                None => None,
            };
            if let Some(job) = job
                && ui.add(button(theme, job)).clicked()
            {
                jobs::ask(ui.ctx(), job, object);
            }
        }
        ResourceKind::Deployment | ResourceKind::StatefulSet | ResourceKind::DaemonSet => {
            if ui.add(button(theme, Job::SetImage)).clicked() {
                jobs::ask(ui.ctx(), Job::SetImage, object);
            }
        }
        ResourceKind::Node
        | ResourceKind::Event
        | ResourceKind::Namespace
        | ResourceKind::Pod
        | ResourceKind::Job
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::Secret
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => {}
    }
}
