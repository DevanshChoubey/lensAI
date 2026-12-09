//! The History tab of an object pane (Wave 37, `ghist` in the mock): what this app saw the object
//! do while it was open, newest first, each with the field manager that wrote it. Rows are the
//! recorder's (`kubecortex_api::changes_log`); before the recorder has read the context there is
//! nothing to show and the tab says so. A change from before the recording began is not known and
//! never drawn. A value under a credential name is already hidden by the recorder.

use crate::screens::pill::{PillTone, pill};
use crate::shell::{ClockZone, format_hm, format_hms};
use crate::theme::{self, Theme};
use egui::{Id, RichText, Ui};
use kubecortex_api::Api;
use kubecortex_api::changes_log::{ChangeKind, RECORDED_KINDS, Recorded};
use kubecortex_core::{ObjectRef, sanitize_log_text};

/// Which rows are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Filter {
    #[default]
    All,
    Warnings,
    Changes,
}

fn keeps(filter: Filter, kind: ChangeKind) -> bool {
    match filter {
        Filter::All => true,
        Filter::Warnings => kind == ChangeKind::Warning,
        Filter::Changes => matches!(kind, ChangeKind::Spec | ChangeKind::Status),
    }
}

fn chip(kind: ChangeKind) -> (&'static str, PillTone) {
    match kind {
        ChangeKind::Spec => ("Spec", PillTone::Idle),
        ChangeKind::Status => ("Status", PillTone::Idle),
        ChangeKind::Warning => ("Warning event", PillTone::Warn),
    }
}

const WHEN: f32 = 76.0;
const KIND: f32 = 110.0;
const BY: f32 = 190.0;

fn row(ui: &mut Ui, theme: &Theme, zone: ClockZone, index: usize, r: &Recorded) {
    let p = theme.palette;
    let (label, tone) = chip(r.kind);
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.allocate_ui(egui::vec2(WHEN, 20.0), |ui| {
            ui.label(RichText::new(format_hms(r.at, zone)).color(p.ink_2));
        });
        ui.allocate_ui(egui::vec2(KIND, 20.0), |ui| {
            pill(ui, &p, tone, label);
        });
        let what_width = (width - WHEN - KIND - BY - 40.0).max(160.0);
        ui.allocate_ui(egui::vec2(what_width, 20.0), |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(sanitize_log_text(r.what.clone())).color(p.ink));
                if !r.diff.is_empty() {
                    egui::CollapsingHeader::new(RichText::new("Diff").color(p.ink_2))
                        .id_salt(("history-diff", index))
                        .show(ui, |ui| {
                            for l in &r.diff {
                                let before = l.before.as_deref().unwrap_or("(not set)");
                                let after = l.after.as_deref().unwrap_or("(removed)");
                                ui.label(
                                    RichText::new(format!(
                                        "{}: {} -> {}",
                                        l.path,
                                        sanitize_log_text(before.to_owned()),
                                        sanitize_log_text(after.to_owned())
                                    ))
                                    .monospace()
                                    .color(p.ink_2),
                                );
                            }
                        });
                }
            });
        });
        ui.allocate_ui(egui::vec2(BY, 20.0), |ui| {
            let text = r.by.clone().unwrap_or_else(|| "not recorded".to_owned());
            ui.label(
                RichText::new(sanitize_log_text(text))
                    .monospace()
                    .color(p.ink_2),
            );
        });
    });
    ui.separator();
}

/// Draws the tab for `of`.
pub(crate) fn show(ui: &mut Ui, (theme, zone): (&Theme, ClockZone), api: &Api, of: &ObjectRef) {
    let p = theme.palette;
    if !RECORDED_KINDS.contains(&of.kind) {
        ui.label(RichText::new("Changes to this kind are not recorded.").color(p.ink_3));
        return;
    }
    let Some(history) = api.history_of(of) else {
        ui.label(RichText::new("Recording has not started on this context yet.").color(p.ink_3));
        return;
    };
    let id = Id::new("history-filter");
    let mut filter: Filter = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.selectable_value(&mut filter, Filter::All, "All");
        ui.selectable_value(&mut filter, Filter::Warnings, "Warnings");
        ui.selectable_value(&mut filter, Filter::Changes, "Spec and status");
        ui.label(RichText::new("Kept in memory for this session, newest first").color(p.ink_3));
    });
    ui.data_mut(|d| d.insert_temp(id, filter));
    if history.events_note.is_some() {
        ui.label(
            RichText::new(
                "Events: no access in this namespace, so only spec and status changes are shown.",
            )
            .color(p.ink_3),
        );
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (title, width) in [("When", WHEN), ("Kind", KIND)] {
            ui.allocate_ui(egui::vec2(width, 18.0), |ui| {
                ui.label(RichText::new(title).font(theme::semibold_font(12.0)).color(p.ink_3));
            });
        }
        ui.label(RichText::new("What").font(theme::semibold_font(12.0)).color(p.ink_3));
        ui.label(RichText::new("By").font(theme::semibold_font(12.0)).color(p.ink_3))
            .on_hover_text(
                "The field manager that wrote the change (from managedFields), or the component that wrote the event. Not a person.",
            );
    });
    ui.separator();
    let shown: Vec<&Recorded> = history
        .rows
        .iter()
        .filter(|r| keeps(filter, r.kind))
        .collect();
    if history.rows.is_empty() {
        ui.add_space(12.0);
        ui.label(
            RichText::new("Nothing changed")
                .font(theme::semibold_font(15.0))
                .color(p.ink),
        );
        ui.label(
            RichText::new(format!(
                "No spec or status change since {}, and no Warning event for {}.",
                format_hm(history.started, zone),
                sanitize_log_text(of.name.clone())
            ))
            .color(p.ink_3),
        );
        return;
    }
    if shown.is_empty() {
        ui.label(RichText::new("Nothing matches this filter.").color(p.ink_3));
    }
    for (i, r) in shown.iter().enumerate() {
        row(ui, theme, zone, i, r);
    }
    if filter != Filter::Warnings {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.allocate_ui(egui::vec2(WHEN, 20.0), |ui| {
                ui.label(RichText::new(format_hms(history.started, zone)).color(p.ink_3));
            });
            ui.allocate_ui(egui::vec2(KIND, 20.0), |ui| {
                pill(ui, &p, PillTone::Idle, "Started");
            });
            ui.label(
                RichText::new(
                    "Recording started: KubeCortex AI opened this context. Spec and status changes before this are not known.",
                )
                .color(p.ink_3),
            );
        });
    }
}
