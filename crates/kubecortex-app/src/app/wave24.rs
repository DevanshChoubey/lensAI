//! Wave 24 in the running app: what a pane, a menu or a key asked to do to an object, the copy and
//! debug dialogs, and the pods' CPU and memory.

use super::{Running, current_theme};
use crate::confirm::{CopyAsk, CopyDialog, DebugAsk, DebugDialog, OpsOpen, OpsPrep, OpsStart};
use crate::jobs::{self, Job};
use crate::screens::LogsPage;
use crate::shell::{Screen, TabId};
use egui::{Context, Ui};
use kubecortex_api::{ChangeKind, PodsUsage, ProductionVerdict, Ticket, TicketPoll, Watch};
use kubecortex_core::{
    Action, ContextId, GatedPatchTarget, McpChange, NamespaceScope, ObjectOp, ObjectRef,
    QueryResult, ResourceKind, TerminalKind, WorkloadAction,
};
use std::sync::Arc;
use std::time::SystemTime;

/// Which list the usage is for, the read under way and when the next one is due.
struct Usage {
    of: (ContextId, NamespaceScope),
    read: Option<Ticket<PodsUsage>>,
    next: SystemTime,
}

/// The dialogs and polls of Wave 24.
#[derive(Default)]
pub(super) struct Wave24 {
    copy: Option<CopyDialog>,
    debug: Option<DebugDialog>,
    /// The dialog's change is being confirmed: the dialog comes back if that is cancelled.
    asked: bool,
    usage: Option<Usage>,
    /// A workload's logs and the tab they are over.
    logs: Option<(Option<TabId>, LogsPage)>,
}

impl Wave24 {
    /// The open logs of a workload.
    pub(super) fn page(&mut self) -> Option<&mut LogsPage> {
        self.logs.as_mut().map(|(_, page)| page)
    }

    /// Whether a workload's logs cover the screen.
    pub(super) fn has_page(&self) -> bool {
        self.logs.is_some()
    }

    /// Whether one of its dialogs is on screen (a modal).
    pub(super) fn modal(&self) -> bool {
        self.copy.is_some() || self.debug.is_some()
    }

    /// The context changed: its forms close. A copy under way names its own context and goes on.
    pub(super) fn context_changed(&mut self) {
        self.copy = self.copy.take().filter(CopyDialog::is_running);
        self.debug = self.debug.take().filter(DebugDialog::is_starting);
        self.asked = false;
        self.usage = None;
        self.logs = None;
    }

    /// A change went through: the dialog that asked for it is over.
    pub(super) fn change_done(&mut self) {
        if std::mem::take(&mut self.asked) {
            self.copy = None;
            self.debug = None;
        }
    }
}

impl Running {
    /// Once a frame, before the screens are drawn.
    pub(super) fn w24_step(&mut self, ctx: &Context, now: SystemTime) {
        let allowed = self.current.as_ref().is_some_and(|context| {
            match self.api.production_gate(context, ChangeKind::ObjectDelete) {
                ProductionVerdict::Allowed => true,
                ProductionVerdict::PullRequest | ProductionVerdict::Unsupported { .. } => false,
            }
        });
        jobs::set_allowed(ctx, allowed);
        self.usage_step(ctx, now);
        self.logs_step(ctx);
    }

