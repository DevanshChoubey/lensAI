//! "Ask in your AI CLI" from the pod, deployment and Problems panes and from Go to (decision P7):
//! opens the handoff dialog, and on Open in terminal starts the user's tool through
//! `Api::open_ai_cli` in a new AI tab of the dock. A tool that is not on `PATH` gets a tab that
//! says so, with nothing started and nothing written (cli-19).

use super::{Running, current_theme};
use crate::confirm::{ContextChip, HandoffAsk, McpHint};
use crate::dock::AiTab;
use egui::Ui;
use kubecortex_api::{AiCliError, AiCliMcp, AiCliRequest};
use kubecortex_core::{AiCliTool, ContextId, McpIndicator, ObjectRef};

pub(super) use crate::confirm::Handoff;

/// What the handoff is about, for the dialog's About line.
fn about(subject: Option<&ObjectRef>, problem: bool, context: &str) -> String {
    let Some(s) = subject else {
        return format!("Context {context}");
    };
    let ns = s
        .namespace
        .as_deref()
        .map_or_default(|n| format!(" in {n}"));
    if problem {
        return format!("Problem: {}/{}", s.kind.as_str(), s.name);
    }
    format!("{} {}{ns}", s.kind.as_str(), s.name)
}

/// The `$ ...` line of the tab: the command with its placeholders as the tool got them, the
/// prompt cut to 64 characters as the mock shows it.
fn command_line(
    tool: &AiCliTool,
    prompt: &str,
    context: &str,
    mcp: Option<&std::path::Path>,
) -> String {
    let short: String = if prompt.chars().count() > 64 {
        let mut s: String = prompt.chars().take(63).collect();
        s.push('…');
        s
    } else {
        prompt.to_owned()
    };
    tool.command
        .iter()
        .map(|arg| {
            arg.replace("{prompt}", &format!("\"{short}\""))
                .replace("{context}", context)
                .replace(
                    "{mcp_config}",
                    &mcp.map_or_default(|p| p.display().to_string()),
                )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Running {
    /// Opens the handoff dialog about `subject` (a pod, a deployment, a problem's object) on the
    /// open context, or about the context itself.
    pub(super) fn open_handoff(&mut self, subject: Option<&ObjectRef>, problem: bool) {
        let Some(context) = self.current.clone() else {
            return;
        };
        if self.confirm.is_open() || self.ai.handoff.is_some() {
            return;
        }
        let views = self.context_views();
        let view = views.iter().find(|v| v.id == context);
        let chip = ContextChip {
            name: view.map_or_else(|| context.as_str().to_owned(), |v| v.name.clone()),
            color: view.map_or(egui::Color32::GRAY, |v| v.color),
        };
        let protected = self.protected.contains(&context);
        let about = about(subject, problem, &chip.name);
        let tools = self.api.ai_cli_tools();
        self.ai.handoff = Some(Handoff::open(
            &self.api,
            (context, chip, protected),
            subject,
            about,
            tools,
        ));
    }

    /// What Go to's "Ask in your AI CLI (current object)" is about: the open pod detail, else the
    /// selected pod, else the context itself.
    pub(super) fn ai_subject(&self) -> Option<ObjectRef> {
        self.shell_subject()
    }

    /// Whether the handoff dialog is on screen (a modal).
    pub(super) fn handoff_open(&self) -> bool {
        self.ai.handoff.is_some()
    }

    fn mcp_hint(&self, context: &ContextId) -> McpHint {
        match self.api.mcp_indicator() {
            McpIndicator::Listening { .. } if self.api.mcp_exposed().contains(context) => {
                McpHint::Exposed
            }
            McpIndicator::Listening { .. } => McpHint::NotExposed,
            McpIndicator::Off | McpIndicator::Failed { .. } => McpHint::Off,
        }
    }

    /// Draws the handoff dialog and carries out what it asked.
    pub(super) fn handoff_step(&mut self, ui: &Ui) {
        let Some(dialog) = &self.ai.handoff else {
            return;
        };
        // A dialog for a context that is no longer open is dropped (rule A5).
        if self.current.as_ref() != Some(dialog.context()) {
            self.ai.handoff = None;
            return;
        }
        let hint = self.mcp_hint(dialog.context());
        let theme = current_theme(ui);
        let Some(dialog) = self.ai.handoff.as_mut() else {
            return;
        };
        match dialog.show(ui.ctx(), &theme, hint) {
            None => {}
            Some(HandoffAsk::Close) => self.ai.handoff = None,
            Some(HandoffAsk::AddTool) => {
                self.ai.handoff = None;
                self.add_cli_tool();
            }
            Some(HandoffAsk::McpSettings) => {
                self.ai.handoff = None;
                self.open_mcp_settings();
            }
            Some(HandoffAsk::Launch) => {
                if let Some(dialog) = self.ai.handoff.take() {
                    self.launch(&dialog);
                }
            }
        }
    }

    /// Open in terminal: the engine checks production, `PATH` and the context, then writes the
    /// scoped kubeconfig and starts the tool.
    fn launch(&mut self, dialog: &Handoff) {
        let Some(tool) = dialog.tool().cloned() else {
            return;
        };
        let now = self.clock.now();
        let context = dialog.context().clone();
        let prompt = dialog.prompt();
        let request = AiCliRequest {
            tool: tool.clone(),
            context: context.clone(),
            prompt: prompt.clone(),
            mcp: dialog.connect_mcp().then(|| AiCliMcp {
                bridge: super::ai_tools::bridge_path(),
            }),
        };
        let size = self.w5.dock.size();
        match self.api.open_ai_cli(&request, size) {
            Ok(opened) => {
                let command =
                    command_line(&tool, &prompt, context.as_str(), opened.files.mcp_config());
                let ai = AiTab {
                    tool: tool.name.clone(),
                    command,
                    started: now,
                    files: Some(opened.files),
                    missing: None,
                };
                self.w5.dock.add_ai(opened.session, ai, now);
                self.confirm.toast(
                    format!(
                        "Started {} in a new terminal tab on {}",
                        tool.name,
                        context.as_str()
                    ),
                    now,
                );
            }
            Err(error @ AiCliError::CommandNotFound { .. }) => {
                let AiCliError::CommandNotFound { program, searched } = &error else {
                    return;
                };
                let session = self.api.ai_cli_not_started(&context, &tool.name, &error);
                let ai = AiTab {
                    tool: tool.name.clone(),
                    command: tool.command.join(" "),
                    started: now,
                    files: None,
                    missing: Some((program.clone(), *searched)),
                };
                self.w5.dock.add_ai(session, ai, now);
                self.confirm.toast(
                    format!("{} was not found on PATH. Nothing was started", tool.name),
                    now,
                );
            }
            Err(error) => {
                self.confirm
                    .toast(format!("{} was not started: {error}", tool.name), now);
            }
        }
    }
}
