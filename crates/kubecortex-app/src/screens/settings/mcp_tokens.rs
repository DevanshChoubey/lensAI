//! The MCP server pane's Access tokens (mock `mcpServerTab`, `mcpAddForm` and `openMcpRevoke`,
//! commit 6281c7e): one row per client with Copy, Rotate and Revoke, the "Add a client" form, and
//! the Revoke confirmation. The name check is the engine's (`kubecortex_api::check_mcp_client_name`),
//! the same one it runs again when it adds the client.
//!
//! Where the mock and the engine differ, the engine is drawn: KubeCortex AI keeps a client's token in
//! memory, not a hash, so the Revoke dialog says the token is deleted, not "its hash".

use super::ai::{AiAction, AiData, TokenMade};
use super::widgets::{self, Tone, muted};
use super::{SettingsScreen, SettingsView};
use crate::screens::pill::{PillTone, pill};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Theme};
use egui::{
    Align, Align2, Button, Color32, Context, CornerRadius, FontId, Frame, Grid, Id, Layout, Margin,
    Modal, RichText, Sense, Stroke, TextEdit, Ui, vec2,
};
use kubecortex_api::{McpError, check_mcp_client_name};
use kubecortex_core::{McpClientId, McpClientRow};

/// The "Add a client" form while it is open.
#[derive(Debug, Default)]
pub(super) struct AddForm {
    /// The name typed so far.
    name: String,
    /// Whether the Name field was given the keyboard when the form opened.
    focused: bool,
}

/// The default hint under Name (mcpadd=form).
const NAME_HINT: &str = "Name it after the program that will use it. Letters, digits, dots, dashes and underscores, up to 40. The name shows in Clients and Activity.";
/// Under Name when the name has another character or is too long.
const NAME_BAD: &str = "Use only letters, digits, dots, dashes and underscores, up to 40.";

/// The Access tokens row's control: the token rows, then the form or the Add a client button.
pub(super) fn access_tokens(
    ui: &mut Ui,
    screen: &mut SettingsScreen,
    view: &SettingsView<'_>,
    data: &AiData,
    actions: &mut Vec<AiAction>,
) {
    let theme = view.theme;
    if data.clients.is_empty() {
        muted(
            ui,
            theme,
            "No client tokens yet. Add a client to create one; you see its token once.",
        );
    }
    for client in &data.clients {
        if token_row(ui, view, data, client, actions) {
            screen.mcp_revoke = Some(client.id);
            screen.mcp_add = None;
        }
    }
    if let Some(form) = screen.mcp_add.as_mut() {
        if add_form(ui, theme, data, form, actions) {
            screen.mcp_add = None;
        }
    } else {
        ui.add_space(2.0);
        let add = format!("{}  Add a client", egui_phosphor::regular::PLUS);
        if widgets::button(ui, theme, &add, None, Tone::Plain, None).clicked() {
            screen.mcp_add = Some(AddForm::default());
        }
    }
}

/// One client's token: its name, when it was made, Copy, Rotate, Revoke, and the token while it
/// is shown once. True when Revoke was pressed.
fn token_row(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    data: &AiData,
    client: &McpClientRow,
    actions: &mut Vec<AiAction>,
) -> bool {
    let theme = view.theme;
    let p = &theme.palette;
    let shown = data.shown.as_ref().filter(|t| t.client == client.id);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&client.name)
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
        let made = match shown.map(|t| (t.made, t.at)) {
            Some((TokenMade::Rotated, at)) => format!("rotated {}", format_hms(at, view.zone)),
            Some((TokenMade::Added, _)) | None => {
                format!("created {}", format_hms(client.created, view.zone))
            }
        };
        ui.label(RichText::new(made).color(p.ink_3));
    });
    let mut revoke = false;
    ui.horizontal(|ui| {
        let copy = format!("{}  Copy", egui_phosphor::regular::COPY);
        let (tone, off) = match shown {
            Some(_) => (Tone::Primary, None),
            None => (
                Tone::Plain,
                Some(
                    "The token was shown once and cannot be copied again. Rotate to get a new one.",
                ),
            ),
        };
        if widgets::button(ui, theme, &copy, None, tone, off).clicked() {
            actions.push(AiAction::McpCopyToken);
        }
        let rotate = format!("{}  Rotate", egui_phosphor::regular::ARROWS_CLOCKWISE);
        if widgets::button(ui, theme, &rotate, None, Tone::Plain, None).clicked() {
            actions.push(AiAction::McpRotate(client.id));
        }
        revoke = widgets::button(ui, theme, "Revoke", None, Tone::Danger, None).clicked();
    });
    match shown {
        Some(t) => {
            ui.add(egui::Label::new(RichText::new(&t.token).monospace().color(p.ink)).wrap());
            ui.label(
                RichText::new("Shown once. It is masked when you leave this page.")
                    .size(12.0)
                    .color(p.ink_3),
            );
        }
        None => {
            ui.label(RichText::new("••••••••••••••••").monospace().color(p.ink_3));
        }
    }
    ui.add_space(6.0);
    revoke
}

