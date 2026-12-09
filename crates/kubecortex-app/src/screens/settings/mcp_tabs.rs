//! The Contexts, Tools, Clients and Activity tabs of Settings > AI tools > MCP server (mock
//! states mcp-02, mcp-06 to mcp-09, mcp-14 to mcp-16). The rows are the engine's: its contexts,
//! its tool catalog (`Api::mcp_tools`), its clients and its activity log.

use super::SettingsView;
use super::ai::{AiAction, AiData};
use super::widgets::{self, Item, Tone, muted};
use crate::screens::notice::{NoticeTone, notice};
use crate::screens::pill::{PillTone, pill};
use crate::shell::format_hms;
use crate::theme::{self, Theme};
use egui::{RichText, Ui};
use kubecortex_core::{McpActivity, McpCallResult, McpProposalState};

fn head(ui: &mut Ui, theme: &Theme, words: &[&str]) {
    for w in words {
        ui.label(RichText::new(*w).size(12.0).color(theme.palette.ink_3));
    }
    ui.end_row();
}

/// Contexts: every context opt-in, none ticked until the user chooses.
pub(super) fn contexts(
    ui: &mut Ui,
    theme: &Theme,
    data: &AiData,
    (asking, actions): (&mut Option<kubecortex_core::ContextId>, &mut Vec<AiAction>),
) {
    let p = &theme.palette;
    ui.add_space(8.0);
    muted(
        ui,
        theme,
        "A client sees only the contexts ticked here. None is ticked until you choose. A call for any other context is refused and logged.",
    );
    ui.add_space(8.0);
    egui::Grid::new("mcp-contexts")
        .num_columns(3)
        .spacing([18.0, 10.0])
        .show(ui, |ui| {
            head(ui, theme, &["Exposed", "Context", "What a client gets"]);
            for c in &data.contexts {
                let on = data.exposed.contains(&c.id);
                // Exposing a protected context asks first (the mock: "Ticking it asks you to
                // confirm"); stopping, and any other context, is one click.
                if crate::tick::tick_bare(ui, p, on, &format!("Expose {}", c.name)) {
                    if c.protected && !on {
                        *asking = Some(c.id.clone());
                    } else {
                        actions.push(AiAction::McpExpose(c.id.clone(), !on));
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&c.name).font(theme::semibold_font(13.0)).color(p.ink));
                    if c.protected {
                        widgets::badge(
                            ui,
                            theme,
                            &format!("{} protected, production", egui_phosphor::regular::LOCK_SIMPLE),
                        );
                    }
                });
                let words = match (c.protected, on) {
                    (true, true) => "Reads. A proposal here becomes a pull request draft and never runs from KubeCortex AI.",
                    (true, false) => "Not exposed. A proposal here would become a pull request draft and never run from KubeCortex AI.",
                    (false, true) => "Reads of what the screens show, and proposals.",
                    (false, false) => "Not exposed.",
                };
                ui.label(RichText::new(words).color(p.ink_3));
                ui.end_row();
            }
        });
    let Some(id) = asking.clone() else {
        return;
    };
    let Some(context) = data.contexts.iter().find(|c| c.id == id) else {
        // The list changed under the question.
        *asking = None;
        return;
    };
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "Expose {} to MCP clients? A client could read it and propose changes, which are only ever pull request drafts.",
                context.name
            ))
            .color(p.ink),
        );
        if widgets::button(ui, theme, "Expose", None, Tone::Primary, None).clicked() {
            actions.push(AiAction::McpExpose(id.clone(), true));
            *asking = None;
        }
        if widgets::button(ui, theme, "Cancel", None, Tone::Plain, None).clicked() {
            *asking = None;
        }
    });
}

