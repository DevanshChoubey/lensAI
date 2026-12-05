//! The New forward dialog (`FORMS.forward` and `openForm` in `design/mock/index.html`). It is a
//! form, not a confirmation: a port forward changes nothing in the cluster, so Start forward
//! starts it. Layout and colours follow `.dialog`, `.target`, `.typename` and `.grid.g2`.

use super::form::{Form, Taken, TargetKind};
use crate::shell::ContextView;
use crate::theme::{self, Theme};
use crate::tick::tick;
use egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, FontId, Frame, Id, Layout, Margin,
    Modal, RichText, Sense, Stroke, TextEdit, Ui, vec2,
};

/// The dialog's width in points (`.dialog{width:540px}`).
const WIDTH: f32 = 540.0;
/// Space kept either side on a narrow window.
const GUTTER: f32 = 32.0;
/// How far from the top the dialog sits (`padding-top:12vh`).
const TOP_FRACTION: f32 = 0.12;

/// The dialog's width and its distance from the top of a window of this size.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn placement(screen: egui::Rect) -> (f32, f32) {
    (
        WIDTH.min(screen.width() - GUTTER).max(0.0),
        screen.height() * TOP_FRACTION,
    )
}

/// What the user did this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pressed {
    /// Cancel, Esc or a click outside.
    Cancel,
    /// Start forward, or Enter in a field.
    Start,
}

/// Draws the modal over `form`. `context` is the context the form is bound to, for its swatch.
pub(super) fn show(
    ctx: &Context,
    theme: &Theme,
    form: &mut Form,
    context: Option<&ContextView>,
    taken: &[Taken],
) -> Option<Pressed> {
    let p = theme.palette;
    let id = Id::new("forward-dialog");
    let screen = ctx.content_rect();
    let (width, top) = placement(screen);
    let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, top));
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .shadow(theme.shadows.modal);
    let response = Modal::new(id)
        .area(area)
        .frame(frame)
        // `.scrim{background:rgba(10,14,18,.42)}`: 0.42 of 255 is 107.
        .backdrop_color(Color32::from_rgba_unmultiplied(10, 14, 18, 107))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            header(ui, theme);
            let mut pressed = body(ui, theme, form, context, taken);
            if let Some(press) = footer(ui, theme) {
                pressed = Some(press);
            }
            pressed
        });
    if response.should_close() {
        return Some(Pressed::Cancel);
    }
    response.inner
}

/// `.dialog-h`: the title and the line under it.
fn header(ui: &mut Ui, theme: &Theme) {
    let p = theme.palette;
    Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 18,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.label(
                RichText::new("New port forward")
                    .font(theme::semibold_font(16.0))
                    .color(p.ink),
            );
            ui.label(
                RichText::new("Listens on 127.0.0.1 only. It stops when the app quits.")
                    .size(12.0)
                    .color(p.ink_3),
            );
        });
}

/// `.dialog-b`: the context, the target and the ports.
fn body(
    ui: &mut Ui,
    theme: &Theme,
    form: &mut Form,
    context: Option<&ContextView>,
    taken: &[Taken],
) -> Option<Pressed> {
    let mut pressed = None;
    Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 0,
            bottom: 14,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
            context_box(ui, theme, form, context);
            kind_toggle(ui, theme, form);
            let before = (form.namespace.clone(), form.name.clone());
            let mut enter = false;
            let show_errors = form.attempted;
            enter |= text_field(
                ui,
                theme,
                &Field {
                    label: "Namespace",
                    id: "forward-namespace",
                    hint: "checkout",
                    problem: form.namespace_problem().filter(|_| show_errors),
                },
                &mut form.namespace,
            );
            let name_focus = !form.focused;
            enter |= name_field(ui, theme, form, show_errors, name_focus);
            form.focused = true;
            let ports = ports_row(ui, theme, form, taken, show_errors);
            enter |= ports;
            if before != (form.namespace.clone(), form.name.clone()) {
                form.refused = None;
            }
            hints(ui, theme, form);
            if enter {
                pressed = Some(Pressed::Start);
            }
        });
    pressed
}

fn name_field(ui: &mut Ui, theme: &Theme, form: &mut Form, show_errors: bool, focus: bool) -> bool {
    let label = match form.kind {
        TargetKind::Service => "Service name",
        TargetKind::Pod => "Pod name",
    };
    let problem = form.name_problem().filter(|_| show_errors);
    let hint = match form.kind {
        TargetKind::Service => "checkout-api",
        TargetKind::Pod => "fraud-score-0",
    };
    let id = Id::new("forward-name");
    if focus {
        ui.memory_mut(|m| m.request_focus(id));
    }
    text_field(
        ui,
        theme,
        &Field {
            label,
            id: "forward-name",
            hint,
            problem,
        },
        &mut form.name,
    )
}