/// The form (`.cli-form`, mcpadd=form and mcpadd=dup). True when it should close.
#[expect(
    clippy::too_many_lines,
    reason = "one form: title, Name, its hint or problem, the note and the two buttons"
)]
fn add_form(
    ui: &mut Ui,
    theme: &Theme,
    data: &AiData,
    form: &mut AddForm,
    actions: &mut Vec<AiAction>,
) -> bool {
    let p = &theme.palette;
    let names: Vec<&str> = data.clients.iter().map(|c| c.name.as_str()).collect();
    let checked = check_mcp_client_name(&form.name, &names);
    let problem = match &checked {
        Ok(_) | Err(McpError::EmptyName) => None,
        Err(McpError::NameTaken { name }) => Some(format!(
            "A client named {name} already has a token. Pick another name, or rotate that token instead."
        )),
        Err(_) => Some(NAME_BAD.to_owned()),
    };
    let mut close = false;
    let opening = !form.focused;
    ui.add_space(6.0);
    let shown = Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Add a client")
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            );
            ui.add_space(8.0);
            let label = ui.label(RichText::new("Name").color(p.ink_2));
            let field = ui
                .scope(|ui| {
                    if problem.is_some() {
                        let red = Stroke::new(1.0, p.bad);
                        let v = ui.visuals_mut();
                        v.widgets.inactive.bg_stroke = red;
                        v.widgets.hovered.bg_stroke = red;
                        v.widgets.active.bg_stroke = red;
                        v.selection.stroke = red;
                    }
                    ui.add(
                        TextEdit::singleline(&mut form.name)
                            .hint_text("desktop-agent")
                            .margin(Margin::symmetric(10, 7))
                            .desired_width(f32::INFINITY),
                    )
                })
                .inner;
            let field = field.labelled_by(label.id);
            if !form.focused {
                field.request_focus();
                form.focused = true;
            }
            ui.add_space(4.0);
            match &problem {
                Some(text) => {
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(p.bad)).wrap());
                }
                None => {
                    ui.add(
                        egui::Label::new(RichText::new(NAME_HINT).size(12.0).color(p.ink_3))
                            .wrap(),
                    );
                }
            }
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "KubeCortex AI creates a token for it and shows it once. Clients reach only the contexts ticked under Contexts.",
                    )
                    .size(12.0)
                    .color(p.ink_3),
                )
                .wrap(),
            );
            ui.add_space(10.0);
            let off = match (&checked, &problem) {
                (Ok(_), _) => None,
                (Err(_), Some(text)) => Some(text.as_str()),
                (Err(_), None) => Some("Enter a name first."),
            };
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let create = format!("{}  Create token", egui_phosphor::regular::KEY);
                let pressed =
                    widgets::button(ui, theme, &create, None, Tone::Primary, off).clicked();
                if let Ok(name) = &checked
                    && (pressed || enter)
                {
                    actions.push(AiAction::McpAddClient(name.clone()));
                    close = true;
                }
                if widgets::button(ui, theme, "Cancel", None, Tone::Plain, None).clicked() {
                    close = true;
                }
            });
        });
    if opening {
        // Opened below the fold: bring the whole form into view, its buttons included.
        shown.response.scroll_to_me(Some(Align::BOTTOM));
    }
    close
}

/// The Revoke dialog's width in points (`.dialog{width:540px}`).
const WIDTH: f32 = 540.0;
/// Space kept either side on a narrow window.
const GUTTER: f32 = 32.0;
/// How far from the top the dialog sits (`padding-top:12vh`).
const TOP_FRACTION: f32 = 0.12;

/// What the user answered in the Revoke dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RevokeAnswer {
    /// Cancel, Esc or a click outside.
    Cancel,
    /// Revoke token.
    Revoke,
}

/// The Revoke confirmation (mcprev=ask) for `client`, drawn as a modal over the window. What it
/// says comes from this frame's engine values: whether the client is connected now and its
/// waiting proposals.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn revoke_dialog(
    ctx: &Context,
    theme: &Theme,
    zone: ClockZone,
    data: &AiData,
    client: &McpClientRow,
) -> Option<RevokeAnswer> {
    let p = theme.palette;
    let id = Id::new("mcp-revoke-dialog");
    let screen = ctx.content_rect();
    let width = WIDTH.min(screen.width() - GUTTER).max(0.0);
    let top = screen.height() * TOP_FRACTION;
    let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, top));
    let frame = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.xl))
        .shadow(theme.shadows.modal);
    let response = Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(crate::keymap::view::SCRIM)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            header(ui, theme, &client.name);
            body(ui, theme, zone, data, client);
            footer(ui, theme)
        });
    if response.should_close() {
        return Some(RevokeAnswer::Cancel);
    }
    response.inner
}

