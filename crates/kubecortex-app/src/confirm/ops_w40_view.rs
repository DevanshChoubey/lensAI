//! Wave 40 drawing for the operator dialog: the Set image form, the table and rollout of a
//! workload action, and the pull request draft of a production change (`w40Confirm`,
//! `w40Form` and `openProdPr40` in `design/mock/index.html`). Draws what the Api gave (C5).

use super::ops::{OpsDialog, Stage};
use super::ops_view::field;
use super::view::{Press, Reaction, Tone, notice};
use crate::theme::Theme;
use egui::{CornerRadius, Frame, Id, Margin, RichText, Stroke, Ui, vec2};
use kubecortex_api::{DeliverySource, GitSource, ProductionDraft, SourceCandidate};
use kubecortex_core::{McpChange, WorkloadView};

/// The Set image field of container `i` (tests find it by this).
pub(crate) fn image_id(i: usize) -> Id {
    Id::new(("ops-dialog-image", i))
}

/// The form: the current image of each container and a field for the new one, started from the
/// current image (the mock's `w40Form`).
fn images_form(ui: &mut Ui, d: &mut OpsDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    let first = !d.focused;
    let Stage::Images(form) = &mut d.stage else {
        return;
    };
    let mut focus = false;
    let mut submitted = false;
    for (i, f) in form.fields.iter_mut().enumerate() {
        ui.label(RichText::new(&f.container).strong().color(p.ink));
        ui.label(
            RichText::new(format!("now {}", f.current))
                .font(egui::FontId::monospace(12.0))
                .color(p.ink_3),
        );
        let response = field(ui, theme, image_id(i), &mut f.text);
        if first && i == 0 {
            response.request_focus();
            focus = true;
        }
        submitted |= response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    }
    ui.label(
        RichText::new(
            "Change the image of one or more containers. Next shows the confirmation with the \
             server's dry run and the rollout the change starts. A container left as it is stays \
             as it is.",
        )
        .color(p.ink_3),
    );
    if submitted && !form.changes().is_empty() {
        reaction.press(Press::Next);
    }
    if focus {
        d.focused = true;
    }
}

/// Whether Next on the form has something to prepare.
pub(super) fn form_ready(d: &OpsDialog) -> bool {
    matches!(&d.stage, Stage::Images(form) if !form.changes().is_empty())
}

/// Draws the Wave 40 stages that replace the plan body: the Set image form and the pull request
/// draft. Says whether it drew one.
pub(super) fn stage_body(
    ui: &mut Ui,
    d: &mut OpsDialog,
    theme: &Theme,
    reaction: &mut Reaction,
) -> bool {
    match &d.stage {
        Stage::Images(_) => images_form(ui, d, theme, reaction),
        Stage::Drafted(change, draft) => draft_block(ui, theme, change, draft),
        Stage::Pin { .. }
        | Stage::Preparing(_)
        | Stage::Drafting(..)
        | Stage::Ready
        | Stage::Unavailable(_)
        | Stage::Confirming(_)
        | Stage::Stopped(_)
        | Stage::Unknown => return false,
    }
    true
}

/// What a workload action shows below its effect: rows, image table, rollout, notes.
pub(super) fn view_block(ui: &mut Ui, theme: &Theme, view: Option<&WorkloadView>) {
    let Some(view) = view else {
        return;
    };
    let p = theme.palette;
    if !view.rows.is_empty() {
        let rows = view
            .rows
            .iter()
            .map(|(label, value)| vec![cell(label, false, p.ink_2), cell(value, true, p.ink)])
            .collect();
        table(ui, theme, &[0.18, 0.82], None, rows);
    }
    if !view.images.is_empty() {
        let rows = view
            .images
            .iter()
            .map(|r| {
                let new = r.new.as_deref();
                vec![
                    cell(&r.container, false, p.ink),
                    cell(&short_image(&r.current, new), true, p.ink),
                    match new {
                        Some(to) => cell(&short_image(to, Some(&r.current)), true, p.ink),
                        None => cell("unchanged", false, p.ink_3),
                    },
                ]
            })
            .collect();
        let head = ["Container", "Current image", "New image"];
        table(ui, theme, &[0.2, 0.4, 0.4], Some(&head), rows);
    }
    if let Some(text) = &view.rollout {
        let lines = ["The rollout it starts".to_owned(), text.clone()];
        notice(ui, theme, Tone::Info, &lines);
    }
    if let Some(text) = &view.muted {
        ui.label(RichText::new(text).size(12.0).color(p.ink_3));
    }
    for note in &view.notes {
        notice(ui, theme, Tone::Info, std::slice::from_ref(note));
    }
}

