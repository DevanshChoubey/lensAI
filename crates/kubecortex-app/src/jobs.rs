//! What a pane and a right-click menu offer to do to an object (Wave 24): its logs, and the
//! changes Kubernetes supports for its kind. The engine decides what is offered
//! ([`ObjectOp::refusal`]) and whether the context allows a change at all (rule A11); a press is
//! an [`Ask`] the app carries out through the confirmation (rule A4).

use crate::menu::{self, Ask, Line};
use crate::theme::Theme;
use egui::{Button, CornerRadius, Id, RichText, Stroke, Ui, vec2};
use egui_phosphor::regular::{
    ARROWS_CLOCKWISE, BUG, FILES, PACKAGE, PAUSE, PLAY, SCROLL, SLIDERS_HORIZONTAL, TRASH,
};
use kubecortex_core::{ObjectOp, ObjectRef, ResourceKind};

/// One thing to do to an object. Closed (rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Job {
    /// The logs of every pod of a workload.
    Logs,
    /// Set the replica count.
    Scale,
    /// Replace the pods.
    Restart,
    /// Copy files out of or into a pod.
    CopyFiles,
    /// Add a debug container to a pod.
    Debug,
    /// Delete it.
    Delete,
    /// Wave 40: create a Job from a `CronJob` now.
    Trigger,
    /// Wave 40: suspend a `CronJob`.
    Suspend,
    /// Wave 40: resume a suspended `CronJob`.
    Resume,
    /// Wave 40: set the image of containers of a workload.
    SetImage,
}

impl Job {
    /// The words on its button; an ellipsis says that it asks first.
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::Logs => "Logs",
            Self::Scale => "Scale\u{2026}",
            Self::Restart => "Restart\u{2026}",
            Self::CopyFiles => "Copy files\u{2026}",
            Self::Debug => "Debug container\u{2026}",
            Self::Delete => "Delete\u{2026}",
            Self::Trigger => "Trigger now",
            Self::Suspend => "Suspend",
            Self::Resume => "Resume",
            Self::SetImage => "Set image\u{2026}",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::Logs => SCROLL,
            Self::Scale => SLIDERS_HORIZONTAL,
            Self::Restart => ARROWS_CLOCKWISE,
            Self::CopyFiles => FILES,
            Self::Debug => BUG,
            Self::Delete => TRASH,
            Self::Trigger | Self::Resume => PLAY,
            Self::Suspend => PAUSE,
            Self::SetImage => PACKAGE,
        }
    }

    /// How the note on a production context names it; `None` for what stays offered there.
    fn change(self) -> Option<&'static str> {
        match self {
            // Wave 40: Trigger, Suspend, Resume and Set image stay offered on production, as a
            // pull request draft (A11) or, for Trigger, as a button whose press says why.
            Self::Logs | Self::Trigger | Self::Suspend | Self::Resume | Self::SetImage => None,
            Self::Scale => Some("scale"),
            Self::Restart => Some("restart"),
            Self::CopyFiles => Some("copy files"),
            Self::Debug => Some("debug container"),
            Self::Delete => Some("delete"),
        }
    }
}

/// What can be done to an object of this kind, in the order it is offered. Exhaustive (rule A3).
fn of(object: &ObjectRef) -> Vec<Job> {
    let mut jobs = match object.kind {
        ResourceKind::Deployment | ResourceKind::StatefulSet => {
            vec![Job::Logs, Job::Scale, Job::Restart]
        }
        ResourceKind::DaemonSet => vec![Job::Logs, Job::Restart],
        ResourceKind::Job => vec![Job::Logs],
        ResourceKind::Pod => return vec![Job::CopyFiles, Job::Debug, Job::Delete],
        ResourceKind::Node
        | ResourceKind::Event
        | ResourceKind::Namespace
        | ResourceKind::CronJob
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
        | ResourceKind::ClusterRoleBinding => Vec::new(),
    };
    if ObjectOp::Delete.refusal(&object.patch_target()).is_none() {
        jobs.push(Job::Delete);
    }
    jobs
}

fn allowed_id() -> Id {
    Id::new("jobs-changes-allowed")
}

/// Says whether the open context takes changes from the app (rule A11), for this frame's screens.
pub(crate) fn set_allowed(ctx: &egui::Context, allowed: bool) {
    ctx.data_mut(|d| d.insert_temp(allowed_id(), allowed));
}

/// Whether it does. Until the app has said so, no change is offered.
pub(crate) fn allowed(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(allowed_id())).unwrap_or(false)
}

/// Asks the app to do `job` to `object`.
pub(crate) fn ask(ctx: &egui::Context, job: Job, object: &ObjectRef) {
    menu::ask(ctx, Ask::Do(job, object.clone()));
}

