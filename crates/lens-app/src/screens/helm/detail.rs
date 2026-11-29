//! The panel of the selected release (`helmDetail` in `design/mock/index.html`): the head with
//! Upgrade, Roll back and Uninstall, the notices that say why they are off, and the tabs.
//!
//! The panel draws what the engine answered. Why a button is off is `HelmBlock::reason`; the
//! revision Roll back goes to is `ReleaseDetail::previous_revision`; a history row's refusal is
//! `ReleaseDetail::rollback_refusal` (rule C5). A read that has not answered, or answers for
//! another revision than the list shows, is drawn as "reading", never as if it were current.

use super::notices::{Kind, notice};
use super::tabs;
use super::{HelmDetailFeed, HelmRequest, Tab, UPGRADE_HOVER};
use crate::app::HelmValuesView;
use crate::screens::Request;
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{
    Align, Button, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, WidgetInfo,
    WidgetType, vec2,
};
use egui_phosphor::regular::{ARROW_U_UP_LEFT, CLOUD_ARROW_DOWN, TRASH};
use lens_core::{
    HelmBlock, HelmButton, QueryError, QueryResult, ReleaseDetail, ReleaseRef, ReleaseRow,
    age_since, release_secret_name,
};

/// What the panel is drawn from.
pub(super) struct Inputs<'a> {
    pub(super) row: &'a ReleaseRow,
    pub(super) release: &'a ReleaseRef,
    pub(super) feed: Option<&'a HelmDetailFeed<'a>>,
    pub(super) values: Option<HelmValuesView<'a>>,
    pub(super) narrow: bool,
}

/// What the user did in the panel besides requests.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Event {
    None,
    Close,
}

/// A read as the panel can use it.
pub(super) enum Loaded<'a, T> {
    /// Not answered yet, or answered for another revision than the list shows.
    Reading,
    /// The engine does not handle it.
    Unsupported(&'a str),
    /// It failed.
    Failed(&'a QueryError),
    /// The answer, for this release at this revision.
    Ready(&'a T),
}

/// The release's history and notes, if they answered for the revision on screen.
pub(super) fn detail_of<'a>(inputs: &Inputs<'a>) -> Loaded<'a, ReleaseDetail> {
    match inputs.feed.and_then(|f| f.detail) {
        Some(QueryResult::Value(s)) if s.value.row.revision == inputs.row.revision => {
            Loaded::Ready(&s.value)
        }
        None | Some(QueryResult::Value(_)) => Loaded::Reading,
        Some(QueryResult::Unsupported { reason }) => Loaded::Unsupported(reason),
        Some(QueryResult::Error(e)) => Loaded::Failed(e),
    }
}

/// Why `button` is off, in the engine's words; `None` when it is on. Until the block read
/// answers it is off (rule A1: nothing is assumed to be allowed).
pub(super) fn gate(inputs: &Inputs<'_>, button: HelmButton) -> Option<String> {
    match inputs.feed.and_then(|f| f.block) {
        None => Some("Checking whether Helm can run here...".to_owned()),
        Some(None) => None,
        Some(Some(block)) => block.disables(button).then(|| block.reason()),
    }
}

/// Draws the panel.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    inputs: &Inputs<'_>,
    tab: &mut Tab,
    out: &mut Vec<Request>,
) -> Event {
    let mut event = Event::None;
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    head(ui, ctx, inputs, &mut event, out);
    notices(ui, ctx, inputs, out);
    tabs::bar(ui, &ctx.theme, inputs, tab);
    tabs::body(ui, ctx, inputs, *tab, out);
    event
}

fn head(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    inputs: &Inputs<'_>,
    event: &mut Event,
    out: &mut Vec<Request>,
) {
    let p = ctx.theme.palette;
    Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(10), p.accent_soft);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    theme::icons::PACKAGE,
                    egui::FontId::proportional(19.0),
                    p.accent,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(RichText::new("Release in").size(12.0).color(p.ink_3));
                        ui.label(
                            RichText::new(&inputs.row.namespace)
                                .font(theme::semibold_font(12.0))
                                .color(p.ink_2),
                        );
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new(&inputs.row.name)
                                .font(theme::semibold_font(15.0))
                                .color(p.ink),
                        )
                        .wrap(),
                    );
                });
                if inputs.narrow {
                    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                        let close = ui.add(
                            Button::new(RichText::new(theme::icons::X).size(15.0).color(p.ink_2))
                                .frame(false),
                        );
                        close.widget_info(|| {
                            WidgetInfo::labeled(WidgetType::Button, true, "Close details")
                        });
                        if close.on_hover_text("Back to the list").clicked() {
                            *event = Event::Close;
                        }
                    });
                }
            });
            ui.add_space(12.0);
            actions(ui, &ctx.theme, inputs, out);
        });
}

/// A button in the panel's head. `danger` is `.btn.danger`.
fn action(ui: &mut Ui, theme: &Theme, text: String, danger: bool, off: Option<&str>) -> bool {
    let p = theme.palette;
    let ink = if danger { p.bad } else { p.ink };
    let edge = if danger {
        p.bad.gamma_multiply(0.45)
    } else {
        p.line_2
    };
    let button = Button::new(RichText::new(text).color(ink))
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(CornerRadius::same(theme.radii.m));
    let response = ui.add_enabled(off.is_none(), button);
    match off {
        Some(reason) => {
            response.on_disabled_hover_text(reason);
            false
        }
        None => response.clicked(),
    }
}

