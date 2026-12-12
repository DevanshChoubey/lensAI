//! Wave 40: the Set image form and the pull request draft of a production change. The words
//! come from the Api (`workload_words`, `Api::draft_pull_request`); this module holds the typed
//! fields and starts the prepare the user asked for (rule C5).

use super::ops::{OpsDialog, OpsPrep, Stage, lost};
use kubecortex_api::{Api, ChangeKind, ProductionDraft, ProductionVerdict, Ticket, TicketPoll};
use kubecortex_core::{ActionFacts, ImageChange, McpChange, ObjectRef, QueryError, WorkloadAction};

/// The next stage once the workload's containers are read: the form, or why there is none.
pub(super) fn poll_images(
    workload: &ObjectRef,
    ticket: &mut Ticket<Result<ActionFacts, QueryError>>,
) -> Option<Stage> {
    match ticket.poll() {
        TicketPoll::Pending => None,
        TicketPoll::Ready(Ok(now)) => Some(Stage::Images(ImagesForm::of(workload.clone(), &now))),
        TicketPoll::Ready(Err(error)) => Some(Stage::Unavailable(vec![error.message])),
        TicketPoll::Lost => Some(Stage::Unavailable(vec![lost()])),
    }
}

/// The next stage once the pull request draft is looked up.
pub(super) fn poll_draft(
    change: &McpChange,
    ticket: &mut Ticket<ProductionDraft>,
) -> Option<Stage> {
    match ticket.poll() {
        TicketPoll::Pending => None,
        TicketPoll::Ready(draft) => Some(Stage::Drafted(change.clone(), draft)),
        TicketPoll::Lost => Some(Stage::Unavailable(vec![lost()])),
    }
}

/// One container of the Set image form.
#[derive(Debug, Clone)]
pub(super) struct ImageField {
    pub(super) container: String,
    pub(super) current: String,
    /// The image in the field, started from the current one; left as it is, nothing changes.
    pub(super) text: String,
}

/// The Set image form: one field per container, started from its current image.
#[derive(Debug, Clone)]
pub(super) struct ImagesForm {
    pub(super) workload: ObjectRef,
    pub(super) fields: Vec<ImageField>,
}

impl ImagesForm {
    /// The form for `workload`, from the containers it has now.
    pub(super) fn of(workload: ObjectRef, now: &ActionFacts) -> Self {
        Self {
            workload,
            fields: now
                .containers
                .iter()
                .map(|c| ImageField {
                    container: c.name.clone(),
                    current: c.image.clone(),
                    text: c.image.clone(),
                })
                .collect(),
        }
    }

    /// The containers whose image was typed and differs from the current one.
    pub(super) fn changes(&self) -> Vec<ImageChange> {
        self.fields
            .iter()
            .filter(|f| !f.text.trim().is_empty() && f.text.trim() != f.current)
            .map(|f| ImageChange {
                container: f.container.clone(),
                from: f.current.clone(),
                to: f.text.trim().to_owned(),
            })
            .collect()
    }
}

impl OpsDialog {
    /// Next on the Set image form: a production context gets the pull request draft, any other
    /// the prepared change with its dry run.
    pub(super) fn images_next(&mut self, api: &Api) {
        let Stage::Images(form) = &self.stage else {
            return;
        };
        let changes = form.changes();
        if changes.is_empty() {
            return;
        }
        let workload = form.workload.clone();
        self.stage = match api.production_gate(&self.context, ChangeKind::SetImage) {
            ProductionVerdict::Allowed => {
                Stage::Preparing(OpsPrep::Object(api.prepare_workload_action(
                    WorkloadAction::SetImage { changes },
                    workload.patch_target(),
                )))
            }
            ProductionVerdict::PullRequest => {
                let change = McpChange::SetImage {
                    target: workload,
                    changes,
                };
                let ticket = api.draft_pull_request(change.clone(), self.verb.clone());
                Stage::Drafting(change, ticket)
            }
            ProductionVerdict::Unsupported { reason } => Stage::Unavailable(vec![reason]),
        };
        self.focused = false;
    }
}