/// The two port fields side by side (`.grid.g2`). True when Enter was pressed in one.
fn ports_row(ui: &mut Ui, theme: &Theme, form: &mut Form, taken: &[Taken], errors: bool) -> bool {
    let remote_problem = form.remote_problem().filter(|_| errors);
    let local_problem = form.local_problem(taken);
    let mut enter = false;
    ui.spacing_mut().item_spacing.x = 12.0;
    ui.columns(2, |cols| {
        let [left, right] = cols else {
            return;
        };
        enter |= text_field(
            left,
            theme,
            &Field {
                label: "Remote port",
                id: "forward-remote",
                hint: "80",
                problem: remote_problem,
            },
            &mut form.remote,
        );
        enter |= text_field(
            right,
            theme,
            &Field {
                label: "Local port",
                id: "forward-local",
                hint: "any free port",
                problem: local_problem,
            },
            &mut form.local,
        );
    });
    form.sanitize();
    enter
}

/// The notes under the fields: where it listens, the refusal if the engine gave one, and the
/// open-in-browser choice.
fn hints(ui: &mut Ui, theme: &Theme, form: &mut Form) {
    let p = theme.palette;
    ui.label(
        RichText::new(
            "Leave the local port empty to let the system pick one. A port that is taken shows \
             as Failed in the list.",
        )
        .size(12.0)
        .color(p.ink_3),
    );
    if let Some(message) = &form.refused {
        ui.label(RichText::new(message).size(12.0).color(p.bad));
    }
    let words = "Open in browser once it is active";
    if tick(ui, &p, form.open_in_browser, words) {
        form.open_in_browser = !form.open_in_browser;
    }
}

/// `.target`: a labelled box naming the context the forward is made in.
fn context_box(ui: &mut Ui, theme: &Theme, form: &Form, context: Option<&ContextView>) {
    let p = theme.palette;
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(RichText::new("Context").color(p.ink_3));
                if let Some(view) = context {
                    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().rect_filled(rect, 2.0, view.color);
                    ui.label(RichText::new(&view.name).color(p.ink));
                } else {
                    ui.label(RichText::new(&form.context.0).color(p.ink));
                }
            });
        });
}

/// Service or Pod, as the mock's segmented control (`.seg`).
fn kind_toggle(ui: &mut Ui, theme: &Theme, form: &mut Form) {
    let p = theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new("Forward to").color(p.ink_2));
        for kind in [TargetKind::Service, TargetKind::Pod] {
            let on = form.kind == kind;
            let button = Button::new(RichText::new(kind.word()).color(if on {
                p.accent_ink
            } else {
                p.ink
            }))
            .fill(if on { p.accent } else { p.sheet })
            .stroke(Stroke::new(1.0, if on { p.accent } else { p.line_2 }))
            .corner_radius(CornerRadius::same(theme.radii.m))
            .min_size(vec2(0.0, 26.0));
            let response = ui.add(button);
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Button,
                    true,
                    on,
                    format!("Forward to a {}", kind.word().to_lowercase()),
                )
            });
            if response.clicked() {
                form.kind = kind;
            }
        }
    });
}

/// One labelled text field.
struct Field<'a> {
    label: &'a str,
    id: &'a str,
    hint: &'a str,
    problem: Option<String>,
}

/// `.typename`: a labelled, bordered field; the border is the accent while it has focus and the
/// failing colour while it has a problem. True when Enter was pressed in it.
fn text_field(ui: &mut Ui, theme: &Theme, field: &Field<'_>, text: &mut String) -> bool {
    let p = theme.palette;
    let id = Id::new(field.id);
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.label(RichText::new(field.label).color(p.ink));
    let border = if field.problem.is_some() {
        p.bad
    } else if ui.memory(|m| m.has_focus(id)) {
        p.accent
    } else {
        p.line_2
    };
    let response = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.add(
                TextEdit::singleline(text)
                    .id(id)
                    .hint_text(field.hint)
                    .font(FontId::monospace(12.0))
                    .frame(Frame::NONE)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, field.label));
    if let Some(problem) = &field.problem {
        ui.add(egui::Label::new(RichText::new(problem).size(12.0).color(p.bad)).wrap());
    }
    response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// `.dialog-f`: Cancel (Esc) and Start forward.
fn footer(ui: &mut Ui, theme: &Theme) -> Option<Pressed> {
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
                let start = Button::new(RichText::new("Start forward").color(p.accent_ink))
                    .fill(p.accent)
                    .stroke(Stroke::new(1.0, p.accent))
                    .corner_radius(CornerRadius::same(theme.radii.m))
                    .min_size(vec2(0.0, theme.spacing.control_height));
                if ui.add(start).clicked() {
                    pressed = Some(Pressed::Start);
                }
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    "Cancel",
                    0.0,
                    egui::text::TextFormat::simple(FontId::proportional(13.0), p.ink),
                );
                job.append(
                    " Esc",
                    4.0,
                    egui::text::TextFormat::simple(FontId::proportional(11.0), p.ink_3),
                );
                let cancel = Button::new(job)
                    .fill(p.sheet)
                    .stroke(Stroke::new(1.0, p.line_2))
                    .corner_radius(CornerRadius::same(theme.radii.m))
                    .min_size(vec2(0.0, theme.spacing.control_height));
                if ui.add(cancel).clicked() {
                    pressed = Some(Pressed::Cancel);
                }
            });
        })
        .response
        .rect;
    // `.dialog-f{border-top:1px solid var(--line)}`.
    ui.painter()
        .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
    pressed
}
