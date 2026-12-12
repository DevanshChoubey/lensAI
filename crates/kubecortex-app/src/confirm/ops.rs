//! The operator confirmation of Waves 10 and 11 (`CONFIRMS.sync`, `reconcile`, `promote`, `pin`,
//! `kedaPause`, `protect` and `forceSync` in `design/mock/index.html`; rules A4, A5).
//!
//! Every write goes through the Api: the app asks `Api::prepare_*` (which reads the object,
//! binds the `resourceVersion` and asks the server for a dry run) and this dialog shows what the
//! plan says: the effect (with the controller note when the effect depends on a controller), the
//! dry run, the warnings and whether the name must be typed. Confirm hands the plan to
//! `Api::confirm_delivery` or `Api::confirm_merge_patch`, where the gate decides (rule A11 lives
//! there, not here). Nothing is worked out in this module (rule C5).
//!
//! Flow: (`Pin`, for Pin replicas: the number first) -> `Preparing` -> `Ready` -> `Confirming`
//! -> an end. Done closes the dialog with a toast. A refusal, a conflict, a failure and a lost
//! answer stay on screen as a report; a conflict is never retried (rule A5). Where the gate
//! refused, the report carries a [`PrDraftHook`]: the refusal's context, target and reason.

use super::ContextChip;
use super::reveal::Failure;
use kubecortex_api::TicketPoll;
use kubecortex_api::{
    Api, Confirmation, DeliveryPlan, DeliveryPrepareError, MergePatchPlan, OpPlan, ProductionDraft,
    Ticket,
};
use kubecortex_core::{
    ActionFacts, ActionOutcome, ActionRisk, ContextId, DryRun, McpChange, ObjectOp, ObjectRef,
    QueryError, ScalingInputs, SyncOptions, SyncResource, WorkloadRef, WorkloadView,
};
use std::fmt;

/// A prepare the app has started.
pub enum OpsPrep {
    /// A delivery action (`prepare_argo_sync`, `prepare_flux_reconcile`, `prepare_rollout`).
    Delivery(Ticket<Result<DeliveryPlan, DeliveryPrepareError>>),
    /// A merge patch (scaling, protect, force refresh).
    Patch(Ticket<Result<MergePatchPlan, QueryError>>),
    /// A change to one object, a debug container or a copy into a pod (Wave 24).
    Object(Ticket<Result<OpPlan, QueryError>>),
    /// Scale a `StatefulSet`: what it asks for now, to start the field from.
    Replicas(ObjectRef, Ticket<Result<u32, QueryError>>),
    /// Wave 40, Set image: the containers and images the workload has now, to start the form
    /// from.
    Images(ObjectRef, Ticket<Result<ActionFacts, QueryError>>),
}

/// How the dialog starts.
pub enum OpsStart {
    /// Already preparing.
    Prepared(OpsPrep),
    /// Pin replicas: the user types the number, then Next prepares it.
    Pin {
        /// The scaling snapshot the screen showed (the plan is bound to it).
        shown: Box<ScalingInputs>,
        /// The workload.
        workload: WorkloadRef,
        /// What it runs now, to seed the field.
        current: u32,
    },
    /// Wave 24: the dialog's own title, and what it prepares.
    Object(String, OpsPrep),
    /// The engine refused before any plan (for example the object is no longer listed).
    Refused(String),
    /// Wave 29: an Argo CD sync whose options the dialog offers; a change prepares it again.
    Sync(SyncChoice, OpsPrep),
    /// Wave 40, a production context (rule A11): the change is a pull request draft, never
    /// applied. The ticket looks up where it would go.
    Draft(McpChange, Ticket<ProductionDraft>),
}

/// What an Argo CD sync asks for: the options, and the resources of a selective sync (empty
/// for the whole application).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncChoice {
    /// The sync options; all off at first (Prune too).
    pub options: SyncOptions,
    /// The ticked resources of a selective sync; empty syncs everything.
    pub resources: Vec<SyncResource>,
}

/// What the app hands over to open the dialog.
pub struct OpsOpen {
    /// The context it is for.
    pub context: ContextId,
    /// The button's words ("Sync", "Reconcile now").
    pub verb: String,
    /// The namespace of the target, if it has one.
    pub namespace: Option<String>,
    /// The kind, as the target grid names it.
    pub kind: String,
    /// The name.
    pub name: String,
    /// Warnings the engine gave before the plan (External Secrets' force refresh).
    pub warnings: Vec<String>,
    /// How it starts.
    pub start: OpsStart,
}

