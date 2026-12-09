//! Settings > AI tools > MCP server (decision P6; mock states mcp-01 to mcp-19): the server card
//! with Start and Stop, the notice for what just happened, and the Server tab. The other tabs are
//! in `mcp_tabs`.
//!
//! Where the mock and the engine differ, the engine is drawn (rules A1, D6): the server listens
//! only on a Unix socket, so there is no "HTTP on 127.0.0.1" choice and no port; the client
//! config is the engine's (`kubecortex_api::mcp_client_config`).

use super::ai::{AiAction, AiData, McpTab, TokenMade};
use super::mcp_tokens::{self, RevokeAnswer};
use super::widgets::{self, Tone, muted, row};
use super::{SettingsScreen, SettingsView};
use crate::screens::notice::{NoticeTone, notice};
use crate::screens::pill::{PillTone, pill};
use crate::shell::format_hms;
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use kubecortex_core::{McpCallResult, McpIndicator, McpOutcome, McpProposal, McpProposalState};
use std::fmt::Write as _;

/// Draws the pane.
pub(super) fn show(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<AiAction>,
) {
    let Some(data) = view.ai else {
        return;
    };
    let theme = view.theme;
    ui.add_space(6.0);
    muted(
        ui,
        theme,
        "Lets an AI client on this machine read what KubeCortex AI shows and propose changes. Proposals open the same confirmation as your own clicks; a client never changes anything by itself.",
    );
    card(ui, view, data, actions);
    notices(ui, view, data, screen, actions);
    tabs(ui, theme, data, screen);
    match screen.mcp_tab {
        McpTab::Server => server_tab(ui, screen, view, data, actions),
        McpTab::Contexts => {
            super::mcp_tabs::contexts(ui, theme, data, (&mut screen.mcp_expose_ask, actions));
        }
        McpTab::Tools => super::mcp_tabs::tools(ui, theme, data, &mut screen.mcp_propose_tools),
        McpTab::Clients => super::mcp_tabs::clients(ui, view, data, actions),
        McpTab::Activity => super::mcp_tabs::activity(ui, view, data),
        McpTab::Connect => {
            super::mcp_connect::show(ui, view, data, &mut screen.connect_tool, actions);
        }
    }
    revoke(ui, screen, view, data, actions);
}

/// The Revoke dialog while it is open. It closes by itself when its client is gone.
fn revoke(
    ui: &Ui,
    screen: &mut SettingsScreen,
    view: &SettingsView<'_>,
    data: &AiData,
    actions: &mut Vec<AiAction>,
) {
    let Some(id) = screen.mcp_revoke else {
        return;
    };
    let Some(client) = data.clients.iter().find(|c| c.id == id) else {
        screen.mcp_revoke = None;
        return;
    };
    match mcp_tokens::revoke_dialog(ui.ctx(), view.theme, view.zone, data, client) {
        Some(RevokeAnswer::Revoke) => {
            actions.push(AiAction::McpRevoke(id));
            screen.mcp_revoke = None;
        }
        Some(RevokeAnswer::Cancel) => screen.mcp_revoke = None,
        None => {}
    }
}

