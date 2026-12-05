//! The proposal card (`.proposal` in `design/mock/index.html`). It proposes and nothing more:
//! "Review and confirm" asks the engine to prepare the same plan a click would (rule A10), and
//! only the dialog that opens can confirm. The card never runs, confirms or types a name.

use super::rich::{button, muted, primary, sentence};
use super::state::Review;
use super::words::kind_label;
use super::{Ctx, PanelEvent};
use crate::shell::format_hms;
use egui::epaint::{Color32, Mesh, Shape};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui, pos2};
use kubecortex_core::{Proposal, ProposalKind};

/// What the card needs besides the proposal.
pub(super) struct Card<'a> {
    pub(super) proposal: &'a Proposal,
    pub(super) review: Option<&'a Review>,
    pub(super) dismissed: bool,
    /// Whether the proposal's context is the open one.
    pub(super) here: bool,
}

/// Draws the card, or the line that replaces a dismissed one.
pub(super) fn show(ui: &mut Ui, cx: &Ctx<'_>, card: &Card<'_>, events: &mut Vec<PanelEvent>) {
    if card.dismissed {
        muted(ui, cx.theme, "Proposal dismissed. Nothing ran.");
        return;
    }
    let p = &cx.theme.palette;
    let backdrop = ui.painter().add(Shape::Noop);
    let inner = Frame::new()
        .stroke(Stroke::new(1.0, p.accent_line))
        .corner_radius(CornerRadius::same(cx.theme.radii.l))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            body(ui, cx, card, events);
        });
    ui.painter().set(
        backdrop,
        gradient(
            inner.response.rect,
            p.accent_soft,
            p.sheet,
            cx.theme.radii.l,
        ),
    );
}

/// The card's fill: the accent wash at the top fading to the sheet at 70% of the height
/// (`linear-gradient(var(--accent-soft),var(--sheet) 70%)`).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn gradient(rect: egui::Rect, top: Color32, bottom: Color32, radius: u8) -> Shape {
    let fade = rect.min.y + rect.height() * 0.7;
    let mut mesh = Mesh::default();
    let rows = [(rect.min.y, top), (fade, bottom), (rect.max.y, bottom)];
    for (y, color) in rows {
        mesh.colored_vertex(pos2(rect.min.x, y), color);
        mesh.colored_vertex(pos2(rect.max.x, y), color);
    }
    for i in 0..2_u32 {
        let base = i * 2;
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    // The corners are drawn square; the frame's stroke is rounded, so inset a hair.
    let _ = radius;
    Shape::mesh(mesh)
}

fn body(ui: &mut Ui, cx: &Ctx<'_>, card: &Card<'_>, events: &mut Vec<PanelEvent>) {
    let p = &cx.theme.palette;
    let proposal = card.proposal;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(
            RichText::new(" proposal ")
                .size(11.0)
                .color(p.accent)
                .background_color(p.accent_soft),
        );
        ui.label(super::rich::strong(cx.theme, &proposal.title));
    });
    muted(ui, cx.theme, &sentence_of(proposal, cx));
    if !proposal.why.is_empty() {
        ui.label(
            RichText::new(format!("The model's words: {}", proposal.why))
                .size(12.0)
                .color(p.ink_2),
        );
    }
    if let Some(Review::Told { title, text }) = card.review {
        super::notice::notice(
            ui,
            cx.theme,
            super::notice::NoticeTone::Warn,
            title,
            &sentence(text),
            |_| {},
        );
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        buttons(ui, cx, card, events);
    });
}

fn buttons(ui: &mut Ui, cx: &Ctx<'_>, card: &Card<'_>, events: &mut Vec<PanelEvent>) {
    let proposal = card.proposal;
    let pending = matches!(card.review, Some(Review::Pending(_)));
    if card.here {
        let label = if pending {
            "Reviewing..."
        } else {
            "Review and confirm"
        };
        if primary(ui, cx.theme, label, !pending).clicked() {
            events.push(PanelEvent::Review(proposal.clone()));
        }
    } else {
        let label = format!("Switch to {} to review", proposal.context.as_str());
        if primary(ui, cx.theme, &label, true).clicked() {
            events.push(PanelEvent::SwitchContext(proposal.context.clone()));
        }
    }
    if let ProposalKind::HelmRollback { release, .. } = &proposal.kind
        && button(ui, "Open Helm diff").clicked()
    {
        events.push(PanelEvent::OpenSource(
            kubecortex_core::SourceKind::HelmChanges,
            kubecortex_core::SourceTarget::Release(release.clone()),
        ));
    }
    if button(ui, "Dismiss").clicked() {
        events.push(PanelEvent::Dismiss(proposal.id));
    }
}

/// "Helm rollback in payments on staging-eu, proposed 14:08. Nothing has run. ..."
fn sentence_of(proposal: &Proposal, cx: &Ctx<'_>) -> String {
    let place = proposal
        .namespace
        .as_deref()
        .map_or_else(String::new, |ns| format!(" in {ns}"));
    let moved = match proposal.kind {
        ProposalKind::HelmRollback { .. } => "the release",
        ProposalKind::DeletePod(_)
        | ProposalKind::Scale { .. }
        | ProposalKind::Restart(_)
        | ProposalKind::Cordon(_)
        | ProposalKind::Uncordon(_)
        | ProposalKind::Drain(_) => "the object",
    };
    format!(
        "{}{place} on {}, proposed {}. Nothing has run. Review reads {moved} again, runs the dry \
         run and shows what changes. If {moved} has moved since, nothing runs.",
        kind_label(&proposal.kind),
        proposal.context.as_str(),
        format_hms(proposal.proposed_at, cx.zone),
    )
}
