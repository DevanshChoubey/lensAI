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
use kubecortex_api::history_store::StoreStatus;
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

/// A cell of fixed width, so the columns line up.
fn fixed(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            add(ui);
        },
    );
}

/// The width of the What column in a row `avail` wide.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn what_width(avail: f32) -> f32 {
    (avail - WHEN - KIND - BY - 40.0).max(160.0)
}

const WHEN: f32 = 76.0;
const KIND: f32 = 110.0;
const BY: f32 = 190.0;

fn row(ui: &mut Ui, theme: &Theme, zone: ClockZone, index: usize, r: &Recorded) {
    let p = theme.palette;
    let (label, tone) = chip(r.kind);
    let what_width = what_width(ui.available_width());
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        fixed(ui, WHEN, |ui| {
            ui.label(RichText::new(format_hms(r.at, zone)).color(p.ink_2));
        });
        fixed(ui, KIND, |ui| {
            pill(ui, &p, tone, label);
        });
        fixed(ui, what_width, |ui| {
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
        fixed(ui, BY, |ui| {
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
#[expect(
    clippy::float_arithmetic,
    clippy::too_many_lines,
    reason = "layout in points (rule A8); one tab, one function"
)]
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
        let words = match api.history_status(&of.context) {
            Some(StoreStatus::Readable) => "Saved on this computer for 7 days, newest first",
            Some(StoreStatus::Unreadable { .. } | StoreStatus::OtherSchema { .. }) => {
                "Saved changes are not readable (Settings > Context > Saved history); this session's changes, newest first"
            }
            Some(StoreStatus::SessionOnly) | None => "Kept in memory for this session, newest first",
        };
        ui.label(RichText::new(words).color(p.ink_3));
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
    ui.add_space(6.0);
    let what = what_width(ui.available_width());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let head = |text: &str| RichText::new(text.to_owned()).font(theme::semibold_font(12.0)).color(p.ink_3);
        fixed(ui, WHEN, |ui| {
            ui.label(head("When"));
        });
        fixed(ui, KIND, |ui| {
            ui.label(head("Kind"));
        });
        fixed(ui, what, |ui| {
            ui.label(head("What"));
        });
        ui.label(head("By"));
        ui.label(RichText::new("(i)").color(p.ink_3)).on_hover_text(
            "The field manager that wrote the change (from managedFields), or the component that wrote the event. Not a person.",
        );
    });
    ui.separator();
    let shown: Vec<&Recorded> = history
        .rows
        .iter()
        .filter(|r| keeps(filter, r.kind))
        .collect();
    if shown.is_empty() {
        ui.label(RichText::new("Nothing matches this filter.").color(p.ink_3));
    }
    for (i, r) in shown.iter().enumerate() {
        row(ui, theme, zone, i, r);
    }
    if filter != Filter::Warnings {
        let avail = ui.available_width();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            fixed(ui, WHEN, |ui| {
                ui.label(RichText::new(format_hms(history.started, zone)).color(p.ink_3));
            });
            fixed(ui, KIND, |ui| {
                pill(ui, &p, PillTone::Idle, "Started");
            });
            fixed(ui, what_width(avail) + BY, |ui| {
                ui.label(
                    RichText::new(
                        "Recording started: KubeCortex AI opened this context. Spec and status changes before this are not known.",
                    )
                    .color(p.ink_3),
                );
            });
        });
    }
}
