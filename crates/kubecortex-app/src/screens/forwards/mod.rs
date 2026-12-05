//! The Port forwards screen (`SCREENS.forwards` in `design/mock/index.html`): every forward the
//! engine holds, across clusters, with its state; Open, Copy URL and Stop per row; the New
//! forward dialog; and the line that says where they listen.
//!
//! - Every word, tone and address is the engine's (rule C5): the state label and tone come from
//!   `ForwardState`, the address and URL from `ForwardSummary`. The screen picks nothing.
//! - A forward changes nothing in the cluster, so the dialog is a form and Start forward starts
//!   it, with no confirmation. Stop and Remove act at once for the same reason.
//! - Nothing here blocks (rule D1): `start_forward` returns a handle in the `Starting` state and
//!   the row follows it each frame; "Open in browser" waits for the row to turn Active.
//! - The dialog belongs to the context it was opened in; another context closes it (rule A5).
//! - Keys: the dialog is a modal, so the screens' keys wait for it ([`State::modal_open`]); Esc
//!   closes it.

mod dialog;
mod form;
mod list;
mod words;

#[cfg(test)]
mod tests;

use super::Feeds;
use crate::shell::ContentCtx;
use crate::theme::Theme;
use egui::{Align, Button, CornerRadius, Layout, RichText, Stroke, Ui, vec2};
use form::Form;
use kubecortex_core::{ForwardId, ForwardState, NamespaceScope};

/// How long the Copy URL button says "Copied".
const COPIED_FOR: f64 = 2.0;

/// What the screen remembers between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    /// The New forward dialog, when it is open.
    dialog: Option<Form>,
    /// The forward whose URL was copied last, and the egui time it was copied at.
    copied: Option<(ForwardId, f64)>,
    /// Forwards started with "Open in browser", waiting to become Active.
    open_when_active: Vec<ForwardId>,
}

impl State {
    /// Opens the New forward dialog filled in for `target`: the Forward buttons of the pod and
    /// Service details. Nothing is started; the user still types the ports and presses Start.
    /// `false` when `target` is a kind that cannot be forwarded to.
    pub(crate) fn open_for(&mut self, target: &kubecortex_core::ObjectRef) -> bool {
        let Some(form) = Form::for_target(target) else {
            return false;
        };
        self.dialog = Some(form);
        true
    }

    /// Whether the dialog is open: the screens' keys wait for it.
    pub(crate) fn modal_open(&self) -> bool {
        self.dialog.is_some()
    }
}

/// Draws the Port forwards body.
pub(crate) fn show(ui: &mut Ui, ctx: &ContentCtx<'_>, state: &mut State, feeds: &Feeds<'_>) {
    let p = ctx.theme.palette;
    // A dialog made in another context is closed: it names a target of that one (rule A5).
    if state
        .dialog
        .as_ref()
        .is_some_and(|form| ctx.view.current != Some(&form.context))
    {
        state.dialog = None;
    }
    top_bar(ui, ctx, state, feeds);
    ui.add_space(12.0);
    let now = ui.input(|i| i.time);
    let copied = state
        .copied
        .filter(|(_, at)| still_copied(now, *at))
        .map(|(id, _)| id);
    if feeds.forwards.is_empty() {
        empty(ui, &ctx.theme);
    } else {
        let height = table_height(
            ui.available_height(),
            feeds.forwards.len(),
            super::table::row_height(ui.ctx()),
        );
        ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
            let picked = list::show(ui, ctx, feeds.forwards, copied);
            apply(ui, state, feeds, &picked);
        });
    }
    ui.add_space(10.0);
    ui.label(
        RichText::new("Forwards listen on 127.0.0.1 only. They stop when the app quits.")
            .color(p.ink_3),
    );
    open_when_active(ui, state, feeds);
    show_dialog(ui, ctx, state, feeds);
}

/// The count of forwards on the left and New forward on the right (`header(...)` in the mock).
fn top_bar(ui: &mut Ui, ctx: &ContentCtx<'_>, state: &mut State, feeds: &Feeds<'_>) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.label(RichText::new(words::subtitle(feeds.forwards.len())).color(p.ink_3));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let Some(context) = ctx.view.current else {
                return;
            };
            let button = Button::new(RichText::new("New forward").color(p.accent_ink))
                .fill(p.accent)
                .stroke(Stroke::new(1.0, p.accent))
                .corner_radius(CornerRadius::same(ctx.theme.radii.m))
                .min_size(vec2(0.0, ctx.theme.spacing.control_height));
            if ui.add(button).clicked() && state.dialog.is_none() {
                let namespace = match ctx.view.scope {
                    NamespaceScope::One(name) => Some(name.as_str()),
                    // Several: the dialog asks which, as for all.
                    NamespaceScope::All | NamespaceScope::Several(_) => None,
                };
                state.dialog = Some(Form::new(context.clone(), namespace));
            }
        });
    });
}