/// How an operator dialog ended, for the app (it reads the snapshots again after a write).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpsEnd {
    /// The write went through.
    Done,
    /// Closed: nothing was sent, or the gate refused it.
    Dismissed,
}

/// What a production refusal names (rule A11: a production context refuses a direct write).
/// `ops_view` hands it to `pr_draft_slot` wherever a refusal is shown. There is no pull-request
/// flow (owner decision 2026-12-12): a production change ends prepared for Git (the Wave 40
/// draft stage), and the delivery tool applies it after a merge.
#[derive(Debug, Clone)]
pub struct PrDraftHook<'a> {
    /// The context that refused.
    pub context: &'a ContextId,
    /// The target, as the dialog names it.
    pub target: (Option<&'a str>, &'a str, &'a str),
    /// The patch that was not sent, as JSON text, when a plan was made.
    pub patch: Option<&'a str>,
    /// The gate's or engine's words.
    pub reason: &'a str,
}

/// What the dialog shows about the plan, copied out when it is ready.
#[derive(Debug, Clone)]
pub(super) struct Facts {
    pub(super) effect: String,
    pub(super) risk: ActionRisk,
    pub(super) dry_run: (bool, Vec<String>),
    pub(super) warnings: Vec<(String, Vec<String>)>,
    pub(super) needs_typed_name: bool,
    pub(super) version: String,
    pub(super) kind: String,
    pub(super) patch: String,
    /// Wave 40: the table, rows and rollout of a workload action.
    pub(super) view: Option<WorkloadView>,
}

/// What the number on the Pin stage is for.
pub(super) enum Pin {
    /// Pin replicas: the plan is bound to the snapshot the screen showed.
    Autoscaler {
        shown: Box<ScalingInputs>,
        workload: WorkloadRef,
    },
    /// Scale a `StatefulSet`, which asks for `now` when that could be read.
    StatefulSet {
        workload: ObjectRef,
        now: Option<u32>,
    },
}

/// Where the dialog is.
pub(super) enum Stage {
    Pin {
        what: Pin,
        field: String,
    },
    Preparing(OpsPrep),
    /// Wave 40: the Set image form, one field per container.
    Images(super::ops_w40::ImagesForm),
    /// Wave 40: looking up where a production change would go.
    Drafting(McpChange, Ticket<ProductionDraft>),
    /// Wave 40: the pull request draft, or why there is none.
    Drafted(McpChange, ProductionDraft),
    Ready,
    Unavailable(Vec<String>),
    Confirming(Ticket<ActionOutcome>),
    Stopped(Stopped),
    Unknown,
}

impl Stage {
    /// Whether the dialog is still before the confirmation, so a context switch cancels it.
    pub(super) fn cancellable(&self) -> bool {
        matches!(
            self,
            Self::Ready
                | Self::Preparing(_)
                | Self::Pin { .. }
                | Self::Images(_)
                | Self::Drafting(..)
        )
    }
}

/// Why a confirmed write did not end in Done.
pub(super) enum Stopped {
    /// The gate refused before any call (A11's production refusal arrives here).
    Refused(String),
    /// The object moved since it was shown.
    Conflict(String),
    /// Some of it ran.
    Partial(String, Vec<String>),
    /// The server failed it.
    Failed(Failure),
}

enum Plan {
    Delivery(DeliveryPlan),
    Patch(MergePatchPlan),
    Object(Box<OpPlan>),
}

/// One operator confirmation.
pub(super) struct OpsDialog {
    pub(super) context: ContextId,
    pub(super) chip: ContextChip,
    pub(super) verb: String,
    /// Wave 24: the title, where it is not the button's words.
    pub(super) title: Option<String>,
    pub(super) namespace: Option<String>,
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) early: Vec<String>,
    pub(super) stage: Stage,
    plan: Option<Plan>,
    pub(super) facts: Option<Facts>,
    pub(super) typed: String,
    pub(super) focused: bool,
    /// The debug container a confirmed plan adds.
    pub(super) debug: Option<String>,
    /// Wave 29: the sync options, on an Argo CD sync.
    pub(super) sync: Option<SyncChoice>,
}

