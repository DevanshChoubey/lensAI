//! The Changes and Activity tabs of the application page (`w29ChangesTab` and `w29ActivityTab`
//! in `design/mock/index.html`). Changes lists the declared resources with their sync, the
//! field differences Argo CD does not store (Unsupported, with the engine's reason), and each
//! resource's recent events with those of what it owns (Wave 30: 5, newest first, then "N
//! more"). Activity is
//! the operation history: a running operation pinned on top with Terminate, the outcome chips,
//! and Rollback per history entry, off while auto-sync is on.

use super::a11;
use super::argo_page::{DELETING, disabled};
use super::argo_page_owned::{self, EventsGap};
use super::argo_page_tree::{grid, health_cell, key_of, sync_cell};
use super::common::{self, Cell, Row};
use super::{OpsAsk, OpsFeed, OpsRequest, Out, PageState};
use crate::screens::pill::{PillTone, pill};
use crate::screens::table::Column;
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    ArgoAppDetail, ArgoAppRow, ArgoResource, ArgoSync, AutoSync, EventRow, EventType, Initiator,
    OperationEntry, Outcome, OwnedTree, Reported, ResourceEvents, app_activity, resource_events,
};

/// Why Rollback is off while auto-sync is on (the engine's words).
const AUTO_SYNC_ON: &str = "Argo CD does not roll back while auto-sync is on. Suspend auto-sync \
                            first.";

/// Why Rollback is off for the revision that runs now.
const DEPLOYED_NOW: &str = "This revision is deployed now";

/// The Changes tab: the out-of-sync resources, the field differences Argo CD does not keep, and
/// the recent events of each resource and what it owns.
pub(super) fn changes(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    (app, d): (&ArgoAppRow, &ArgoAppDetail),
    (page, wide): (&PageState, bool),
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let owned = argo_page_owned::read(feed, (app, d), out);
    summary_section(ui, ctx, d, page.focus.as_deref());
    let events: Vec<Option<ResourceEvents>> = d
        .resources
        .iter()
        .map(|r| {
            owned
                .events
                .as_ref()
                .ok()
                .map(|rows| events_of(rows, r, owned.tree.as_ref()))
        })
        .collect();
    let rows: Vec<Row> = d
        .resources
        .iter()
        .zip(&events)
        .map(|(r, e)| change_row(r, e.as_ref()))
        .collect();
    let columns = vec![
        common::column("Kind", Some(110.0), false),
        common::column("Name", None, false),
        common::column("Namespace", Some(110.0), true),
        common::column("Sync", Some(116.0), false),
        common::column("Health", Some(126.0), false),
        common::column("Differences from Git", None, false),
        // The mock draws the events column on the expanded page only (`w29ChangesTab`).
        Column {
            enabled: wide,
            ..common::column("Recent events", Some(140.0), false)
        },
    ];
    common::section(ui, &theme, |ui| {
        grid(ui, ctx, "argo-changes", &columns, &rows);
    });
    common::section(ui, &theme, |ui| {
        common::muted(
            ui,
            &theme,
            "Recent events: the last 5 for each resource and what it owns, newest first. The \
             API server keeps events for about an hour.",
        );
        // The events not read, and the kinds not read: their events are missing below.
        let mut issues = Vec::new();
        match &owned.events {
            Ok(_) => {}
            Err(EventsGap::Reading(line)) => common::muted(ui, &theme, line),
            Err(EventsGap::Issue(issue)) => issues.push(issue.clone()),
        }
        issues.extend(owned.issues.iter().cloned());
        super::issue_line::lines_inline(ui, ctx, "changes-gaps", &issues);
        for line in &owned.lines {
            common::muted(ui, &theme, line);
        }
        let mut order: Vec<usize> = (0..d.resources.len()).collect();
        // The resource the issue named comes first.
        order.sort_by_key(|i| {
            d.resources
                .get(*i)
                .is_none_or(|r| page.focus.as_deref() != Some(&format!("{} {}", r.kind, r.name)))
        });
        for i in order {
            if let (Some(r), Some(Some(e))) = (d.resources.get(i), events.get(i)) {
                resource_events_block(ui, ctx, r, e);
            }
        }
    });
}

/// The top of Changes: the issue it was opened from, what differs from Git, and the field
/// differences Argo CD does not keep.
fn summary_section(ui: &mut Ui, ctx: &ContentCtx<'_>, d: &ArgoAppDetail, focus: Option<&str>) {
    let theme = ctx.theme;
    let summary = &d.summary;
    common::section(ui, &theme, |ui| {
        if let Some(object) = focus {
            common::line(ui, &theme, &format!("From the issue: {object}"));
        }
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
}

/// The events of `r` and what it owns, when its namespace is the one read.
fn events_of(rows: &[EventRow], r: &ArgoResource, tree: Option<&OwnedTree>) -> ResourceEvents {
    let namespace = r.namespace.as_deref().unwrap_or("");
    resource_events(rows, (&r.kind, namespace, &r.name), tree)
}

/// One resource's recent events: its kind and name, then up to 5 lines, then "N more".
fn resource_events_block(ui: &mut Ui, ctx: &ContentCtx<'_>, r: &ArgoResource, e: &ResourceEvents) {
    if e.shown.is_empty() {
        return;
    }
    let theme = ctx.theme;
    let p = theme.palette;
    ui.add_space(6.0);
    ui.label(
        RichText::new(format!("{} {}", r.kind, r.name))
            .font(crate::theme::semibold_font(13.0))
            .color(p.ink),
    );
    for ev in &e.shown {
        let when = common::ago(
            ev.last_seen.or(ev.first_seen),
            ctx.view.now,
            "time not recorded",
        );
        let warn = matches!(ev.event_type, EventType::Warning);
        let (kind, name) = &ev.involved;
        let text = format!("{when} · {kind} {name} · {} · {}", ev.reason, ev.message);
        let color = if warn { p.warn } else { p.ink_2 };
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).wrap());
    }
    if e.more > 0 {
        common::muted(ui, &theme, &format!("{} more", e.more));
    }
}

fn differ_title(count: u32) -> String {
    match count {
        1 => "1 object differs from Git".to_owned(),
        n => format!("{n} objects differ from Git"),
    }
}

fn change_row(r: &ArgoResource, events: Option<&ResourceEvents>) -> Row {
    Row {
        key: key_of(r),
        cells: vec![
            Cell::Text(r.kind.clone()),
            Cell::Name(r.name.clone()),
            Cell::Text(r.namespace.clone().unwrap_or_default()),
            sync_cell(r),
            health_cell(r),
            Cell::Muted(difference(r)),
            Cell::Muted(event_count(events)),
        ],
    }
}

/// The events column: how many recent events, or that they were not read.
fn event_count(events: Option<&ResourceEvents>) -> String {
    match events.map(|e| e.shown.len() + e.more) {
        None => "not read".to_owned(),
        Some(0) => "none in the last hour".to_owned(),
        Some(1) => "1 recent event".to_owned(),
        Some(n) => format!("{n} recent events"),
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
