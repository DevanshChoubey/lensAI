//! The Changes and Activity tabs of the application page (`w29ChangesTab` and `w29ActivityTab`
//! in `design/mock/index.html`). Changes lists the declared resources with their sync and the
//! field differences Argo CD does not store (Unsupported, with the engine's reason). Activity is
//! the operation history: a running operation pinned on top with Terminate, the outcome chips,
//! and Rollback per history entry, off while auto-sync is on.

use super::a11;
use super::argo_page::{DELETING, disabled};
use super::argo_page_tree::{grid, health_cell, key_of, sync_cell};
use super::common::{self, Cell, Row};
use super::{OpsAsk, OpsFeed, OpsRequest, Out};
use crate::screens::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    ArgoAppDetail, ArgoAppRow, ArgoResource, ArgoSync, AutoSync, Initiator, OperationEntry,
    Outcome, Reported, app_activity,
};

/// Why Rollback is off while auto-sync is on (the engine's words).
const AUTO_SYNC_ON: &str = "Argo CD does not roll back while auto-sync is on. Suspend auto-sync \
                            first.";

/// Why Rollback is off for the revision that runs now.
const DEPLOYED_NOW: &str = "This revision is deployed now";

/// The Changes tab: the out-of-sync resources, the field differences Argo CD does not keep, and
/// the events each resource has (not read yet).
pub(super) fn changes(ui: &mut Ui, ctx: &ContentCtx<'_>, d: &ArgoAppDetail) {
    let theme = ctx.theme;
    let summary = &d.summary;
    common::section(ui, &theme, |ui| {
        if summary.out_of_sync == 0 {
            common::line(ui, &theme, "No declared resource reports OutOfSync.");
        } else {
            let names: Vec<String> = summary
                .out_of_sync_resources
                .iter()
                .map(|r| format!("{} {}", r.kind, r.name))
                .collect();
            common::notice(
                ui,
                &theme,
                common::Tone::Info,
                &differ_title(summary.out_of_sync),
                &[names.join(", ")],
            );
            common::notice(
                ui,
                &theme,
                common::Tone::Info,
                "Field-level differences: Unsupported",
                std::slice::from_ref(&summary.field_diff_unsupported),
            );
        }
    });
    let rows: Vec<Row> = d.resources.iter().map(change_row).collect();
    let columns = vec![
        common::column("Kind", Some(110.0), false),
        common::column("Name", None, false),
        common::column("Namespace", Some(110.0), true),
        common::column("Sync", Some(116.0), false),
        common::column("Health", Some(126.0), false),
        common::column("Differences from Git", None, false),
    ];
    common::section(ui, &theme, |ui| {
        grid(ui, ctx, "argo-changes", &columns, &rows);
        common::muted(
            ui,
            &theme,
            "Recent events per resource: Unsupported, events per resource are not read on this \
             page yet.",
        );
    });
}

fn differ_title(count: u32) -> String {
    match count {
        1 => "1 object differs from Git".to_owned(),
        n => format!("{n} objects differ from Git"),
    }
}

fn change_row(r: &ArgoResource) -> Row {
    Row {
        key: key_of(r),
        cells: vec![
            Cell::Text(r.kind.clone()),
            Cell::Name(r.name.clone()),
            Cell::Text(r.namespace.clone().unwrap_or_default()),
            sync_cell(r),
            health_cell(r),
            Cell::Muted(difference(r)),
        ],
    }
}

/// What differs, for one resource: the field-level diff is not read, so an out-of-sync resource
/// says so, and a sync that would prune it says that too.
fn difference(r: &ArgoResource) -> String {
    match &r.sync {
        Reported::Value(ArgoSync::OutOfSync) if r.requires_pruning => {
            "Unsupported here; a sync would prune it".to_owned()
        }
        Reported::Value(ArgoSync::OutOfSync) => "Unsupported here (see above)".to_owned(),
        Reported::Value(ArgoSync::Synced) => "none".to_owned(),
        Reported::Value(ArgoSync::Unknown) | Reported::Absent => "not reported".to_owned(),
        Reported::Unsupported { reason } => format!("Unsupported: {reason}"),
    }
}