/// An image as the table shows it: the registry host is left out only when the other image of
/// the row has the same one, so a change of registry is always written out in full.
fn short_image(image: &str, other: Option<&str>) -> String {
    let Some((host, rest)) = image.split_once('/') else {
        return image.to_owned();
    };
    let is_host = host.contains('.') || host.contains(':');
    let same = other.is_some_and(|o| o.split_once('/').is_some_and(|(h, _)| h == host));
    if is_host && same {
        rest.to_owned()
    } else {
        image.to_owned()
    }
}

fn cell(text: &str, mono: bool, color: egui::Color32) -> RichText {
    let text = RichText::new(text).color(color);
    if mono {
        text.font(egui::FontId::monospace(12.0))
    } else {
        text
    }
}

/// A bordered table whose columns take `shares` of the width and wrap long text.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn table(
    ui: &mut Ui,
    theme: &Theme,
    shares: &[f32],
    head: Option<&[&str]>,
    rows: Vec<Vec<RichText>>,
) {
    let p = theme.palette;
    Frame::new()
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
            let gap = 12.0;
            // Layout only: the share of the width each column gets, after the gaps between them.
            let gaps: f32 = shares.iter().skip(1).map(|_| gap).sum();
            let width = ui.available_width() - gaps;
            let head = head.map(|h| {
                h.iter()
                    .map(|t| RichText::new(*t).size(12.0).color(p.ink_3))
                    .collect::<Vec<_>>()
            });
            for row in head.into_iter().chain(rows) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (text, share) in row.into_iter().zip(shares) {
                        ui.allocate_ui(vec2(width * share, 0.0), |ui| {
                            ui.set_width(width * share);
                            ui.add(egui::Label::new(text).wrap());
                        });
                    }
                });
            }
        });
}

/// The pull request draft, or why there is none (rule A11, the mock's `openProdPr40`). Nothing
/// is applied and nothing is created: the lines say what the draft holds and where it would go.
fn draft_block(ui: &mut Ui, theme: &Theme, change: &McpChange, draft: &ProductionDraft) {
    let p = theme.palette;
    match draft {
        ProductionDraft::PullRequest { draft, source } => {
            let mut lines = vec![format!("Title: {}", change.title())];
            lines.extend(change_lines(change));
            notice(ui, theme, Tone::Info, &lines);
            let (line, more) = source_lines(source);
            let mut where_to = vec![line];
            where_to.extend(more);
            notice(ui, theme, Tone::Info, &where_to);
            ui.label(
                RichText::new(format!(
                    "Nothing is applied to {}. The change is prepared for Git; the delivery tool \
                     applies it once the pull request is merged.",
                    draft.target
                ))
                .size(12.0)
                .color(p.ink_3),
            );
        }
        ProductionDraft::Unsupported { reason } => {
            notice(ui, theme, Tone::Bad, std::slice::from_ref(reason));
        }
    }
}

/// What the draft changes, one line per field.
fn change_lines(change: &McpChange) -> Vec<String> {
    match change {
        McpChange::SuspendCronJob { suspend, .. } => {
            vec![format!("Change: spec.suspend {} to {suspend}", !suspend)]
        }
        McpChange::SetImage { changes, .. } => changes
            .iter()
            .map(|c| {
                format!(
                    "Change: image of {} from {} to {}",
                    c.container, c.from, c.to
                )
            })
            .collect(),
        McpChange::Cluster { .. }
        | McpChange::Helm { .. }
        | McpChange::EditYaml { .. }
        | McpChange::ArgoRefresh { .. }
        | McpChange::ArgoSync { .. }
        | McpChange::FluxReconcile { .. }
        | McpChange::FluxSuspend { .. }
        | McpChange::FluxResume { .. }
        | McpChange::Rollout { .. } => Vec::new(),
    }
}

fn source_lines(source: &GitSource) -> (String, Vec<String>) {
    match source {
        GitSource::Delivery(d) => (
            format!("Goes to Git through {}.", delivery_name(d)),
            Vec::new(),
        ),
        GitSource::Linked { repo, path, .. } => (
            format!(
                "Goes to {}, file {path}, against {}.",
                repo.url, repo.branch
            ),
            Vec::new(),
        ),
        GitSource::Pick { candidates } => (
            "Several places could take this change; KubeCortex AI does not choose one:".to_owned(),
            candidates.iter().map(candidate_line).collect(),
        ),
        GitSource::NoSource { .. } => ("No Git source is known.".to_owned(), Vec::new()),
    }
}

fn candidate_line(candidate: &SourceCandidate) -> String {
    match candidate {
        SourceCandidate::Delivery(d) => delivery_name(d),
        SourceCandidate::Linked { repo, path } => format!("{} file {path}", repo.url),
    }
}

fn delivery_name(d: &DeliverySource) -> String {
    match d {
        DeliverySource::ArgoApplication { name, found_by } => {
            format!("Argo CD Application {name} (found by {found_by})")
        }
        DeliverySource::Flux { name, found_by, .. } => {
            format!("Flux object {name} (found by {found_by})")
        }
    }
}