    /// Leaving the tab, or opening another page over it, ends a workload's logs (rule D4). So does
    /// Esc.
    fn logs_step(&mut self, ctx: &Context) {
        let Some((tab, _)) = &self.w24.logs else {
            return;
        };
        let here = self.shell.active_tab().map(|(id, _)| id);
        if *tab != here || self.w5.edit.is_some() {
            self.w24.logs = None;
            return;
        }
        let free = !self.confirm.is_open()
            && !self.w24.modal()
            && !self.palette.is_open()
            && !self.keymap_open
            && !ctx.egui_wants_keyboard_input();
        if free && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close_workload_logs();
        }
    }

    /// Shows the logs of every pod of `object` over the open tab.
    pub(super) fn open_workload_logs(&mut self, object: ObjectRef) {
        let tab = self.shell.active_tab().map(|(id, _)| id);
        let page = LogsPage::open(&self.api, object, self.zone);
        self.w24.logs = Some((tab, page));
    }

    /// Goes back to what the logs were opened over.
    pub(super) fn close_workload_logs(&mut self) {
        if let Some((_, page)) = self.w24.logs.take() {
            self.object_tabs.logs_closed(page.object());
        }
    }

    /// Reads the pods' CPU and memory while the Pods list is on show.
    fn usage_step(&mut self, ctx: &Context, now: SystemTime) {
        let saved = self.api.settings_store().settings().pods_columns;
        if let Some(widths) = self.screens.sync_pods_widths(saved) {
            self.write(|settings| settings.pods_columns = widths);
        }
        let shown = self.shell.has_tab() && self.shell.current().screen() == Screen::Pods;
        let Some(context) = self.current.clone().filter(|_| shown) else {
            self.w24.usage = None;
            return;
        };
        let of = (context, self.scope.clone());
        if self.w24.usage.as_ref().is_none_or(|u| u.of != of) {
            // What was read for another list says nothing about this one.
            self.screens.set_pods_usage(None);
            self.w24.usage = Some(Usage {
                of,
                read: None,
                next: now,
            });
        }
        let Some(usage) = self.w24.usage.as_mut() else {
            return;
        };
        if let Some(ticket) = &mut usage.read {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(answer) => {
                    usage.read = None;
                    self.screens.set_pods_usage(Some(Arc::new(answer)));
                }
                TicketPoll::Lost => usage.read = None,
            }
        }
        if usage.read.is_none() && now >= usage.next {
            usage.read = Some(self.api.pods_usage(&usage.of.0, &usage.of.1));
            usage.next = now + super::wave4::METRICS_EVERY;
        }
        if let Ok(wait) = usage.next.duration_since(now) {
            ctx.request_repaint_after(wait);
        }
    }

    /// Does `job` to `object` of the open context. What changes it is confirmed first (rule A4).
    pub(super) fn do_job(&mut self, job: Job, object: ObjectRef) {
        let chip = self.confirm.chip(&object.context);
        match job {
            Job::Logs => self.open_workload_logs(object),
            Job::CopyFiles => self.w24.copy = Some(CopyDialog::open(&self.api, object, chip)),
            Job::Debug => self.w24.debug = Some(DebugDialog::open(&self.api, object, chip)),
            Job::Scale if object.kind == ResourceKind::Deployment => self.scale_deployment(object),
            Job::Scale => {
                let ticket = self.api.replicas_now(&object);
                let title = format!("Scale {}", object.kind);
                let prep = OpsPrep::Replicas(object.clone(), ticket);
                self.ask_op("Scale", title, object.patch_target(), prep);
            }
            Job::Restart if object.kind == ResourceKind::Deployment => {
                self.confirm
                    .request(&self.api, Action::RestartDeployment, object);
            }
            Job::Restart => self.prepare_op(ObjectOp::Restart, object.patch_target()),
            Job::Delete if object.kind == ResourceKind::Pod => {
                self.confirm.request(&self.api, Action::DeletePod, object);
            }
            Job::Delete => self.prepare_op(ObjectOp::Delete, object.patch_target()),
            Job::Trigger | Job::Suspend | Job::Resume | Job::SetImage => {
                self.workload_job(job, object);
            }
        }
    }

    /// Wave 40: Trigger now, Suspend, Resume and Set image. On a production context a change is
    /// a pull request draft (rule A11), never a write; Trigger is not offered there.
    fn workload_job(&mut self, job: Job, object: ObjectRef) {
        let target = object.patch_target();
        let verb = job.words().trim_end_matches('\u{2026}').to_owned();
        match job {
            Job::Trigger => {
                let prep = OpsPrep::Object(self.api.prepare_trigger_cronjob(target.clone()));
                self.ask_op(&verb, "Trigger now?".to_owned(), target, prep);
            }
            Job::Suspend | Job::Resume => {
                let suspend = job == Job::Suspend;
                let action = if suspend {
                    WorkloadAction::SuspendCronJob
                } else {
                    WorkloadAction::ResumeCronJob
                };
                let title = format!("{verb} CronJob?");
                let start = match self
                    .api
                    .production_gate(&object.context, ChangeKind::of_workload(&action))
                {
                    ProductionVerdict::Allowed => OpsStart::Object(
                        title,
                        OpsPrep::Object(self.api.prepare_workload_action(action, target.clone())),
                    ),
                    ProductionVerdict::PullRequest => {
                        let change = McpChange::SuspendCronJob {
                            target: object,
                            suspend,
                        };
                        let ticket = self.api.draft_pull_request(change.clone(), title);
                        OpsStart::Draft(change, ticket)
                    }
                    ProductionVerdict::Unsupported { reason } => OpsStart::Refused(reason),
                };
                self.open_op(&verb, target, start);
            }
            Job::SetImage => {
                let ticket = self.api.workload_now(&object);
                let prep = OpsPrep::Images(object, ticket);
                self.open_op(&verb, target, OpsStart::Prepared(prep));
            }
            Job::Logs | Job::Scale | Job::Restart | Job::CopyFiles | Job::Debug | Job::Delete => {}
        }
    }

    /// Scales a Deployment, from the number its row asks for now.
    fn scale_deployment(&mut self, object: ObjectRef) {
        let latest = self.deployments.as_ref().and_then(Watch::latest);
        let row = match latest.as_deref() {
            Some(QueryResult::Value(rows)) => rows.value.iter().find(|row| {
                Some(&row.namespace) == object.namespace.as_ref() && row.name == object.name
            }),
            Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => None,
        };
        if let Some(replicas) = row.map(|row| row.desired) {
            let action = Action::ScaleDeployment { replicas };
            self.confirm.request(&self.api, action, object);
            return;
        }
        let why = "the latest list does not have it, so its number of replicas is not known";
        self.open_op(
            "Scale",
            object.patch_target(),
            OpsStart::Refused(why.to_owned()),
        );
    }

    /// Opens the confirmation of `op` on `target`.
    pub(super) fn prepare_op(&mut self, op: ObjectOp, target: GatedPatchTarget) {
        let title = format!("{} {}?", op.verb(), target.kind);
        let prep = OpsPrep::Object(self.api.prepare_object_op(op, target.clone()));
        self.ask_op(op.verb(), title, target, prep);
    }

    fn ask_op(&mut self, verb: &str, title: String, target: GatedPatchTarget, prep: OpsPrep) {
        self.open_op(verb, target, OpsStart::Object(title, prep));
    }

    fn open_op(&mut self, verb: &str, target: GatedPatchTarget, start: OpsStart) {
        self.confirm.request_ops(OpsOpen {
            context: target.context,
            verb: verb.to_owned(),
            namespace: target.namespace,
            kind: target.kind,
            name: target.name,
            warnings: Vec::new(),
            start,
        });
    }

    /// Draws the copy and debug dialogs. They wait behind the confirmation they asked for.
    pub(super) fn w24_dialogs(&mut self, ui: &Ui) {
        let theme = current_theme(ui);
        let now = self.clock.now();
        if let Some((pod, name)) = self.confirm.take_debug_added() {
            let chip = self.confirm.chip(&pod.context);
            self.w24.change_done();
            self.w24.debug = Some(DebugDialog::starting(&self.api, pod, name, chip));
        }
        if self.confirm.is_open() {
            return;
        }
        let copy = self.w24.copy.as_mut();
        match copy.and_then(|d| d.show(ui.ctx(), &theme, &self.api, now)) {
            Some(CopyAsk::Close) => self.w24.copy = None,
            Some(CopyAsk::Upload(request)) => {
                let target = request.pod.patch_target();
                let prep = OpsPrep::Object(self.api.prepare_upload(request));
                self.w24.asked = true;
                self.ask_op("Copy", "Copy into the pod?".to_owned(), target, prep);
            }
            None => {}
        }
        let debug = self.w24.debug.as_mut();
        match debug.and_then(|d| d.show(ui.ctx(), &theme, &self.api)) {
            Some(DebugAsk::Close) => self.w24.debug = None,
            Some(DebugAsk::Add(request)) => {
                let target = request.pod.patch_target();
                let prep = OpsPrep::Object(self.api.prepare_debug(request));
                self.w24.asked = true;
                let title = "Add a debug container?".to_owned();
                self.ask_op("Add container", title, target, prep);
            }
            Some(DebugAsk::Shell(target, container)) => {
                self.w24.debug = None;
                let kind = TerminalKind::PodExec {
                    target,
                    container,
                    command: Vec::new(),
                };
                self.w5.open_terminal(&self.api, &kind, now);
            }
            None => {}
        }
    }
}