impl fmt::Debug for OpsDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpsDialog")
            .field("verb", &self.verb)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl OpsDialog {
    pub(super) fn open(open: OpsOpen, chip: ContextChip) -> Self {
        let mut title = None;
        let mut sync = None;
        let stage = match open.start {
            OpsStart::Prepared(prep) => Stage::Preparing(prep),
            OpsStart::Sync(choice, prep) => {
                sync = Some(choice);
                Stage::Preparing(prep)
            }
            OpsStart::Object(words, prep) => {
                title = Some(words);
                Stage::Preparing(prep)
            }
            OpsStart::Pin {
                shown,
                workload,
                current,
            } => Stage::Pin {
                what: Pin::Autoscaler { shown, workload },
                field: current.to_string(),
            },
            OpsStart::Refused(reason) => Stage::Unavailable(vec![reason]),
            OpsStart::Draft(change, ticket) => Stage::Drafting(change, ticket),
        };
        Self {
            context: open.context,
            chip,
            verb: open.verb,
            title,
            namespace: open.namespace,
            kind: open.kind,
            name: open.name,
            early: open.warnings,
            stage,
            plan: None,
            facts: None,
            typed: String::new(),
            focused: false,
            debug: None,
            sync,
        }
    }

    /// Wave 29: prepares the sync again with the options now ticked. The old plan is dropped:
    /// it was dry-run with other options.
    pub(super) fn resync(&mut self, api: &Api) {
        let Some(choice) = &self.sync else {
            return;
        };
        if !matches!(self.stage, Stage::Ready | Stage::Unavailable(_)) {
            return;
        }
        let namespace = self.namespace.clone().unwrap_or_default();
        let ticket = if choice.resources.is_empty() {
            api.prepare_argo_sync(&self.context, &namespace, &self.name, choice.options)
        } else {
            api.prepare_argo_sync_selected(
                &self.context,
                (&namespace, &self.name),
                choice.options,
                choice.resources.clone(),
            )
        };
        self.stage = Stage::Preparing(OpsPrep::Delivery(ticket));
        self.plan = None;
        self.facts = None;
        self.focused = false;
    }

    /// The number typed on the Pin stage, when it is one.
    pub(super) fn pin_number(&self) -> Option<u32> {
        match &self.stage {
            Stage::Pin { field, .. } => field.trim().parse().ok(),
            Stage::Preparing(_)
            | Stage::Images(_)
            | Stage::Drafting(..)
            | Stage::Drafted(..)
            | Stage::Ready
            | Stage::Unavailable(_)
            | Stage::Confirming(_)
            | Stage::Stopped(_)
            | Stage::Unknown => None,
        }
    }

    /// Next on the Pin stage: prepares the pin with the typed number.
    pub(super) fn next(&mut self, api: &Api) {
        if matches!(self.stage, Stage::Images(_)) {
            self.images_next(api);
            return;
        }
        let Some(replicas) = self.pin_number() else {
            return;
        };
        let Stage::Pin { what, .. } = &self.stage else {
            return;
        };
        self.stage = Stage::Preparing(match what {
            Pin::Autoscaler { shown, workload } => {
                OpsPrep::Patch(api.prepare_pin_replicas(&self.context, shown, workload, replicas))
            }
            Pin::StatefulSet { workload, .. } => OpsPrep::Object(
                api.prepare_object_op(ObjectOp::Scale { replicas }, workload.patch_target()),
            ),
        });
        self.focused = false;
    }

    /// Whether the confirm button is enabled. The gate decides for real.
    pub(super) fn can_confirm(&self) -> bool {
        let Some(facts) = &self.facts else {
            return false;
        };
        matches!(self.stage, Stage::Ready)
            && self.plan.is_some()
            && facts.dry_run.0
            && (!facts.needs_typed_name || self.typed.trim() == self.name)
    }

    /// True while a confirmed write is on its way.
    pub(super) fn is_in_flight(&self) -> bool {
        matches!(self.stage, Stage::Confirming(_))
    }

    /// Whether the dialog only reports now.
    pub(super) fn is_report(&self) -> bool {
        matches!(
            self.stage,
            Stage::Unavailable(_) | Stage::Stopped(_) | Stage::Unknown | Stage::Drafted(..)
        )
    }

    /// The PR draft slot's inputs, where a refusal is shown.
    pub(super) fn pr_hook(&self) -> Option<PrDraftHook<'_>> {
        let reason = match &self.stage {
            Stage::Stopped(Stopped::Refused(reason)) => reason.as_str(),
            Stage::Unavailable(lines) => lines.first().map(String::as_str)?,
            Stage::Pin { .. }
            | Stage::Preparing(_)
            | Stage::Images(_)
            | Stage::Drafting(..)
            | Stage::Drafted(..)
            | Stage::Ready
            | Stage::Confirming(_)
            | Stage::Stopped(_)
            | Stage::Unknown => return None,
        };
        Some(PrDraftHook {
            context: &self.context,
            target: (self.namespace.as_deref(), &self.kind, &self.name),
            patch: self.facts.as_ref().map(|f| f.patch.as_str()),
            reason,
        })
    }

    /// Moves a ticket that answered to its next stage; `Done` closes the dialog.
    pub(super) fn poll(&mut self) -> Option<String> {
        let next = match &mut self.stage {
            Stage::Preparing(OpsPrep::Delivery(ticket)) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(plan)) => {
                    self.facts = Some(facts_of(&plan.plan, &plan.warnings));
                    self.plan = Some(Plan::Delivery(plan));
                    Some(Stage::Ready)
                }
                TicketPoll::Ready(Err(error)) => Some(Stage::Unavailable(match error {
                    DeliveryPrepareError::Refused(refusal) => vec![refusal.reason],
                    DeliveryPrepareError::NotRead(reason) => vec![reason],
                    DeliveryPrepareError::Failed(error) => vec![error.message],
                })),
                TicketPoll::Lost => Some(Stage::Unavailable(vec![lost()])),
            },
            Stage::Preparing(OpsPrep::Patch(ticket)) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(plan)) => {
                    self.facts = Some(facts_of(&plan, &[]));
                    self.plan = Some(Plan::Patch(plan));
                    Some(Stage::Ready)
                }
                TicketPoll::Ready(Err(error)) => Some(Stage::Unavailable(vec![error.message])),
                TicketPoll::Lost => Some(Stage::Unavailable(vec![lost()])),
            },
            Stage::Preparing(OpsPrep::Object(ticket)) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(plan)) => {
                    self.facts = Some(facts_of_op(&plan));
                    plan.verb().clone_into(&mut self.verb);
                    self.plan = Some(Plan::Object(Box::new(plan)));
                    Some(Stage::Ready)
                }
                TicketPoll::Ready(Err(error)) => Some(Stage::Unavailable(vec![error.message])),
                TicketPoll::Lost => Some(Stage::Unavailable(vec![lost()])),
            },
            Stage::Preparing(OpsPrep::Replicas(workload, ticket)) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(now)) => Some(replicas_form(workload, Some(now))),
                // A number that could not be read is left for the user to type.
                TicketPoll::Ready(Err(_)) | TicketPoll::Lost => Some(replicas_form(workload, None)),
            },
            Stage::Preparing(OpsPrep::Images(workload, ticket)) => {
                super::ops_w40::poll_images(workload, ticket)
            }
            Stage::Drafting(change, ticket) => super::ops_w40::poll_draft(change, ticket),
            Stage::Confirming(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(outcome) => match outcome {
                    ActionOutcome::Done { summary } => return Some(summary),
                    ActionOutcome::Cancelled { reason } => {
                        Some(Stage::Stopped(Stopped::Refused(reason)))
                    }
                    ActionOutcome::Conflict { message, .. } => {
                        Some(Stage::Stopped(Stopped::Conflict(message)))
                    }
                    ActionOutcome::Partial { done, remaining } => {
                        Some(Stage::Stopped(Stopped::Partial(done, remaining)))
                    }
                    ActionOutcome::Failed(error) => {
                        Some(Stage::Stopped(Stopped::Failed(Failure::of(&error))))
                    }
                },
                TicketPoll::Lost => Some(Stage::Unknown),
            },
            Stage::Pin { .. }
            | Stage::Images(_)
            | Stage::Drafted(..)
            | Stage::Ready
            | Stage::Unavailable(_)
            | Stage::Stopped(_)
            | Stage::Unknown => None,
        };
        if let Some(next) = next {
            self.stage = next;
            self.focused = false;
        }
        None
    }

    /// Sends the confirmation to the gate. Only from `Ready` with the button enabled.
    pub(super) fn confirm(&mut self, api: &Api) {
        if !self.can_confirm() {
            return;
        }
        let Some(plan) = self.plan.take() else {
            return;
        };
        let needs_name = self.facts.as_ref().is_some_and(|f| f.needs_typed_name);
        let confirmation = Confirmation {
            typed_name: needs_name.then(|| self.typed.trim().to_owned()),
        };
        self.stage = Stage::Confirming(match plan {
            Plan::Delivery(plan) => api.confirm_delivery(plan, confirmation),
            Plan::Patch(plan) => api.confirm_merge_patch(plan, confirmation),
            Plan::Object(plan) => {
                self.debug = plan.debug_container().map(str::to_owned);
                api.confirm_op(*plan, confirmation)
            }
        });
        self.focused = false;
    }
}