/// The buttons of those `jobs` that `object` has here. A press asks the app.
pub(crate) fn buttons(ui: &mut Ui, theme: &Theme, object: &ObjectRef, jobs: &[Job]) {
    let p = theme.palette;
    let changes = allowed(ui.ctx());
    for job in of(object) {
        if !jobs.contains(&job) || (job.change().is_some() && !changes) {
            continue;
        }
        let ink = if job == Job::Delete { p.bad } else { p.ink };
        let button = Button::new(RichText::new(job.words()).color(ink))
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.line_2))
            .corner_radius(CornerRadius::same(theme.radii.m))
            .min_size(vec2(0.0, theme.spacing.control_height));
        if ui.add(button).clicked() {
            ask(ui.ctx(), job, object);
        }
    }
}

/// On a production context, which of `jobs` are missing and why (the mock's `prodNote`).
pub(crate) fn note(ui: &mut Ui, theme: &Theme, object: &ObjectRef, jobs: &[Job]) {
    if allowed(ui.ctx()) {
        return;
    }
    let missing: Vec<&str> = of(object)
        .into_iter()
        .filter(|job| jobs.contains(job))
        .filter_map(Job::change)
        .collect();
    let Some((last, others)) = missing.split_last() else {
        return;
    };
    let named = if others.is_empty() {
        (*last).to_owned()
    } else {
        format!("{} and {last}", others.join(", "))
    };
    ui.add_space(8.0);
    let words = format!(
        "Not offered on production: {named}. Production changes go through a pull request."
    );
    let text = RichText::new(words).size(12.0).color(theme.palette.ink_3);
    ui.add(egui::Label::new(text).wrap());
}

/// The menu's lines for `object`: the changes under a line, none of them on production.
pub(crate) fn lines<T>(
    ctx: &egui::Context,
    object: &ObjectRef,
    choice: impl Fn(Job) -> T,
) -> Vec<Line<T>> {
    let changes: Vec<Job> = of(object)
        .into_iter()
        .filter(|job| job.change().is_some())
        .collect();
    if changes.is_empty() || !allowed(ctx) {
        return Vec::new();
    }
    let items = changes
        .into_iter()
        .map(|job| Line::item(job.icon(), job.words(), choice(job)));
    std::iter::once(Line::Separator).chain(items).collect()
}

/// Whether `object` is a workload whose logs can be shown as one.
pub(crate) fn has_logs(object: &ObjectRef) -> bool {
    of(object).contains(&Job::Logs)
}

/// The "Ask in AI CLI" button (the mock's `handoffBtn`; decision P7): on a context that takes no
/// changes from the app it is disabled with the reason (rule A11). `small` is the Problems row's
/// "AI CLI". A press asks the app to open the handoff dialog.
pub(crate) fn ai_button(
    ui: &mut Ui,
    theme: &Theme,
    object: &ObjectRef,
    problem: bool,
    small: bool,
) {
    let p = theme.palette;
    let on = allowed(ui.ctx());
    let label = format!(
        "{}  {}",
        egui_phosphor::regular::ROBOT,
        if small { "AI CLI" } else { "Ask in AI CLI" }
    );
    let button = Button::new(RichText::new(label).color(p.ink))
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .min_size(vec2(0.0, theme.spacing.control_height));
    let hover = if on {
        "Ask in your AI CLI: start your own command-line AI tool in a terminal tab, with a kubeconfig for this context only"
    } else {
        crate::confirm::PROD_AI
    };
    let response = ui
        .add_enabled(on, button)
        .on_hover_text(hover)
        .on_disabled_hover_text(hover);
    if response.clicked() {
        menu::ask(
            ui.ctx(),
            Ask::AiCli {
                object: object.clone(),
                problem,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::ContextId;

    fn object(kind: ResourceKind) -> ObjectRef {
        ObjectRef {
            context: ContextId("staging-eu".into()),
            namespace: kind.is_namespaced().then(|| "checkout".to_owned()),
            kind,
            name: "x".into(),
        }
    }

    // derived: the Wave 24 rows of design/mock/NOTES.md (A1, F1, D1 and decision 3, approved
    // 2026-12-05).
    #[test]
    fn each_kind_offers_what_kubernetes_supports_for_it() {
        use Job::{CopyFiles, Debug, Delete, Logs, Restart, Scale};
        for (kind, jobs) in [
            (
                ResourceKind::StatefulSet,
                vec![Logs, Scale, Restart, Delete],
            ),
            (ResourceKind::DaemonSet, vec![Logs, Restart, Delete]),
            (ResourceKind::Job, vec![Logs, Delete]),
            (ResourceKind::ConfigMap, vec![Delete]),
            (ResourceKind::Namespace, vec![Delete]),
            (ResourceKind::Pod, vec![CopyFiles, Debug, Delete]),
            (ResourceKind::Node, vec![]),
        ] {
            assert_eq!(of(&object(kind)), jobs, "{kind}");
        }
    }
}
