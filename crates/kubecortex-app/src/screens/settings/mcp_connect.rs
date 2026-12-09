//! The Connect your AI tool tab of Settings > AI tools > MCP server (Wave 34, slice C; the mock's
//! `mcpConnectTab`): the tool picker, a copy-ready snippet that runs the real bridge, Create a
//! token for the tool (shown once, through the Access tokens flow), the plain notes, what a client
//! gets, and the connected clients from the engine with channel push per client.
//!
//! provenance: derived: `design/mock/index.html` `mcpConnectTab` (2026-12-09); the clients are the
//! engine's (`Api::mcp_clients`), not the mock's two fixed rows; channel push per client is
//! `Api::mcp_set_channel_push` (`docs/plans/wave-35.md`).

use super::SettingsView;
use super::ai::{AiAction, AiData};
use super::connect::{self, ConnectTool};
use super::sre_pane::{boxed, compact, off_on};
use super::widgets::{self, Item, Tone, muted, row};
use crate::screens::pill::{PillTone, pill};
use crate::shell::format_hms;
use crate::theme::{self, Theme};
use egui::{RichText, Ui};
use kubecortex_core::McpClientRow;

/// Draws the tab.
pub(super) fn show(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    data: &AiData,
    tool: &mut ConnectTool,
    actions: &mut Vec<AiAction>,
) {
    let theme = view.theme;
    ui.add_space(8.0);
    if let Err(why) = &data.transport {
        compact(ui, theme, &connect::unsupported_words(why));
        return;
    }
    muted(
        ui,
        theme,
        "Every AI tool below talks to KubeCortex AI the same way: through kubecortex-mcp-bridge, a small program that connects to this server's socket on this machine. Give each tool its own token, so you can see and revoke it on its own.",
    );
    if !data.listening() {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            compact(
                ui,
                theme,
                "The MCP server is not running: start it under Server.",
            );
            let start = format!("{}  Start", egui_phosphor::regular::PLAY);
            if widgets::button(ui, theme, &start, None, Tone::Primary, None).clicked() {
                actions.push(AiAction::McpStart);
            }
        });
    }
    row(ui, theme, "Your AI tool", "", |ui| picker(ui, theme, tool));
    setup(ui, view, data, *tool, actions);
    gets(ui, theme, data);
    clients(ui, view, data, actions);
}

fn picker(ui: &mut Ui, theme: &Theme, tool: &mut ConnectTool) {
    let items: Vec<Item<'_>> = ConnectTool::ALL
        .iter()
        .map(|t| Item {
            label: t.label(),
            pressed: t == tool,
            off: None,
        })
        .collect();
    ui.horizontal_wrapped(|ui| {
        if let Some(t) =
            widgets::seg_items(ui, theme, &items, None).and_then(|i| ConnectTool::ALL.get(i))
        {
            *tool = *t;
        }
    });
}

/// The client registered under the tool's key, if any.
fn client_of<'a>(data: &'a AiData, tool: ConnectTool) -> Option<&'a McpClientRow> {
    data.clients.iter().find(|c| c.name == tool.key())
}

