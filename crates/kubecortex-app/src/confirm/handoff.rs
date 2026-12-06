//! The "Ask in your AI CLI" dialog (decision P7; the mock's `drawHandoff`, states cli-10 to cli-17):
//! which of the user's tools, the context, what it is about, the scoped kubeconfig, the starter
//! prompt the user sees and edits, "Also connect the KubeCortex AI MCP server", and the warning that the
//! tool runs with the user's own rights.
//!
//! The dialog starts nothing itself: Open in terminal hands the choice to the app, which calls
//! `Api::open_ai_cli`. It never starts the MCP server. On a protected (production) context it
//! offers nothing (rule A11), and with no tool set up it offers only "Add a CLI tool".

use super::ContextChip;
use super::form::{self, Do, Look};
use super::view::{Tone, Words, notice};
use crate::screens::settings::widgets::dropdown;
use crate::theme::Theme;
use egui::{Context, CornerRadius, Frame, Grid, Margin, RichText, Stroke, Ui, vec2};
use kubecortex_api::{Api, Ticket, TicketPoll};
use kubecortex_core::{AiCliTool, ContextId, ObjectRef};

/// How tall the starter prompt may grow before it scrolls: four rows and their padding.
const PROMPT_HEIGHT: f32 = 96.0;

/// Why the handoff is not offered on a protected context (the mock's `PROD_AI`; rule A11).
pub const PROD_AI: &str = "Not offered on production: your AI CLI runs with your own rights, and production changes are PR-only.";
/// The reason alone, under a notice whose heading already says "Not offered on production".
pub const PROD_AI_WHY: &str =
    "Your AI CLI runs with your own rights, and production changes are PR-only.";

/// What the dialog asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoffAsk {
    /// Open in terminal.
    Launch,
    /// Cancel, Close or Esc.
    Close,
    /// "Add a CLI tool": Settings > CLI tools with the form open.
    AddTool,
    /// "Open MCP server settings".
    McpSettings,
}

/// Where the MCP server stands for the "Also connect" line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpHint {
    /// Off: the box is disabled; this dialog never starts it.
    Off,
    /// Running, but the context is not exposed to clients.
    NotExposed,
    /// Running, and the context is exposed.
    Exposed,
}

/// The open dialog.
pub struct Handoff {
    context: ContextId,
    chip: ContextChip,
    protected: bool,
    about: String,
    tools: Vec<AiCliTool>,
    tool: usize,
    use_prompt: bool,
    prompt: String,
    starter: Option<Ticket<String>>,
    mcp: bool,
}

impl Handoff {
    /// The dialog for `subject` on `context` (`None` for the context itself, from Go to). The
    /// starter prompt is read from what KubeCortex AI shows; nothing is read on a protected context or
    /// with no tool set up, where nothing would start.
    pub fn open(
        api: &Api,
        (context, chip, protected): (ContextId, ContextChip, bool),
        subject: Option<&ObjectRef>,
        about: String,
        tools: Vec<AiCliTool>,
    ) -> Self {
        let starter = subject
            .filter(|_| !protected && !tools.is_empty())
            .map(|s| api.ai_cli_starter(s));
        Self {
            context,
            chip,
            protected,
            about,
            tools,
            tool: 0,
            use_prompt: true,
            prompt: String::new(),
            starter,
            mcp: false,
        }
    }

    /// The context it is for.
    pub fn context(&self) -> &ContextId {
        &self.context
    }

    /// The chosen tool.
    pub fn tool(&self) -> Option<&AiCliTool> {
        self.tools.get(self.tool)
    }

    /// The prompt to pass as `{prompt}`: empty when "Starter prompt" is unticked.
    pub fn prompt(&self) -> String {
        if self.use_prompt {
            self.prompt.clone()
        } else {
            String::new()
        }
    }

    /// Whether "Also connect the KubeCortex AI MCP server" is ticked.
    pub fn connect_mcp(&self) -> bool {
        self.mcp
    }

    /// Whether the starter prompt is still being read; the dialog grows when it arrives.
    #[cfg(all(test, unix))]
    pub(crate) fn reading(&self) -> bool {
        self.starter.is_some()
    }

    fn poll(&mut self, ctx: &Context) {
        let Some(ticket) = &mut self.starter else {
            return;
        };
        match ticket.poll() {
            TicketPoll::Pending => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            TicketPoll::Ready(text) => {
                self.starter = None;
                if self.prompt.is_empty() {
                    self.prompt = text;
                }
            }
            TicketPoll::Lost => self.starter = None,
        }
    }