/// Whether a copy made at `at` still shows as "Copied" at `now`.
#[expect(
    clippy::float_arithmetic,
    reason = "time in seconds, display only (rule A8)"
)]
fn still_copied(now: f64, at: f64) -> bool {
    now - at < COPIED_FOR
}

/// The table is as tall as its rows, so the note sits right under it (as in the mock), but never
/// taller than the room there is.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn table_height(available: f32, rows: usize, row_height: f32) -> f32 {
    let rows = f32::from(u16::try_from(rows).unwrap_or(u16::MAX));
    let wanted = super::table::HEADER_HEIGHT + rows * row_height + 2.0;
    wanted.min((available - 30.0).max(0.0))
}

/// What there is to say when nothing is forwarded.
fn empty(ui: &mut Ui, theme: &Theme) {
    let p = theme.palette;
    ui.add_space(24.0);
    ui.label(
        RichText::new("No port forwards are open.")
            .size(15.0)
            .color(p.ink),
    );
    ui.add_space(4.0);
    ui.label(
        RichText::new(
            "Choose New forward to reach a service or a pod from this computer, at an address \
             on 127.0.0.1.",
        )
        .color(p.ink_3),
    );
}

/// Carries out what was clicked in the table.
fn apply(ui: &Ui, state: &mut State, feeds: &Feeds<'_>, picked: &list::Picked) {
    if let Some(id) = picked.stop {
        feeds.api.stop_forward(id);
    }
    if let Some(id) = picked.forget {
        feeds.api.forget_forward(id);
    }
    if let Some(url) = picked.copy.and_then(|id| url_of(feeds, id)) {
        ui.ctx().copy_text(url);
        if let Some(id) = picked.copy {
            let now = ui.input(|i| i.time);
            state.copied = Some((id, now));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(COPIED_FOR));
        }
    }
    if let Some(url) = picked.open.and_then(|id| url_of(feeds, id)) {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
}

fn url_of(feeds: &Feeds<'_>, id: ForwardId) -> Option<String> {
    feeds
        .forwards
        .iter()
        .find(|forward| forward.id == id)
        .and_then(kubecortex_core::ForwardSummary::url)
}

/// Opens the address of each forward started with "Open in browser" the first time it is
/// Active; forgets one that ended before it got there.
fn open_when_active(ui: &Ui, state: &mut State, feeds: &Feeds<'_>) {
    state.open_when_active.retain(|id| {
        let Some(forward) = feeds.forwards.iter().find(|f| f.id == *id) else {
            return false;
        };
        match &forward.state {
            ForwardState::Active { .. } => {
                if let Some(url) = forward.url() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
                false
            }
            ForwardState::Starting | ForwardState::Reconnecting { .. } => true,
            ForwardState::Failed(_) | ForwardState::Stopped => false,
        }
    });
}

/// Draws the dialog when it is open and carries out its buttons.
fn show_dialog(ui: &Ui, ctx: &ContentCtx<'_>, state: &mut State, feeds: &Feeds<'_>) {
    let Some(mut form) = state.dialog.take() else {
        return;
    };
    let taken = form::taken_ports(feeds.forwards);
    let pressed = dialog::show(ui.ctx(), &ctx.theme, &mut form, ctx.context(), &taken);
    match pressed {
        Some(dialog::Pressed::Cancel) => {}
        Some(dialog::Pressed::Start) => {
            form.attempted = true;
            if let Some(request) = form.request(&taken) {
                match feeds.api.start_forward(request) {
                    Ok(forward) => {
                        if form.open_in_browser {
                            state.open_when_active.push(forward.id());
                        }
                    }
                    Err(error) => {
                        form.refused = Some(error.message);
                        state.dialog = Some(form);
                    }
                }
            } else {
                state.dialog = Some(form);
            }
        }
        None => state.dialog = Some(form),
    }
}