fn setup(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    data: &AiData,
    tool: ConnectTool,
    actions: &mut Vec<AiAction>,
) {
    let theme = view.theme;
    let p = &theme.palette;
    let client = client_of(data, tool);
    let shown = data
        .shown
        .as_ref()
        .filter(|t| client.is_some_and(|c| c.id == t.client));
    let placeholder = tool.placeholder();
    let token = shown.map_or(placeholder.as_str(), |t| t.token.as_str());
    let snippet = connect::connect_snippet(tool, &data.bridge, &data.socket, token);
    let title = format!("Setup for {}", tool.label());
    let hint = format!("{}.", tool.place());
    row(ui, theme, &title, &hint, |ui| {
        boxed(ui, theme, |ui| {
            ui.add(
                egui::Label::new(RichText::new(&snippet).monospace().size(12.0).color(p.ink))
                    .wrap(),
            );
        });
        ui.horizontal(|ui| {
            let copy = format!("{}  Copy", egui_phosphor::regular::COPY);
            if widgets::button(ui, theme, &copy, None, Tone::Plain, None).clicked() {
                actions.push(AiAction::McpCopySnippet(tool));
            }
            let key = egui_phosphor::regular::KEY;
            match client {
                None => {
                    let create = format!("{key}  Create a token for {}", tool.key());
                    if widgets::button(ui, theme, &create, None, Tone::Plain, None).clicked() {
                        actions.push(AiAction::McpAddClient(tool.key().to_owned()));
                    }
                }
                Some(c) if shown.is_none() => {
                    let rotate = format!("{key}  New token for {}", tool.key());
                    if widgets::button(ui, theme, &rotate, None, Tone::Plain, None).clicked() {
                        actions.push(AiAction::McpRotate(c.id));
                    }
                }
                Some(_) => {}
            }
        });
        let words = match (client, shown) {
            (_, Some(_)) => "The token is filled in above, shown once. It is masked when you leave this page; copy the setup now.".to_owned(),
            (Some(_), None) => format!(
                "A token for {} was created earlier and is not shown again. Replace {placeholder} with it, or make a new one (the old one stops working).",
                tool.key()
            ),
            (None, None) => format!(
                "Replace {placeholder} with the token, shown once when you create it."
            ),
        };
        muted(ui, theme, &words);
        muted(
            ui,
            theme,
            &format!(
                "The bridge is given this server's socket: --socket {}.",
                data.socket.display()
            ),
        );
        muted(ui, theme, &connect::tool_note(tool));
    });
}

fn gets(ui: &mut Ui, theme: &Theme, data: &AiData) {
    let p = &theme.palette;
    row(ui, theme, "What it gets", "Read only.", |ui| {
        let issues: Vec<&str> = data
            .tools
            .iter()
            .filter(|t| t.name.starts_with("kubecortex_issue"))
            .map(|t| t.name)
            .collect();
        let reads = data.tools.iter().filter(|t| !t.proposes).count();
        let proposes = data.tools.iter().filter(|t| t.proposes).count();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Sent issues through").color(p.ink_3));
            for name in &issues {
                ui.label(RichText::new(*name).monospace().color(p.ink));
            }
            ui.label(
                RichText::new(format!(
                    "(read only). In all, {reads} read tools and {proposes} propose tools, listed under Tools."
                ))
                .color(p.ink_3),
            );
        });
        muted(
            ui,
            theme,
            "Only the contexts ticked under Contexts can be read; on a protected context a proposal becomes a pull request draft.",
        );
    });
}

fn clients(ui: &mut Ui, view: &SettingsView<'_>, data: &AiData, actions: &mut Vec<AiAction>) {
    let theme = view.theme;
    let p = &theme.palette;
    row(ui, theme, "Connected clients", "", |ui| {
        if data.clients.is_empty() {
            muted(
                ui,
                theme,
                "No clients yet. Create a token above to add one.",
            );
            return;
        }
        egui::Grid::new("mcp-connect-clients")
            .num_columns(4)
            .spacing([16.0, 10.0])
            .show(ui, |ui| {
                for c in &data.clients {
                    ui.label(
                        RichText::new(&c.name)
                            .font(theme::semibold_font(13.0))
                            .color(p.ink),
                    );
                    match c.connected_since {
                        Some(at) if c.connections > 0 => pill(
                            ui,
                            p,
                            PillTone::Ok,
                            &format!("Connected since {}", format_hms(at, view.zone)),
                        ),
                        Some(_) | None => pill(ui, p, PillTone::Idle, "Not connected"),
                    };
                    ui.label(RichText::new(format!("{} calls this run", c.calls)).color(p.ink_3));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Channel push").color(p.ink_2));
                        let on = data.push.contains(&c.id);
                        if let Some(on) = off_on(ui, theme, on) {
                            actions.push(AiAction::McpChannelPush(c.id, on));
                        }
                    });
                    ui.end_row();
                }
            });
        muted(
            ui,
            theme,
            "The name is the token's; a client is connected while its bridge runs. Channel push sends each issue you send into that client's Claude Code sessions; other tools ignore it.",
        );
    });
}