    /// Polls the starter prompt and draws one frame.
    pub fn show(&mut self, ctx: &Context, theme: &Theme, hint: McpHint) -> Option<HandoffAsk> {
        self.poll(ctx);
        if self.tools.is_empty() {
            return self.show_empty(ctx, theme);
        }
        if self.protected {
            return self.show_protected(ctx, theme);
        }
        if hint == McpHint::Off {
            self.mcp = false;
        }
        let words = Words {
            title: "Ask in your AI CLI".to_owned(),
            subtitle: "Starts your own tool in a terminal tab. KubeCortex AI gives it a kubeconfig and, if you want, a starter prompt.".to_owned(),
            tone: Tone::Info,
            banner: None,
        };
        let open = format!(
            "{}  Open in terminal",
            egui_phosphor::regular::TERMINAL_WINDOW
        );
        let buttons = [
            Do {
                words: &open,
                look: Look::Go,
                on: true,
                does: HandoffAsk::Launch,
            },
            Do {
                words: "Cancel  Esc",
                look: Look::Plain,
                on: true,
                does: HandoffAsk::Close,
            },
        ];
        let mut asked = None;
        let pressed = form::show(
            ctx,
            theme,
            ("ai-handoff", &words),
            (&buttons, Some(HandoffAsk::Close)),
            |ui| {
                self.body(ui, theme, hint, &mut asked);
                false
            },
        );
        asked.or(pressed)
    }

    fn body(&mut self, ui: &mut Ui, theme: &Theme, hint: McpHint, asked: &mut Option<HandoffAsk>) {
        let p = theme.palette;
        let name = self.chip.name.clone();
        let labels: Vec<String> = self
            .tools
            .iter()
            .map(|t| format!("{}: {}", t.name, t.command.join(" ")))
            .collect();
        let options: Vec<&str> = labels.iter().map(String::as_str).collect();
        target_box(ui, theme, |ui| {
            row_label(ui, theme, "Tool");
            if let Some(i) = dropdown(ui, theme, "Tool", self.tool, &options) {
                self.tool = i;
            }
            ui.end_row();
            context_row(ui, theme, &self.chip, false);
            row_label(ui, theme, "About");
            ui.add(egui::Label::new(RichText::new(&self.about).color(p.ink)).wrap());
            ui.end_row();
            row_label(ui, theme, "Kubeconfig");
            ui.vertical(|ui| {
                ui.label(RichText::new("A new file in your runtime folder").color(p.ink));
                form::hint(
                    ui,
                    theme,
                    &format!("Mode 0600, only the context {name}. Deleted when the tab closes."),
                );
            });
            ui.end_row();
        });
        self.prompt_box(ui, theme);
        self.mcp_box(ui, theme, hint, asked);
        let tool = self
            .tool()
            .map_or("The tool", |t| t.name.as_str())
            .to_owned();
        notice(
            ui,
            theme,
            Tone::Warn,
            &[
                format!("{tool} runs with your own Kubernetes rights"),
                format!(
                    "It can do anything your kubeconfig user can do on {name}. What it does happens outside KubeCortex AI's confirmation: no dry run, no typed name, no Audit entry. KubeCortex AI does not check its actions. Only proposals it sends through the KubeCortex AI MCP server are confirmed here."
                ),
            ],
        );
    }

    /// "Starter prompt": the box, the field and where the words come from.
    fn prompt_box(&mut self, ui: &mut Ui, theme: &Theme) {
        let p = theme.palette;
        if crate::tick::tick(ui, &p, self.use_prompt, "Starter prompt") {
            self.use_prompt = !self.use_prompt;
        }
        let edit = egui::TextEdit::multiline(&mut self.prompt)
            .desired_rows(4)
            .desired_width(f32::INFINITY)
            .hint_text(if self.starter.is_some() {
                "Reading what KubeCortex AI shows..."
            } else {
                ""
            });
        // The mock's `rows="4"` textarea: four rows high, the rest scrolls, so a long prompt
        // never pushes the dialog's buttons off the window.
        egui::ScrollArea::vertical()
            .id_salt("handoff-prompt")
            .max_height(PROMPT_HEIGHT)
            .show(ui, |ui| {
                ui.add_enabled(self.use_prompt, edit);
            });
        form::hint(
            ui,
            theme,
            "Built from what KubeCortex AI shows. No logs, Secret values, Helm values or terminal text. Passed as {prompt}; edit it as you like.",
        );
    }