/// `.mcp-card`: the server, its pill, where it listens, Start or Stop.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
#[expect(
    clippy::too_many_lines,
    reason = "one card: icon, pill, words and the button"
)]
fn card(ui: &mut Ui, view: &SettingsView<'_>, data: &AiData, actions: &mut Vec<AiAction>) {
    let theme = view.theme;
    let p = &theme.palette;
    ui.add_space(8.0);
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(
                    RichText::new(egui_phosphor::regular::PLUGS_CONNECTED)
                        .size(22.0)
                        .color(p.accent),
                );
                let connected = data.clients.iter().filter(|c| c.connections > 0).count();
                let (tone, label, sub) = match &data.indicator {
                    McpIndicator::Listening { socket, .. } => (
                        PillTone::Ok,
                        "Running",
                        match (data.started_by_agent, data.started) {
                            (Some(at), _) => format!(
                                "Listening on {}, this machine only. {}",
                                socket.display(),
                                crate::shell::mcp_indicator::by_agent_words(at, view.zone)
                            ),
                            (None, Some(at)) => format!(
                                "Listening on {}, this machine only. Started by you at {}; stops when KubeCortex AI quits.",
                                socket.display(),
                                format_hms(at, view.zone)
                            ),
                            (None, None) => format!(
                                "Listening on {}, this machine only. Stops when KubeCortex AI quits.",
                                socket.display()
                            ),
                        },
                    ),
                    McpIndicator::Failed { .. } => (PillTone::Bad, "Could not start", "Nothing listens.".to_owned()),
                    McpIndicator::Off if data.stopped.is_some() => {
                        (PillTone::Idle, "Off", "Nothing listens.".to_owned())
                    }
                    McpIndicator::Off => (
                        PillTone::Idle,
                        "Off",
                        "Nothing listens. It is off until you start it here, turn the SRE agent on or send an issue with Send to AI; it never starts by itself."
                            .to_owned(),
                    ),
                };
                let button_room = 130.0;
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - button_room).max(120.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(RichText::new("Server").font(theme::semibold_font(13.0)).color(p.ink));
                        pill(ui, p, tone, label);
                        if connected > 0 {
                            let n = if connected == 1 {
                                "1 client connected".to_owned()
                            } else {
                                format!("{connected} clients connected")
                            };
                            widgets::badge(ui, theme, &n);
                        }
                    });
                    ui.label(RichText::new(sub).color(p.ink_3));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if data.listening() {
                        let stop = format!("{}  Stop server", egui_phosphor::regular::STOP);
                        if widgets::button(ui, theme, &stop, None, Tone::Danger, None).clicked() {
                            actions.push(AiAction::McpStop);
                        }
                    } else {
                        let again = matches!(data.indicator, McpIndicator::Failed { .. });
                        let label = format!(
                            "{}  {}",
                            egui_phosphor::regular::PLAY,
                            if again { "Try again" } else { "Start" }
                        );
                        if widgets::button(ui, theme, &label, None, Tone::Primary, None).clicked() {
                            actions.push(AiAction::McpStart);
                        }
                    }
                });
            });
        });
    ui.add_space(4.0);
}

/// The proposals that are waiting for the user, newest first.
pub(super) fn waiting(data: &AiData) -> Vec<&McpProposal> {
    data.proposals
        .iter()
        .filter(|p| p.state.is_open())
        .collect()
}

