//! "An AI client is connected" (decision P6; the mock's `mcpStatus` and `mcpStrip`): while the
//! MCP server runs, the status bar says so, and while a client is connected a strip across the
//! top of the content names it, with one-click Stop server. A press is put in the frame's memory
//! for the app to carry out on its next step.

use super::time::{ClockZone, format_hms};
use crate::theme::Theme;
use egui::{Button, Context, CornerRadius, Id, RichText, Stroke, Ui, vec2};
use std::fmt::Write as _;
use std::time::SystemTime;

/// What the indicator shows this frame, from the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpView {
    /// Whether the server is listening.
    pub on: bool,
    /// The connected clients, by name, with when each connected.
    pub connected: Vec<(String, Option<SystemTime>)>,
    /// How many contexts are exposed.
    pub exposed: usize,
    /// How many proposals wait for the user.
    pub waiting: usize,
    /// The zone times are shown in.
    pub zone: ClockZone,
    /// When the SRE agent (turning it on, or Send to AI) started the server; `None` when the
    /// user started it.
    pub started_by_agent: Option<SystemTime>,
}

/// What the server pane and the status bar say of a server the SRE agent started. The engine does
/// not stop the server when the agent is turned off (Wave 34, slice C), so neither does this.
///
/// provenance: derived: `design/mock/index.html` state `mcp=auto` ("Started with the SRE agent at
/// 09:12:04"), reworded to the engine: it keeps running until the user stops it or quits.
pub fn by_agent_words(at: SystemTime, zone: ClockZone) -> String {
    format!(
        "Started with the SRE agent at {}; it keeps running until you stop it or quit.",
        format_hms(at, zone)
    )
}

/// The status bar chip's hover text: who is connected (or that nobody is), and who started it.
pub fn status_tip(view: &McpView) -> String {
    let mut tip = if view.connected.is_empty() {
        "The MCP server is running on this machine. No client is connected.".to_owned()
    } else {
        let names: Vec<&str> = view.connected.iter().map(|(n, _)| n.as_str()).collect();
        format!(
            "An AI client is connected: {}, through the KubeCortex AI MCP server. Open MCP server settings.",
            names.join(", ")
        )
    };
    if let Some(at) = view.started_by_agent {
        tip.push(' ');
        tip.push_str(&by_agent_words(at, view.zone));
    }
    tip
}

/// What the user pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpPress {
    /// Open Settings > AI tools > MCP server.
    Settings,
    /// Stop the server now.
    Stop,
    /// Review the first waiting proposal.
    Review,
}

fn press_id() -> Id {
    Id::new("mcp-indicator-press")
}

fn press(ctx: &Context, p: McpPress) {
    ctx.data_mut(|d| d.insert_temp(press_id(), p));
    ctx.request_repaint();
}

/// The press since the last call, once.
pub fn take_press(ctx: &Context) -> Option<McpPress> {
    ctx.data_mut(|d| {
        let pressed = d.get_temp::<McpPress>(press_id());
        d.remove::<McpPress>(press_id());
        pressed
    })
}

fn small(theme: &Theme, text: String, ink: egui::Color32) -> Button<'static> {
    let p = theme.palette;
    Button::new(RichText::new(text).size(12.0).color(ink))
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line_2))
        .corner_radius(CornerRadius::same(theme.radii.s))
        .min_size(vec2(0.0, 20.0))
}

/// The status bar part, drawn right to left: Stop, then "AI client connected" with the waiting
/// count; or "MCP server on" while nobody is connected; nothing while it is off.
pub fn status(ui: &mut Ui, theme: &Theme, view: &McpView) {
    if !view.on {
        return;
    }
    let p = theme.palette;
    let plug = egui_phosphor::regular::PLUGS_CONNECTED;
    if view.connected.is_empty() {
        let label = format!("{}  MCP server on", egui_phosphor::regular::PLUGS);
        let response = ui
            .add(small(theme, label, p.ink_2))
            .on_hover_text(status_tip(view));
        if response.clicked() {
            press(ui.ctx(), McpPress::Settings);
        }
        return;
    }
    let stop = format!("{}  Stop", egui_phosphor::regular::STOP);
    if ui
        .add(small(theme, stop, p.bad))
        .on_hover_text("Stop the MCP server now. Connected clients are disconnected.")
        .clicked()
    {
        press(ui.ctx(), McpPress::Stop);
    }
    let mut label = format!("{plug}  AI client connected");
    if view.waiting > 0 {
        _ = write!(label, "  {}", view.waiting);
    }
    let tip = status_tip(view);
    if ui
        .add(small(theme, label, p.accent))
        .on_hover_text(tip)
        .clicked()
    {
        press(ui.ctx(), McpPress::Settings);
    }
}

/// The strip across the top of the content while a client is connected.
pub fn strip(ui: &mut Ui, theme: &Theme, view: &McpView) {
    let Some((first, since)) = view.connected.first().filter(|_| view.on) else {
        return;
    };
    let p = theme.palette;
    egui::Frame::new()
        .fill(p.accent_soft)
        .stroke(Stroke::new(1.0, p.accent.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(egui_phosphor::regular::PLUGS_CONNECTED).color(p.accent));
                ui.label(
                    RichText::new("An AI client is connected")
                        .font(crate::theme::semibold_font(13.0))
                        .color(p.ink),
                );
                let who = if view.connected.len() == 1 {
                    first.clone()
                } else {
                    format!("{first} and {} more", view.connected.len() - 1)
                };
                let since = since.map_or_else(String::new, |at| {
                    format!(", since {}", format_hms(at, view.zone))
                });
                let reads = match view.exposed {
                    1 => "1 context".to_owned(),
                    n => format!("{n} contexts"),
                };
                ui.label(
                    RichText::new(format!(
                        "{who} through MCP{since}. It reads {reads} and can only propose."
                    ))
                    .color(p.ink_2),
                );
                if view.waiting > 0 {
                    let words = if view.waiting == 1 {
                        "1 proposal waiting".to_owned()
                    } else {
                        format!("{} proposals waiting", view.waiting)
                    };
                    let label = format!("{}  {words}", egui_phosphor::regular::BELL_RINGING);
                    if ui.add(small(theme, label, p.warn)).clicked() {
                        press(ui.ctx(), McpPress::Review);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let stop = format!("{}  Stop server", egui_phosphor::regular::STOP);
                    if ui.add(small(theme, stop, p.bad)).clicked() {
                        press(ui.ctx(), McpPress::Stop);
                    }
                    if ui.add(small(theme, "Details".to_owned(), p.ink)).clicked() {
                        press(ui.ctx(), McpPress::Settings);
                    }
                });
            });
        });
    ui.add_space(6.0);
}