    /// "Also connect the KubeCortex AI MCP server" and the line under it, by the server's state.
    fn mcp_box(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        hint: McpHint,
        asked: &mut Option<HandoffAsk>,
    ) {
        let p = theme.palette;
        let name = self.chip.name.clone();
        let mut flip = false;
        ui.add_enabled_ui(hint != McpHint::Off, |ui| {
            flip = crate::tick::tick(
                ui,
                &p,
                self.mcp,
                "Also connect the KubeCortex AI MCP server",
            );
        });
        if flip {
            self.mcp = !self.mcp;
        }
        match hint {
            McpHint::Exposed => form::hint(
                ui,
                theme,
                "The tool gets a token for this tab only, passed as {mcp_config}, and reads what you exposed. What it proposes through MCP comes back here for your confirmation. The token is revoked when the tab closes.",
            ),
            McpHint::NotExposed => form::hint(
                ui,
                theme,
                &format!(
                    "{name} is not exposed to MCP clients, so the tool could not read it through KubeCortex AI. Expose it in MCP server settings first."
                ),
            ),
            McpHint::Off => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(
                        RichText::new("The MCP server is off. This dialog never starts it.")
                            .size(12.0)
                            .color(p.ink_3),
                    );
                    if ui
                        .link(RichText::new("Open MCP server settings").size(12.0))
                        .clicked()
                    {
                        *asked = Some(HandoffAsk::McpSettings);
                    }
                });
            }
        }
    }

    /// No tool set up (cli-16): Add a CLI tool.
    fn show_empty(&self, ctx: &Context, theme: &Theme) -> Option<HandoffAsk> {
        let words = Words {
            title: "Ask in your AI CLI".to_owned(),
            subtitle: self.about.clone(),
            tone: Tone::Info,
            banner: None,
        };
        let buttons = [Do {
            words: "Cancel  Esc",
            look: Look::Plain,
            on: true,
            does: HandoffAsk::Close,
        }];
        let mut asked = None;
        let pressed = form::show(
            ctx,
            theme,
            ("ai-handoff", &words),
            (&buttons, Some(HandoffAsk::Close)),
            |ui| {
                let p = theme.palette;
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                    ui.label(RichText::new(egui_phosphor::regular::TERMINAL).size(26.0).color(p.ink_3));
                    ui.label(RichText::new("No CLI tool is set up").font(crate::theme::semibold_font(15.0)).color(p.ink));
                    ui.add(
                        egui::Label::new(
                            RichText::new("Add the command you already use, for example my-ai-cli --flag. KubeCortex AI starts only commands you enter, and never downloads one.")
                                .color(p.ink_3),
                        )
                        .wrap(),
                    );
                    let add = format!("{}  Add a CLI tool", egui_phosphor::regular::PLUS);
                    let button = egui::Button::new(RichText::new(add).color(p.accent_ink))
                        .fill(p.accent)
                        .stroke(Stroke::new(1.0, p.accent))
                        .corner_radius(CornerRadius::same(theme.radii.m))
                        .min_size(vec2(0.0, theme.spacing.control_height));
                    if ui.add(button).clicked() {
                        asked = Some(HandoffAsk::AddTool);
                    }
                });
                false
            },
        );
        asked.or(pressed)
    }

    /// A protected context (cli-14, cli-15): not offered, with the reason (rule A11).
    fn show_protected(&self, ctx: &Context, theme: &Theme) -> Option<HandoffAsk> {
        let words = Words {
            title: "Ask in your AI CLI".to_owned(),
            subtitle: format!("{} is protected: production.", self.chip.name),
            tone: Tone::Warn,
            banner: None,
        };
        let ask = format!("{}  Ask in AI CLI", egui_phosphor::regular::ROBOT);
        let buttons = [
            Do {
                words: &ask,
                look: Look::Go,
                on: false,
                does: HandoffAsk::Launch,
            },
            Do {
                words: "Close  Esc",
                look: Look::Plain,
                on: true,
                does: HandoffAsk::Close,
            },
        ];
        form::show(
            ctx,
            theme,
            ("ai-handoff", &words),
            (&buttons, Some(HandoffAsk::Close)),
            |ui| {
                let p = theme.palette;
                target_box(ui, theme, |ui| {
                    context_row(ui, theme, &self.chip, true);
                    row_label(ui, theme, "About");
                    ui.add(egui::Label::new(RichText::new(&self.about).color(p.ink)).wrap());
                    ui.end_row();
                });
                notice(
                    ui,
                    theme,
                    Tone::Bad,
                    &[
                        "Not offered on production".to_owned(),
                        PROD_AI_WHY.to_owned(),
                    ],
                );
                false
            },
        )
    }
}

fn target_box(ui: &mut Ui, theme: &Theme, rows: impl FnOnce(&mut Ui)) {
    let p = theme.palette;
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            Grid::new("ai-handoff-target")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, rows);
        });
}

fn row_label(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add_sized(
        vec2(96.0, 18.0),
        egui::Label::new(RichText::new(text).color(theme.palette.ink_3)),
    );
}

fn context_row(ui: &mut Ui, theme: &Theme, chip: &ContextChip, protected: bool) {
    let p = theme.palette;
    row_label(ui, theme, "Context");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(2), chip.color);
        ui.label(RichText::new(&chip.name).strong().color(p.ink));
        if protected {
            crate::screens::settings::widgets::badge(ui, theme, "protected");
        }
    });
    ui.end_row();
}
