//! The frame of the copy and debug dialogs (`W24_DLG` in `design/mock/index.html`): the header, a
//! body that scrolls when it must, and a row of buttons.

use super::fit::Fit;
use super::ops_view::field;
use super::view::{Tone, Words, header, notice, placement};
use crate::screens::settings::widgets::dropdown;
use crate::theme::Theme;
use egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, Frame, Id, Layout, Margin, Modal,
    RichText, Stroke, Ui, vec2,
};
use kubecortex_api::{Api, PodNow, Ticket, TicketPoll};
use kubecortex_core::{ObjectRef, QueryError};

/// How a button looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Plain,
    Go,
    Danger,
}

/// A button of the row; the first one is the right-most and takes Enter in a field.
pub(super) struct Do<'a, T> {
    pub(super) words: &'a str,
    pub(super) look: Look,
    pub(super) on: bool,
    pub(super) does: T,
}

/// Draws the dialog and returns what was pressed. `body` says whether Enter was pressed in one of
/// its fields. Esc and a click outside are `close`, where there is one.
pub(super) fn show<T: Copy>(
    ctx: &Context,
    theme: &Theme,
    (id, words): (&str, &Words),
    (buttons, close): (&[Do<'_, T>], Option<T>),
    body: impl FnOnce(&mut Ui) -> bool,
) -> Option<T> {
    let id = Id::new(id);
    let p = theme.palette;
    let screen = ctx.content_rect();
    let (width, top) = placement(screen);
    let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, top));
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .shadow(theme.shadows.modal);
    let shown = Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(Color32::from_rgba_unmultiplied(10, 14, 18, 107))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let fit = Fit::begin(ui, id, screen.height(), top);
            header(ui, theme, words);
            let margin = Margin {
                left: 20,
                right: 20,
                top: 0,
                bottom: 14,
            };
            let enter = fit.body(ui, |ui| {
                Frame::new()
                    .inner_margin(margin)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
                        body(ui)
                    })
                    .inner
            });
            let pressed = fit.footer(ui, |ui| footer(ui, theme, buttons));
            let first = buttons.first().filter(|b| enter && b.on);
            pressed.or_else(|| first.map(|b| b.does))
        });
    let closed = shown.should_close();
    shown.inner.or_else(|| close.filter(|_| closed))
}

fn footer<T: Copy>(ui: &mut Ui, theme: &Theme, buttons: &[Do<'_, T>]) -> Option<T> {
    let p = theme.palette;
    let radius = theme.radii.xl;
    let mut pressed = None;
    let rect = Frame::new()
        .fill(p.sheet_2)
        .corner_radius(CornerRadius {
            nw: 0,
            ne: 0,
            sw: radius,
            se: radius,
        })
        .inner_margin(Margin::symmetric(20, 12))
        .show(ui, |ui| {
            let size = vec2(ui.available_width(), theme.spacing.control_height);
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for b in buttons {
                    let (fill, ink, line) = match b.look {
                        Look::Plain => (p.sheet, p.ink, p.line_2),
                        Look::Go => (p.accent, p.accent_ink, p.accent),
                        Look::Danger => (p.bad, p.on_bad, p.bad),
                    };
                    let button = Button::new(RichText::new(b.words).color(ink))
                        .fill(fill)
                        .stroke(Stroke::new(1.0, line))
                        .corner_radius(CornerRadius::same(theme.radii.m))
                        .min_size(vec2(0.0, theme.spacing.control_height));
                    if ui.add_enabled(b.on, button).clicked() {
                        pressed = Some(b.does);
                    }
                }
            });
        })
        .response
        .rect;
    ui.painter()
        .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
    pressed
}

/// A labelled text field. `true` when Enter was pressed in it.
pub(super) fn text(ui: &mut Ui, theme: &Theme, label: &str, value: &mut String) -> bool {
    let name = ui.label(RichText::new(label).color(theme.palette.ink_2));
    let response = field(ui, theme, Id::new(("form-field", label)), value).labelled_by(name.id);
    response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// A muted line under the fields.
pub(super) fn hint(ui: &mut Ui, theme: &Theme, words: &str) {
    let text = RichText::new(words).size(12.0).color(theme.palette.ink_3);
    ui.add(egui::Label::new(text).wrap());
}

/// The containers of a pod, and the one chosen.
pub(super) struct Containers {
    read: Option<Ticket<Result<PodNow, QueryError>>>,
    names: Vec<(String, bool)>,
    pub(super) chosen: Option<String>,
    problem: Option<String>,
}

impl Containers {
    /// Reads them, and chooses the first that runs.
    pub(super) fn read(api: &Api, pod: &ObjectRef) -> Self {
        Self {
            read: Some(api.pod_now(pod)),
            names: Vec::new(),
            chosen: None,
            problem: None,
        }
    }

    pub(super) fn poll(&mut self) {
        let Some(ticket) = &mut self.read else {
            return;
        };
        match ticket.poll() {
            TicketPoll::Pending => return,
            TicketPoll::Ready(Ok(pod)) => {
                let all = pod.containers;
                self.names = all.into_iter().map(|c| (c.name, c.running)).collect();
                self.chosen = self.names.iter().find(|c| c.1).map(|c| c.0.clone());
                if self.chosen.is_none() {
                    self.problem = Some("No container of this pod is running.".to_owned());
                }
            }
            TicketPoll::Ready(Err(error)) => self.problem = Some(error.message),
            TicketPoll::Lost => self.problem = Some("The read of the pod was lost.".to_owned()),
        }
        self.read = None;
    }

    /// Draws the choice; `none` offers no container as well.
    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme, (label, none): (&str, Option<&str>)) {
        let p = theme.palette;
        if let Some(problem) = &self.problem {
            notice(ui, theme, Tone::Bad, std::slice::from_ref(problem));
            return;
        }
        ui.label(RichText::new(label).color(p.ink_2));
        if self.names.is_empty() {
            ui.label(RichText::new("Reading the pod...").color(p.ink_3));
            return;
        }
        let words: Vec<String> = self.names.iter().map(container_words).collect();
        let mut options: Vec<&str> = words.iter().map(String::as_str).collect();
        options.extend(none);
        let chosen = self.chosen.as_deref();
        let at = self.names.iter().position(|c| Some(c.0.as_str()) == chosen);
        let current = at.unwrap_or(self.names.len());
        if let Some(picked) = dropdown(ui, theme, label, current, &options) {
            self.chosen = self.names.get(picked).map(|c| c.0.clone());
        }
    }
}

fn container_words((name, running): &(String, bool)) -> String {
    if *running {
        name.clone()
    } else {
        format!("{name} (not running)")
    }
}
