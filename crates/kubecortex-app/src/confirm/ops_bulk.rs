//! The confirmation for syncing several Argo CD applications at once (`delivConfirm(
//! "argo-sync-bulk")` and `DELIV_NOTE["argo-sync-bulk"]` in `design/mock/index.html`; rules A4,
//! A5).
//!
//! Each application is its own [`OpsDialog`]: its own prepare (read, bound `resourceVersion`,
//! server dry run), its own plan and its own confirmation through `Api::confirm_delivery`, so the
//! gate decides for each and one refusal does not stop the others. This module only holds them
//! together: the button is enabled when every dry run passed, Confirm sends each plan, and the
//! dialog closes with the mock's note only when every one went through. Otherwise it stays as a
//! report naming each application's end. Nothing is worked out here (rule C5).
//!
//! A protected context draws no bulk sync (owner decision 2026-12-01), so the protected path
//! below is a backstop: should a bulk request reach it there, nothing can be confirmed.

use super::ContextChip;
use super::ops::{OpsDialog, OpsOpen, OpsStart, Stage};
use kubecortex_api::{Api, DeliveryPlan, DeliveryPrepareError, Ticket};
use kubecortex_core::ContextId;
use std::fmt;

/// The mock's note when every sync request went through.
pub(super) const DONE_NOTE: &str = "Sync requested for each application. The controller decides \
                                    what it applies; each row updates when it reports";

/// The target's namespace when the applications are in more than one.
const SEVERAL: &str = "several, named below";

/// One application to sync: where it is and its prepare, already started.
pub struct BulkItem {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// `Api::prepare_argo_sync` for it.
    pub prep: Ticket<Result<DeliveryPlan, DeliveryPrepareError>>,
}

/// What the app hands over to open the bulk confirmation.
pub struct BulkOpen {
    /// The context they are in.
    pub context: ContextId,
    /// Each ticked application, in the list's order.
    pub items: Vec<BulkItem>,
}

/// One application of the dialog: its own operator dialog, and the engine's summary once its
/// write went through.
pub(super) struct Entry {
    pub(super) dialog: OpsDialog,
    pub(super) done: Option<String>,
}

/// The bulk sync confirmation.
pub(super) struct BulkDialog {
    pub(super) chip: ContextChip,
    pub(super) entries: Vec<Entry>,
    /// Confirm was pressed: from here the dialog reports.
    pub(super) confirmed: bool,
}

impl fmt::Debug for BulkDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BulkDialog")
            .field("names", &self.names())
            .field("confirmed", &self.confirmed)
            .finish_non_exhaustive()
    }
}

impl BulkDialog {
    pub(super) fn open(open: BulkOpen, chip: &ContextChip) -> Self {
        let entries = open
            .items
            .into_iter()
            .map(|item| Entry {
                dialog: OpsDialog::open(
                    OpsOpen {
                        context: open.context.clone(),
                        verb: "Sync application".to_owned(),
                        namespace: Some(item.namespace),
                        kind: "Application".to_owned(),
                        name: item.name,
                        warnings: Vec::new(),
                        start: OpsStart::Prepared(super::OpsPrep::Delivery(item.prep)),
                    },
                    chip.clone(),
                ),
                done: None,
            })
            .collect();
        Self {
            chip: chip.clone(),
            entries,
            confirmed: false,
        }
    }

    /// The applications' names, in order.
    pub(super) fn names(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.dialog.name.clone()).collect()
    }

    /// The verb: "Sync 2 applications" (the mock's).
    pub(super) fn verb(&self) -> String {
        match self.entries.len() {
            1 => "Sync 1 application".to_owned(),
            n => format!("Sync {n} applications"),
        }
    }

    /// The target's namespace: the one every application is in, or, when they differ, words
    /// that say so (each line below names its own). Never "cluster-scoped": Applications are
    /// namespaced.
    pub(super) fn namespace(&self) -> &str {
        let first = self
            .entries
            .first()
            .and_then(|e| e.dialog.namespace.as_deref());
        match first {
            Some(ns)
                if self
                    .entries
                    .iter()
                    .all(|e| e.dialog.namespace.as_deref() == Some(ns)) =>
            {
                ns
            }
            Some(_) | None => SEVERAL,
        }
    }

    /// Whether any application's plan asks for its name typed (a protected context).
    pub(super) fn protected(&self) -> bool {
        self.entries
            .iter()
            .any(|e| e.dialog.facts.as_ref().is_some_and(|f| f.needs_typed_name))
    }

    /// True while any dry run is still on its way.
    pub(super) fn is_preparing(&self) -> bool {
        self.entries
            .iter()
            .any(|e| matches!(e.dialog.stage, Stage::Preparing(_)))
    }

    /// How many dry runs the server accepted.
    pub(super) fn accepted(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.dialog.facts.as_ref().is_some_and(|f| f.dry_run.0))
            .count()
    }

    /// Whether Confirm is enabled: every application is ready and could be confirmed on its own.
    /// One that needs its name typed (a protected context, which draws no bulk sync) keeps it off.
    pub(super) fn can_confirm(&self) -> bool {
        !self.confirmed
            && !self.entries.is_empty()
            && self.entries.iter().all(|e| e.dialog.can_confirm())
    }

    /// True while any confirmed write is on its way. A write that went through stays in its
    /// dialog's `Confirming` stage (its poll hands the summary over instead), so it is skipped.
    pub(super) fn is_in_flight(&self) -> bool {
        self.entries
            .iter()
            .any(|e| e.done.is_none() && e.dialog.is_in_flight())
    }

    /// Whether the dialog only reports now (confirmed, and every answer is in).
    pub(super) fn is_report(&self) -> bool {
        self.confirmed && !self.is_in_flight()
    }

    /// Polls each application's ticket. True once every write went through: the dialog closes.
    pub(super) fn poll(&mut self) -> bool {
        for entry in &mut self.entries {
            if entry.done.is_none()
                && let Some(summary) = entry.dialog.poll()
            {
                entry.done = Some(summary);
            }
        }
        self.confirmed && self.entries.iter().all(|e| e.done.is_some())
    }

    /// Sends each plan to the gate. Only with the button enabled.
    pub(super) fn confirm(&mut self, api: &Api) {
        if !self.can_confirm() {
            return;
        }
        for entry in &mut self.entries {
            entry.dialog.confirm(api);
        }
        self.confirmed = true;
    }
}