/// Tools: the read tools or the propose tools, and what is never offered.
pub(super) fn tools(ui: &mut Ui, theme: &Theme, data: &AiData, propose: &mut bool) {
    let p = &theme.palette;
    let reads: Vec<_> = data.tools.iter().filter(|t| !t.proposes).collect();
    let proposals: Vec<_> = data.tools.iter().filter(|t| t.proposes).collect();
    ui.add_space(10.0);
    let read_label = format!(
        "{} Read tools ({})",
        egui_phosphor::regular::EYE,
        reads.len()
    );
    let propose_label = format!(
        "{} Propose tools ({})",
        egui_phosphor::regular::LIGHTBULB,
        proposals.len()
    );
    let items = [
        Item {
            label: &read_label,
            pressed: !*propose,
            off: None,
        },
        Item {
            label: &propose_label,
            pressed: *propose,
            off: None,
        },
    ];
    if let Some(i) = widgets::seg_items(ui, theme, &items, None) {
        *propose = i == 1;
    }
    ui.add_space(6.0);
    let (intro, list) = if *propose {
        (
            "Change nothing. Each opens the normal confirmation in this window, marked \"Proposed by <client> through MCP\", with KubeCortex AI's own dry run. The client is told confirmed, declined, failed or cancelled when it asks.",
            &proposals,
        )
    } else {
        (
            "Return what the screens show, through the same calls, with freshness. Never Secret values, Helm values, ConfigMap values or terminal text.",
            &reads,
        )
    };
    muted(ui, theme, intro);
    ui.add_space(6.0);
    let id = if *propose {
        "mcp-tools-propose"
    } else {
        "mcp-tools-read"
    };
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([18.0, 8.0])
        .show(ui, |ui| {
            if *propose {
                head(ui, theme, &["Tool", "Proposes"]);
            }
            for t in list {
                ui.label(RichText::new(t.name).monospace().color(p.ink));
                ui.add(egui::Label::new(RichText::new(&t.description).color(p.ink)).wrap());
                ui.end_row();
            }
        });
    if *propose {
        ui.add_space(12.0);
        notice(
            ui,
            theme,
            NoticeTone::Info,
            "Not offered to clients",
            "Pod shell, node shell, port forwards, revealing a Secret value and revealing Helm values. Each would hand a shell, a local port or a secret to the client, so a client that asks is told the tool does not exist. You can still do them yourself.",
            |_| {},
        );
    }
}

/// The Clients tab's Client column width, in points: a 40-character name on one line.
const CLIENT_WIDTH: f32 = 220.0;
/// The Clients tab's Connected since column width, in points: "Not connected" whole.
const SINCE_WIDTH: f32 = 120.0;

/// Clients: each registered client, when it connected, its last call, Disconnect.
pub(super) fn clients(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    data: &AiData,
    actions: &mut Vec<AiAction>,
) {
    let theme = view.theme;
    let p = &theme.palette;
    ui.add_space(8.0);
    muted(
        ui,
        theme,
        "The name is the one the client was added with. Disconnect ends the session; the token keeps working until you rotate or revoke it.",
    );
    ui.add_space(8.0);
    if data.clients.is_empty() {
        muted(ui, theme, "No clients yet.");
        return;
    }
    egui::Grid::new("mcp-clients")
        .num_columns(4)
        .spacing([18.0, 10.0])
        .show(ui, |ui| {
            head(ui, theme, &["Client", "Connected since", "Last call", ""]);
            for c in &data.clients {
                ui.vertical(|ui| {
                    // Columns of their own width: a name up to 40 characters and the pill whole.
                    ui.set_width(CLIENT_WIDTH);
                    ui.label(
                        RichText::new(&c.name)
                            .font(theme::semibold_font(13.0))
                            .color(p.ink),
                    );
                    ui.label(
                        RichText::new(format!("{} calls this run", c.calls))
                            .size(12.0)
                            .color(p.ink_3),
                    );
                });
                ui.vertical(|ui| {
                    ui.set_width(SINCE_WIDTH);
                    match c.connected_since {
                        Some(at) => pill(ui, p, PillTone::Ok, &format_hms(at, view.zone)),
                        None => pill(ui, p, PillTone::Idle, "Not connected"),
                    };
                });
                let last = c
                    .last_call
                    .map_or_else(|| "No calls yet".to_owned(), |at| format_hms(at, view.zone));
                ui.label(RichText::new(last).color(p.ink));
                if c.connections > 0 {
                    if widgets::button(ui, theme, "Disconnect", None, Tone::Danger, None).clicked()
                    {
                        actions.push(AiAction::McpDisconnect(c.id));
                    }
                } else {
                    ui.label("");
                }
                ui.end_row();
            }
        });
}