/// The notice for what happened last (mcpNotice): a revoked token, an added client, a failed
/// start, a stop while connected, a rotated token, a refused call, a waiting proposal, or how the
/// last one ended.
#[expect(
    clippy::too_many_lines,
    reason = "one notice of eight, in the mock's order; each returns once drawn"
)]
fn notices(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    data: &AiData,
    screen: &mut SettingsScreen,
    actions: &mut Vec<AiAction>,
) {
    let theme = view.theme;
    let zone = view.zone;
    let shown = |ui: &mut Ui, tone, title: &str, body: &str, extra: &mut dyn FnMut(&mut Ui)| {
        ui.add_space(8.0);
        notice(ui, theme, tone, title, body, |ui| extra(ui));
    };
    if let Some(revoked) = &data.revoked {
        let name = &revoked.name;
        let title = format!(
            "Token for {name} revoked at {}",
            format_hms(revoked.at, zone)
        );
        let body = revoked_words(revoked);
        shown(ui, NoticeTone::Info, &title, &body, &mut |_| {});
        return;
    }
    if let Some(token) = data.shown.as_ref().filter(|t| t.made == TokenMade::Added) {
        let name = data.client_name(token.client).unwrap_or("the client");
        let title = format!("Client {name} added at {}", format_hms(token.at, zone));
        shown(
            ui,
            NoticeTone::Info,
            &title,
            "Its token is shown below once. Copy it now, or copy the client config with it filled in.",
            &mut |_| {},
        );
        return;
    }
    if let McpIndicator::Failed { reason } = &data.indicator {
        shown(
            ui,
            NoticeTone::Bad,
            "Could not start",
            &format!("{reason}. Nothing was started and nothing listens."),
            &mut |_| {},
        );
        return;
    }
    if let (Some(stop), McpIndicator::Off) = (&data.stopped, &data.indicator) {
        let who = super::cli_pane::join_and(&stop.clients);
        let mut body = format!("You stopped the server. {who} was disconnected.");
        if !stop.cancelled.is_empty() {
            _ = write!(
                body,
                " The waiting proposal ({}) was cancelled and its confirmation closed; nothing ran.",
                stop.cancelled.join("; ")
            );
        }
        body.push_str(" Nothing listens now.");
        let title = format!(
            "Stopped at {} while a client was connected",
            format_hms(stop.at, zone)
        );
        shown(ui, NoticeTone::Warn, &title, &body, &mut |_| {});
        return;
    }
    if let Some(token) = data.shown.as_ref().filter(|t| t.made == TokenMade::Rotated) {
        let name = data.client_name(token.client).unwrap_or("the client");
        let title = format!("Token for {name} rotated at {}", format_hms(token.at, zone));
        let body = format!(
            "The old token stopped working at once. {name} was disconnected and needs the new token, shown below once. Copy it now."
        );
        shown(ui, NoticeTone::Info, &title, &body, &mut |_| {});
        return;
    }
    let open = waiting(data);
    if let Some(first) = open.first() {
        let title = if open.len() == 1 {
            format!("1 proposal from {} is waiting for you", first.client_name)
        } else {
            format!("{} proposals are waiting for you", open.len())
        };
        let body = format!(
            "{}, proposed {}. Nothing has run. {} waits for your answer.",
            first.title,
            format_hms(first.proposed_at, zone),
            first.client_name
        );
        let id = first.id;
        shown(ui, NoticeTone::Warn, &title, &body, &mut |ui| {
            ui.add_space(6.0);
            if widgets::button(ui, theme, "Review and confirm", None, Tone::Primary, None).clicked()
            {
                actions.push(AiAction::McpReview(id));
            }
        });
        return;
    }
    if let Some((refused, reason)) = data.activity.first().and_then(|a| match &a.result {
        McpCallResult::Refused { reason } => Some((a, reason.as_str())),
        McpCallResult::Answered
        | McpCallResult::Unsupported
        | McpCallResult::Failed
        | McpCallResult::Proposed { .. }
        | McpCallResult::Polled
        | McpCallResult::RateLimited
        | McpCallResult::TokenCreated
        | McpCallResult::TokenRevoked { .. } => None,
    }) {
        let title = format!("{} was refused: {}", refused.client_name, refused.target);
        let body = format!(
            "Refused at {}: {reason}. Nothing was read or proposed. It is logged in Activity.",
            format_hms(refused.at, zone)
        );
        shown(ui, NoticeTone::Warn, &title, &body, &mut |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if widgets::button(ui, theme, "Open Contexts", None, Tone::Plain, None).clicked() {
                    screen.mcp_tab = McpTab::Contexts;
                }
                if widgets::button(ui, theme, "Open Activity", None, Tone::Plain, None).clicked() {
                    screen.mcp_tab = McpTab::Activity;
                }
            });
        });
        return;
    }
    if let Some(last) = data.proposals.first() {
        let ended = match &last.state {
            McpProposalState::Confirmed { outcome } => Some((
                format!("Confirmed: {}", last.title),
                format!(
                    "You confirmed the proposal from {}. {} {} is told when it asks.",
                    last.client_name,
                    outcome_words(outcome),
                    last.client_name
                ),
            )),
            McpProposalState::Declined { .. } => Some((
                format!("Declined: {}", last.title),
                format!(
                    "You declined the proposal from {}. Nothing ran. {} is told when it asks.",
                    last.client_name, last.client_name
                ),
            )),
            McpProposalState::Pending
            | McpProposalState::InReview
            | McpProposalState::Expired { .. }
            | McpProposalState::PullRequestDraft { .. } => None,
        };
        if let Some((title, body)) = ended {
            shown(ui, NoticeTone::Info, &title, &body, &mut |_| {});
        }
    }
}

/// The revoked notice's words (mcprev=done): what stopped, who was told, what was cancelled.
fn revoked_words(revoked: &super::ai::RevokedNote) -> String {
    let name = &revoked.name;
    let mut body = "It stopped working at once.".to_owned();
    let cancelled = match revoked.cancelled.as_slice() {
        [] => None,
        [one] => Some(format!(
            "Its waiting proposal ({one}) was cancelled and its confirmation closed; nothing ran."
        )),
        many => Some(format!(
            "Its waiting proposals ({}) were cancelled and their confirmations closed; nothing ran.",
            many.join("; ")
        )),
    };
    match (revoked.disconnected, cancelled) {
        (true, Some(c)) => {
            _ = write!(
                body,
                " {name} was disconnected and told \"token revoked\". {c}"
            );
        }
        (true, None) => {
            _ = write!(
                body,
                " {name} was disconnected and told \"token revoked\"; nothing ran."
            );
        }
        (false, Some(c)) => _ = write!(body, " {c}"),
        (false, None) => {}
    }
    body.push_str(" Add it again under Access tokens to give it a new token.");
    body
}