/// `.dialog-h`: the warning mark, the question and "Recorded in MCP activity."
fn header(ui: &mut Ui, theme: &Theme, name: &str) {
    let p = theme.palette;
    Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 18,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 18.0, p.bad_soft);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    egui_phosphor::regular::WARNING,
                    FontId::proportional(18.0),
                    p.bad,
                );
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("Revoke the token for {name}?"))
                            .font(theme::semibold_font(16.0))
                            .color(p.ink),
                    );
                    ui.label(
                        RichText::new("Recorded in MCP activity.")
                            .size(12.0)
                            .color(p.ink_3),
                    );
                });
            });
        });
}

/// The waiting proposals of `client`, by title.
fn waiting_of(data: &AiData, client: McpClientId) -> Vec<&str> {
    data.proposals
        .iter()
        .filter(|p| p.client == client && p.state.is_open())
        .map(|p| p.title.as_str())
        .collect()
}

/// `.dialog-b`: the target box (Client, Token, Now) and what revoking does.
fn body(ui: &mut Ui, theme: &Theme, zone: ClockZone, data: &AiData, client: &McpClientRow) {
    let p = theme.palette;
    Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 0,
            bottom: 14,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
            Frame::new()
                .fill(p.sheet_2)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(CornerRadius::same(theme.radii.l))
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    Grid::new("mcp-revoke-target")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            let dt = |ui: &mut Ui, text: &str| {
                                ui.add_sized(
                                    vec2(72.0, 18.0),
                                    egui::Label::new(RichText::new(text).color(p.ink_3)),
                                );
                            };
                            dt(ui, "Client");
                            ui.label(RichText::new(&client.name).strong().color(p.ink));
                            ui.end_row();
                            dt(ui, "Token");
                            let made = format!("created {}", format_hms(client.created, zone));
                            ui.label(RichText::new(made).color(p.ink));
                            ui.end_row();
                            dt(ui, "Now");
                            match client.connected_since {
                                Some(at) if client.connections > 0 => pill(
                                    ui,
                                    &p,
                                    PillTone::Ok,
                                    &format!("Connected since {}", format_hms(at, zone)),
                                ),
                                Some(_) | None => pill(ui, &p, PillTone::Idle, "Not connected"),
                            };
                            ui.end_row();
                        });
                });
            ui.add_space(4.0);
            for line in bullets(data, client) {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("•  {line}"))
                            .size(13.0)
                            .color(p.ink_2),
                    )
                    .wrap(),
                );
            }
        });
}

/// What revoking does, in the mock's words; the second and third only when they apply.
fn bullets(data: &AiData, client: &McpClientRow) -> Vec<String> {
    let name = &client.name;
    let mut lines = vec!["The token stops working at once. KubeCortex AI deletes it.".to_owned()];
    if client.connections > 0 {
        lines.push(format!(
            "{name} is disconnected and told \"token revoked\"."
        ));
    }
    let waiting = waiting_of(data, client.id);
    match waiting.as_slice() {
        [] => {}
        [one] => lines.push(format!(
            "Its waiting proposal ({one}) is cancelled and its confirmation closed. Nothing runs."
        )),
        many => lines.push(format!(
            "Its waiting proposals ({}) are cancelled and their confirmations closed. Nothing runs.",
            many.join("; ")
        )),
    }
    lines.push(
        "Nothing it already did through KubeCortex AI is undone. To let it back, add it again and give it the new token."
            .to_owned(),
    );
    lines
}

/// `.dialog-f`: Cancel (Esc) and Revoke token (`.btn.danger.solid`).
fn footer(ui: &mut Ui, theme: &Theme) -> Option<RevokeAnswer> {
    let p = theme.palette;
    let radius = theme.radii.xl;
    let mut answer = None;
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
                let revoke = Button::new(
                    RichText::new("Revoke token")
                        .font(theme::medium_font(13.0))
                        .color(Color32::WHITE),
                )
                .fill(p.bad)
                .stroke(Stroke::new(1.0, p.bad))
                .corner_radius(CornerRadius::same(theme.radii.m))
                .min_size(vec2(0.0, theme.spacing.control_height));
                if ui.add(revoke).clicked() {
                    answer = Some(RevokeAnswer::Revoke);
                }
                if widgets::button(ui, theme, "Cancel", Some("Esc"), Tone::Plain, None).clicked() {
                    answer = Some(RevokeAnswer::Cancel);
                }
            });
        })
        .response
        .rect;
    // `.dialog-f{border-top:1px solid var(--line)}`.
    ui.painter()
        .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
    answer
}