/// What a line of the activity log ended as, with the proposal's state where it made one.
fn result_words(data: &AiData, line: &McpActivity) -> (PillTone, String) {
    match &line.result {
        McpCallResult::Answered => (PillTone::Ok, "Answered".to_owned()),
        McpCallResult::Unsupported => (PillTone::Idle, "Not supported by the backend".to_owned()),
        McpCallResult::Failed => (PillTone::Bad, "Failed".to_owned()),
        McpCallResult::Polled => (PillTone::Idle, "Status read".to_owned()),
        McpCallResult::Refused { reason } => (PillTone::Bad, format!("Refused: {reason}")),
        McpCallResult::RateLimited => (PillTone::Warn, "Over its call budget, refused".to_owned()),
        McpCallResult::TokenCreated => (PillTone::Ok, "Created, shown once".to_owned()),
        McpCallResult::TokenRevoked { disconnected: true } => (
            PillTone::Idle,
            format!("Revoked, {} disconnected", line.client_name),
        ),
        McpCallResult::TokenRevoked {
            disconnected: false,
        } => (PillTone::Idle, "Revoked".to_owned()),
        McpCallResult::Proposed { proposal } => {
            let state = data
                .proposals
                .iter()
                .find(|p| p.id == *proposal)
                .map(|p| &p.state);
            match state {
                None => (PillTone::Idle, "Proposed".to_owned()),
                Some(McpProposalState::Pending | McpProposalState::InReview) => {
                    (PillTone::Warn, "Waiting for you".to_owned())
                }
                Some(McpProposalState::Confirmed { outcome }) => (
                    PillTone::Ok,
                    format!("Confirmed. {}", super::mcp_pane::outcome_words(outcome)),
                ),
                Some(McpProposalState::Declined { .. }) => {
                    (PillTone::Idle, "Declined by you".to_owned())
                }
                Some(McpProposalState::Expired { reason }) => {
                    (PillTone::Idle, format!("Expired: {reason}"))
                }
                Some(McpProposalState::PullRequestDraft { .. }) => (
                    PillTone::Idle,
                    "Kept as a pull request draft (production); never run here".to_owned(),
                ),
            }
        }
    }
}

/// Who did what a line records: the user for a token they created or revoked (the mock's
/// "you"), else the client.
fn who(line: &McpActivity) -> &str {
    match line.result {
        McpCallResult::TokenCreated | McpCallResult::TokenRevoked { .. } => "you",
        McpCallResult::Answered
        | McpCallResult::Unsupported
        | McpCallResult::Failed
        | McpCallResult::Proposed { .. }
        | McpCallResult::Polled
        | McpCallResult::Refused { .. }
        | McpCallResult::RateLimited => &line.client_name,
    }
}

/// The Activity tab's Target column width, in points.
const TARGET_WIDTH: f32 = 200.0;

/// Activity: every call, newest first, with no tokens or values (rule D7).
pub(super) fn activity(ui: &mut Ui, view: &SettingsView<'_>, data: &AiData) {
    let theme = view.theme;
    let p = &theme.palette;
    ui.add_space(8.0);
    muted(
        ui,
        theme,
        "Every call, newest first. Kept in memory until you quit, the last 500. It never holds tokens, Secret values or what a tool returned.",
    );
    ui.add_space(8.0);
    if data.activity.is_empty() {
        muted(ui, theme, "No calls yet.");
        return;
    }
    egui::Grid::new("mcp-activity")
        .num_columns(5)
        .spacing([14.0, 8.0])
        .show(ui, |ui| {
            head(ui, theme, &["Time", "Client", "Tool", "Target", "Result"]);
            for line in &data.activity {
                ui.label(RichText::new(format_hms(line.at, view.zone)).color(p.ink_3));
                ui.label(RichText::new(who(line)).color(p.ink));
                ui.label(RichText::new(&line.tool).monospace().color(p.ink));
                // A column of its own width: a long result beside it never squeezes it.
                ui.vertical(|ui| {
                    ui.set_width(TARGET_WIDTH);
                    ui.add(egui::Label::new(RichText::new(&line.target).color(p.ink)).wrap());
                });
                let (tone, words) = result_words(data, line);
                pill(ui, p, tone, &words);
                ui.end_row();
            }
        });
}