/// How a confirmed proposal ended, in the backend's words.
pub(super) fn outcome_words(outcome: &McpOutcome) -> String {
    match outcome {
        McpOutcome::Done { summary } => format!("It ran: {summary}."),
        McpOutcome::Conflict { message } => format!("It did not run: {message}."),
        McpOutcome::Cancelled { reason } => format!("It was cancelled: {reason}."),
        McpOutcome::Partial { done, remaining } => {
            format!(
                "It ran in part: {done}; not done: {}.",
                remaining.join(", ")
            )
        }
        McpOutcome::Failed { reason } => format!("It failed: {reason}."),
    }
}

/// `.subtabs`: Server, Contexts (n of m), Tools (n), Clients, Activity.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn tabs(ui: &mut Ui, theme: &Theme, data: &AiData, screen: &mut SettingsScreen) {
    let connected = data.clients.iter().filter(|c| c.connections > 0).count();
    let labels = [
        (McpTab::Connect, "Connect your AI tool".to_owned()),
        (McpTab::Server, "Server".to_owned()),
        (
            McpTab::Contexts,
            format!(
                "Contexts ({} of {})",
                data.exposed.len(),
                data.contexts.len()
            ),
        ),
        (McpTab::Tools, format!("Tools ({})", data.tools.len())),
        (
            McpTab::Clients,
            if connected > 0 {
                format!("Clients ({connected} connected)")
            } else {
                "Clients".to_owned()
            },
        ),
        (McpTab::Activity, "Activity".to_owned()),
    ];
    let p = theme.palette;
    ui.add_space(10.0);
    let rect = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            for (tab, label) in &labels {
                let on = screen.mcp_tab == *tab;
                let text = RichText::new(label.as_str()).color(if on { p.ink } else { p.ink_3 });
                let text = if on {
                    text.font(theme::semibold_font(13.0))
                } else {
                    text
                };
                let response = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, label.as_str())
                });
                if on {
                    let r = response.rect;
                    ui.painter()
                        .hline(r.x_range(), r.bottom() + 6.0, Stroke::new(2.0, p.accent));
                }
                if response.clicked() {
                    screen.mcp_tab = *tab;
                }
            }
        })
        .response
        .rect;
    ui.add_space(8.0);
    ui.painter().hline(
        ui.max_rect().x_range(),
        rect.bottom() + 6.0,
        Stroke::new(1.0, p.line),
    );
}

/// The Server tab: where it listens, the access tokens, the client config.
fn server_tab(
    ui: &mut Ui,
    screen: &mut SettingsScreen,
    view: &SettingsView<'_>,
    data: &AiData,
    actions: &mut Vec<AiAction>,
) {
    let theme = view.theme;
    let p = &theme.palette;
    row(
        ui,
        theme,
        "Listen on",
        "This machine only, never another address.",
        |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(data.socket.display().to_string())
                        .monospace()
                        .color(p.ink),
                );
                ui.label(
                    RichText::new("(a local socket, mode 0600, removed when the server stops)")
                        .color(p.ink_3),
                );
            });
        },
    );
    row(
        ui,
        theme,
        "Access tokens",
        "One per client. A client without a valid token is refused. Shown once when created or rotated, and tokens never reach logs.",
        |ui| mcp_tokens::access_tokens(ui, screen, view, data, actions),
    );
    let hint = if data.shown.is_some() {
        "Generic JSON for MCP clients that read an \"mcpServers\" block. Your client's documentation says where it goes."
    } else {
        "Generic JSON for MCP clients that read an \"mcpServers\" block. Your client's documentation says where it goes. The token is not filled in after it was shown once."
    };
    row(ui, theme, "Client config", hint, |ui| {
        Frame::new()
            .stroke(Stroke::new(1.0, p.line))
            .corner_radius(CornerRadius::same(theme.radii.m))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        RichText::new(&data.config)
                            .monospace()
                            .size(12.0)
                            .color(p.ink),
                    )
                    .wrap(),
                );
            });
        let copy = format!("{}  Copy client config", egui_phosphor::regular::COPY);
        if widgets::button(ui, theme, &copy, None, Tone::Plain, None).clicked() {
            actions.push(AiAction::McpCopyConfig);
        }
    });
}