fn actions(ui: &mut Ui, theme: &Theme, inputs: &Inputs<'_>, out: &mut Vec<Request>) {
    let detail = detail_of(inputs);
    let previous = match &detail {
        Loaded::Ready(d) => d.previous_revision(),
        Loaded::Reading | Loaded::Unsupported(_) | Loaded::Failed(_) => None,
    };
    let (label, own_reason) = match (&detail, previous) {
        (Loaded::Ready(_), Some(n)) => (format!("{ARROW_U_UP_LEFT} Roll back to {n}"), None),
        (Loaded::Ready(_), None) => (
            format!("{ARROW_U_UP_LEFT} No earlier revision"),
            Some(HelmBlock::NoEarlierRevision.reason()),
        ),
        (Loaded::Reading | Loaded::Unsupported(_) | Loaded::Failed(_), _) => (
            format!("{ARROW_U_UP_LEFT} Roll back"),
            Some(
                "The release's history has not been read, so there is no revision to go to."
                    .to_owned(),
            ),
        ),
    };
    let rollback_off = gate(inputs, HelmButton::Rollback).or(own_reason);
    let uninstall_off = gate(inputs, HelmButton::Uninstall);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        action(
            ui,
            theme,
            format!("{CLOUD_ARROW_DOWN} Upgrade"),
            false,
            Some(UPGRADE_HOVER),
        );
        if action(ui, theme, label, true, rollback_off.as_deref())
            && let Some(to) = previous
        {
            out.push(Request::Helm(HelmRequest::Rollback {
                release: inputs.release.clone(),
                to,
            }));
        }
        if action(
            ui,
            theme,
            format!("{TRASH} Uninstall"),
            true,
            uninstall_off.as_deref(),
        ) {
            out.push(Request::Helm(HelmRequest::Uninstall {
                release: inputs.release.clone(),
            }));
        }
    });
}

/// The notices under the head: pending, no `helm`, unreadable revisions.
fn notices(ui: &mut Ui, ctx: &ContentCtx<'_>, inputs: &Inputs<'_>, out: &mut Vec<Request>) {
    let theme = &ctx.theme;
    let block = inputs.feed.and_then(|f| f.block).and_then(Option::as_ref);
    let row = inputs.row;
    let pad = Margin {
        left: 16,
        right: 16,
        top: 0,
        bottom: 0,
    };
    match block {
        Some(block @ HelmBlock::Pending(status)) => {
            let title = match row.updated {
                Some(at) => format!(
                    "{} is {}, revision {}, for {}",
                    row.name,
                    status.label(),
                    row.revision,
                    age_since(at, ctx.view.now)
                ),
                None => format!(
                    "{} is {}, revision {}",
                    row.name,
                    status.label(),
                    row.revision
                ),
            };
            let secret = release_secret_name(&row.name, row.revision);
            Frame::new().inner_margin(pad).show(ui, |ui| {
                notice(ui, theme, Kind::Warn, &title, &block.reason(), |ui| {
                    ui.label(
                        RichText::new(format!("Revision Secret: {secret}"))
                            .font(egui::FontId::monospace(12.0))
                            .color(theme.palette.ink_2),
                    );
                });
            });
        }
        Some(block @ HelmBlock::NoHelm { .. }) => {
            Frame::new().inner_margin(pad).show(ui, |ui| {
                notice(
                    ui,
                    theme,
                    Kind::Warn,
                    "Helm is not installed or not on PATH",
                    &block.reason(),
                    |ui| {
                        ui.horizontal(|ui| {
                            if ui.add(Button::new("Check again")).clicked() {
                                out.push(Request::Helm(HelmRequest::CheckAgain));
                            }
                            ui.add_enabled(false, Button::new("Toolbox"))
                                .on_disabled_hover_text("The Toolbox is built in a later wave.");
                        });
                    },
                );
            });
        }
        Some(HelmBlock::NoEarlierRevision) | None => {}
    }
    if let Loaded::Ready(d) = detail_of(inputs) {
        unreadable_history(ui, theme, d, pad);
    }
}

/// The notice for revisions of the history that did not decode.
fn unreadable_history(ui: &mut Ui, theme: &Theme, d: &ReleaseDetail, pad: Margin) {
    let bad: Vec<String> = d
        .history
        .iter()
        .filter(|e| !e.readable)
        .map(|e| e.revision.to_string())
        .collect();
    if bad.is_empty() {
        return;
    }
    let (them, verb) = if bad.len() == 1 {
        ("Revision", "it is")
    } else {
        ("Revisions", "they are")
    };
    let title = format!(
        "{} of {} stored revisions could not be read",
        bad.len(),
        d.history.len()
    );
    let text = format!(
        "{them} {} did not decode, so {verb} marked in History and cannot be rolled back to. The \
         other revisions are shown as stored.",
        bad.join(", ")
    );
    Frame::new().inner_margin(pad).show(ui, |ui| {
        notice(ui, theme, Kind::Warn, &title, &text, |_| {});
    });
}