pub(super) fn lost() -> String {
    "The request stopped before it answered.".to_owned()
}

/// What the dry run says, and whether it lets the change through.
fn dry_run_lines(dry_run: &DryRun) -> (bool, Vec<String>) {
    match dry_run {
        DryRun::Accepted { summary } => (true, vec![format!("Dry run: {summary}")]),
        DryRun::Rejected(error) => (
            false,
            vec![
                format!("The server rejected the dry run: {}", error.message),
                "Nothing was sent, and the button is disabled.".to_owned(),
            ],
        ),
        DryRun::NotOffered { reason } => (true, vec![format!("No dry run: {reason}")]),
    }
}

fn facts_of_op(plan: &OpPlan) -> Facts {
    Facts {
        effect: plan.effect().to_owned(),
        risk: plan.risk(),
        dry_run: dry_run_lines(plan.dry_run()),
        warnings: plan
            .notes()
            .iter()
            .map(|note| (note.clone(), Vec::new()))
            .collect(),
        needs_typed_name: plan.needs_typed_name(),
        version: plan.resource_version().to_owned(),
        kind: plan.target().kind.clone(),
        patch: String::new(),
        view: plan.view().cloned(),
    }
}

fn facts_of(plan: &MergePatchPlan, warnings: &[kubecortex_core::DeliveryWarning]) -> Facts {
    Facts {
        effect: plan.effect().to_owned(),
        risk: plan.risk(),
        dry_run: dry_run_lines(plan.dry_run()),
        warnings: warnings
            .iter()
            .map(|w| (w.title.clone(), w.lines.clone()))
            .collect(),
        needs_typed_name: plan.needs_typed_name(),
        version: plan.resource_version().to_owned(),
        kind: plan.target().kind.clone(),
        patch: plan.patch().to_string(),
        view: None,
    }
}