/// The Activity tab: the operations, newest first, with a running one pinned.
pub(super) fn activity(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (app, d): (&ArgoAppRow, &ArgoAppDetail),
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let entries = app_activity(d);
    let auto = matches!(app.policy, AutoSync::Automated { .. });
    let reason = if auto {
        Some(AUTO_SYNC_ON)
    } else if app.deleting.is_some() {
        Some(DELETING)
    } else {
        None
    };
    common::section(ui, &theme, |ui| {
        if entries.is_empty() {
            common::muted(
                ui,
                &theme,
                "No operation has run yet, so there is no history.",
            );
            return;
        }
        egui::Grid::new(("argo-activity", app.name.as_str()))
            .num_columns(6)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                for head in ["When", "Outcome", "What", "Revision", "Started by", ""] {
                    common::muted(ui, &theme, head);
                }
                ui.end_row();
                for entry in &entries {
                    entry_row(ui, ctx, feed, app, entry, reason, out);
                    ui.end_row();
                }
            });
        if let Some(reason) = reason
            && entries.iter().any(|e| e.history_id.is_some())
        {
            common::muted(ui, &theme, reason);
        }
    });
}

/// One row of Activity: its cells, then the action it offers (Terminate, Rollback or none).
fn entry_row(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    app: &ArgoAppRow,
    entry: &OperationEntry,
    reason: Option<&str>,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let ns = app.namespace.as_deref().unwrap_or("");
    let when = common::ago(entry.at, ctx.view.now, "not recorded");
    common::muted(ui, &theme, &when);
    let (tone, label) = outcome_chip(&entry.outcome);
    pill(ui, &theme.palette, tone, &label);
    let what = match (&entry.outcome, entry.history_id) {
        (Outcome::Deployed, Some(id)) => format!("Deployed #{id}"),
        (Outcome::Deployed, None) => "Deployed".to_owned(),
        (Outcome::Unsupported(_), _) => "Unsupported phase".to_owned(),
        (
            Outcome::Running
            | Outcome::Terminating
            | Outcome::Failed
            | Outcome::Error
            | Outcome::Succeeded,
            _,
        ) => "Sync attempt".to_owned(),
    };
    ui.label(what);
    match &entry.revision {
        Some(rev) => ui.label(rev.as_str()),
        None => ui.label(RichText::new("not recorded").color(theme.palette.ink_3)),
    };
    ui.label(started_by(&entry.by));
    match (&entry.outcome, entry.history_id) {
        (Outcome::Running, _) if entry.pinned => {
            let terminate = a11::Action {
                kind: ChangeKind::ArgoTerminate,
                target: (Some(ns), "Application", app.name.as_str()),
                button: (egui_phosphor::regular::STOP, "Terminate"),
                primary: false,
            };
            if a11::action(ui, ctx, feed, &terminate) {
                out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::ArgoTerminate {
                    namespace: ns.to_owned(),
                    name: app.name.clone(),
                })));
            }
        }
        (_, Some(id)) => {
            let button = (egui_phosphor::regular::ARROW_COUNTER_CLOCKWISE, "Rollback");
            if entry.current {
                disabled(ui, ctx, button, DEPLOYED_NOW, false);
            } else if let Some(reason) = reason {
                disabled(ui, ctx, button, reason, false);
            } else {
                let rollback = a11::Action {
                    kind: ChangeKind::ArgoRollback,
                    target: (Some(ns), "Application", app.name.as_str()),
                    button,
                    primary: false,
                };
                if a11::action(ui, ctx, feed, &rollback) {
                    out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::ArgoRollback {
                        namespace: ns.to_owned(),
                        name: app.name.clone(),
                        id,
                    })));
                }
            }
        }
        (_, None) => {
            ui.label("");
        }
    }
}

/// The outcome chip's tone and words: each outcome as the engine names it.
fn outcome_chip(outcome: &Outcome) -> (PillTone, String) {
    let tone = match outcome {
        Outcome::Running | Outcome::Terminating => PillTone::Warn,
        Outcome::Failed | Outcome::Error => PillTone::Bad,
        Outcome::Succeeded | Outcome::Deployed => PillTone::Ok,
        Outcome::Unsupported(_) => PillTone::Idle,
    };
    (tone, outcome.label())
}

/// Who started the operation, as the engine reads it.
fn started_by(by: &Initiator) -> String {
    match by {
        Initiator::User { username } => username.clone(),
        Initiator::Automated => "automated sync".to_owned(),
        Initiator::Unknown => "not recorded".to_owned(),
    }
}