/// The form that asks for a number of replicas, from the number there is `now`.
fn replicas_form(workload: &ObjectRef, now: Option<u32>) -> Stage {
    Stage::Pin {
        what: Pin::StatefulSet {
            workload: workload.clone(),
            now,
        },
        field: now.map_or_else(String::new, |n| n.to_string()),
    }
}

#[cfg(test)]
mod tests {
    //! provenance: derived from the W11 screens brief (A11: where the Api refuses, the dialog
    //! shows its reason, and the refusal's hook is handed that reason and the target).
    use super::*;

    #[test]
    fn a_refusal_is_a_report_with_the_pr_draft_hook() {
        let reason = "prod-payments is production (A11)".to_owned();
        let dialog = OpsDialog::open(
            OpsOpen {
                context: ContextId("prod-payments".to_owned()),
                verb: "Pin replicas".to_owned(),
                namespace: Some("checkout".to_owned()),
                kind: "Deployment".to_owned(),
                name: "orders-worker".to_owned(),
                warnings: Vec::new(),
                start: OpsStart::Refused(reason.clone()),
            },
            ContextChip {
                name: "prod-payments".to_owned(),
                color: egui::Color32::WHITE,
            },
        );
        assert!(dialog.is_report());
        assert!(!dialog.can_confirm());
        let hook = dialog.pr_hook();
        assert_eq!(hook.as_ref().map(|h| h.reason), Some(reason.as_str()));
        assert_eq!(
            hook.map(|h| h.target),
            Some((Some("checkout"), "Deployment", "orders-worker"))
        );
    }
}
