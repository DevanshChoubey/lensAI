//! Settings > AI tools > CLI tools (decision P7; mock states cli-01 to cli-05): the user's own
//! command-line AI tools, Detect installed (a `PATH` check only), and the add and edit form.

use super::ai::{AiAction, AiData, command_of, command_text};
use super::widgets::{self, Tone, muted, row};
use super::{SettingsScreen, SettingsView};
use crate::screens::notice::{NoticeTone, notice};
use crate::screens::pill::{PillTone, pill};
use crate::shell::format_hms;
use crate::theme::{self, Palette, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use kubecortex_api::AiCliFound;
use kubecortex_core::AiCliTool;
use std::fmt::Write as _;

/// The add or edit form while it is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CliForm {
    /// The tool being edited, or `None` for a new one.
    pub index: Option<usize>,
    /// The name field.
    pub name: String,
    /// The command line field.
    pub command: String,
}

impl CliForm {
    /// The empty form for a new tool.
    pub(crate) fn new_tool() -> Self {
        Self {
            index: None,
            name: String::new(),
            command: String::new(),
        }
    }
}

/// "a", "a and b", "a, b and c".
pub(super) fn join_and(names: &[String]) -> String {
    match names.split_last() {
        None => "No client".to_owned(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// Draws the pane.
#[expect(
    clippy::too_many_lines,
    reason = "the pane top to bottom: intro, notices, list or empty state, form, rows"
)]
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
    ui.add_space(8.0);
    muted(
        ui,
        theme,
        "Your own command-line AI tools. \"Ask in your AI CLI\" on a pod, workload or problem, or in Go to, starts one in a terminal tab with a kubeconfig for one context. KubeCortex AI never downloads, installs or updates a tool.",
    );
    if let Some(note) = &data.cli_note {
        ui.add_space(8.0);
        notice(
            ui,
            theme,
            NoticeTone::Bad,
            "The tools were not saved",
            note,
            |_| {},
        );
    }
    if let Some(found) = data
        .detection
        .as_ref()
        .filter(|_| !data.cli_tools.is_empty())
    {
        let have: Vec<String> = found
            .tools
            .iter()
            .filter(|t| t.path.is_some())
            .map(|t| t.name.clone())
            .collect();
        let missing: Vec<String> = found
            .tools
            .iter()
            .filter(|t| t.path.is_none())
            .map(|t| t.name.clone())
            .collect();
        let mut body = format!(
            "Looked in the {} on PATH for the programs your commands name. Nothing was downloaded, installed or run.",
            match found.searched {
                1 => "1 directory".to_owned(),
                n => format!("{n} directories"),
            }
        );
        if !have.is_empty() {
            _ = write!(
                body,
                " {} {} found.",
                join_and(&have),
                if have.len() == 1 { "was" } else { "were" }
            );
        }
        if !missing.is_empty() {
            _ = write!(
                body,
                " {} {} not.",
                join_and(&missing),
                if missing.len() == 1 { "was" } else { "were" }
            );
        }
        ui.add_space(8.0);
        let title = format!(
            "Checked PATH at {}",
            format_hms(found.checked_at, view.zone)
        );
        notice(ui, theme, NoticeTone::Info, &title, &body, |_| {});
    }
    ui.add_space(8.0);
    if data.cli_tools.is_empty() {
        if screen.cli_form.is_none() {
            empty(ui, theme, screen);
        }
    } else {
        list(ui, view, data, screen, actions);
    }
    if let Some(form) = &mut screen.cli_form {
        let editing = form.index.and_then(|i| data.cli_tools.get(i));
        match form_view(ui, theme, form, editing) {
            Some(FormEnd::Save(tool)) => {
                actions.push(AiAction::CliSave(form.index, tool));
                screen.cli_form = None;
            }
            Some(FormEnd::Cancel) => screen.cli_form = None,
            None => {}
        }
    }
    info_rows(ui, theme);
}

/// The hint under the empty state's buttons (the mock's `.ho-h`).
const DETECT_HINT: &str =
    "Detect looks for the programs your commands name, so it needs a command first.";
/// What pressing Detect with no tools says (the mock's `clidetectnone` toast).
const DETECT_NEEDS_A_TOOL: &str =
    "Add a CLI tool first: Detect looks for the programs your commands name.";

/// The empty state (cli-04): no tools yet, Add a CLI tool.
fn empty(ui: &mut Ui, theme: &Theme, screen: &mut SettingsScreen) {
    let p = &theme.palette;
    Frame::new()
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(24, 22))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(egui_phosphor::regular::TERMINAL).size(26.0).color(p.ink_3));
                ui.label(RichText::new("No CLI tools yet").font(theme::semibold_font(15.0)).color(p.ink));
                ui.label(
                    RichText::new(
                        "Add the command you already use, for example my-ai-cli --flag. KubeCortex AI starts only the commands you enter here.",
                    )
                    .color(p.ink_3),
                );
                ui.add_space(10.0);
                let add = format!("{}  Add a CLI tool", egui_phosphor::regular::PLUS);
                let detect = format!("{}  Detect installed", egui_phosphor::regular::MAGNIFYING_GLASS);
                let pressed = widgets::centred_buttons(
                    ui,
                    theme,
                    &[(&add, Tone::Primary, None), (&detect, Tone::Plain, None)],
                );
                match pressed {
                    Some(0) => screen.cli_form = Some(CliForm::new_tool()),
                    // Detect is not greyed (rule F7): it answers (the mock's `clidetectnone`).
                    Some(1) => screen.cli_detect_asked = true,
                    Some(_) | None => {}
                }
                ui.add_space(6.0);
                let (words, color) = if screen.cli_detect_asked {
                    (DETECT_NEEDS_A_TOOL, p.ink)
                } else {
                    (DETECT_HINT, p.ink_3)
                };
                ui.label(RichText::new(words).size(12.0).color(color));
            });
        });
}

/// The table (cli-01, cli-02): name, command line, on PATH, Edit and Remove.
fn list(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    data: &AiData,
    screen: &mut SettingsScreen,
    actions: &mut Vec<AiAction>,
) {
    let theme = view.theme;
    let p = &theme.palette;
    egui::Grid::new("cli-tools")
        .num_columns(4)
        .spacing([18.0, 10.0])
        .show(ui, |ui| {
            for h in ["Name", "Command line", "On PATH", ""] {
                ui.label(RichText::new(h).size(12.0).color(p.ink_3));
            }
            ui.end_row();
            for (i, tool) in data.cli_tools.iter().enumerate() {
                ui.label(
                    RichText::new(&tool.name)
                        .font(theme::semibold_font(13.0))
                        .color(p.ink),
                );
                ui.scope(|ui| {
                    ui.set_min_width(COMMAND_WIDTH);
                    ui.set_max_width(COMMAND_WIDTH);
                    ui.add(
                        egui::Label::new(
                            RichText::new(command_text(tool)).monospace().color(p.ink),
                        )
                        .wrap(),
                    );
                });
                let found = data
                    .detection
                    .as_ref()
                    .and_then(|d| d.tools.iter().find(|t| t.name == tool.name));
                ui.scope(|ui| {
                    ui.set_min_width(PATH_WIDTH);
                    ui.set_max_width(PATH_WIDTH);
                    on_path(ui, p, found);
                });
                ui.horizontal(|ui| {
                    let edit = format!("{}  Edit", egui_phosphor::regular::PENCIL_SIMPLE);
                    if widgets::button(ui, theme, &edit, None, Tone::Plain, None).clicked() {
                        screen.cli_form = Some(CliForm {
                            index: Some(i),
                            name: tool.name.clone(),
                            command: command_text(tool),
                        });
                    }
                    if widgets::button(ui, theme, "Remove", None, Tone::Danger, None).clicked() {
                        screen.cli_remove = Some(i);
                    }
                });
                ui.end_row();
            }
        });
    if let Some(i) = screen.cli_remove {
        ask_remove(ui, theme, screen, data.cli_tools.get(i), (i, actions));
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let add = format!("{}  Add a CLI tool", egui_phosphor::regular::PLUS);
        if widgets::button(ui, theme, &add, None, Tone::Plain, None).clicked() {
            screen.cli_form = Some(CliForm::new_tool());
        }
        let detect = format!(
            "{}  Detect installed",
            egui_phosphor::regular::MAGNIFYING_GLASS
        );
        if widgets::button(ui, theme, &detect, None, Tone::Plain, None).clicked() {
            actions.push(AiAction::CliDetect);
        }
    });
}

/// "Remove X from the list?": Remove asks first (the mock's `cliremove`: "Remove asks for
/// confirmation, then it leaves the list. Nothing is uninstalled"), in one line under the table.
fn ask_remove(
    ui: &mut Ui,
    theme: &Theme,
    screen: &mut SettingsScreen,
    tool: Option<&AiCliTool>,
    (index, actions): (usize, &mut Vec<AiAction>),
) {
    let Some(tool) = tool else {
        // The list changed under the question.
        screen.cli_remove = None;
        return;
    };
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "Remove {} from the list? Nothing is uninstalled.",
                tool.name
            ))
            .color(theme.palette.ink),
        );
        if widgets::button(ui, theme, "Remove", None, Tone::Danger, None).clicked() {
            actions.push(AiAction::CliRemove(index));
            screen.cli_remove = None;
        }
        if widgets::button(ui, theme, "Cancel", None, Tone::Plain, None).clicked() {
            screen.cli_remove = None;
        }
    });
}

/// How the form was closed.
enum FormEnd {
    Save(AiCliTool),
    Cancel,
}

/// The command line column's width; a long command wraps inside it.
const COMMAND_WIDTH: f32 = 200.0;
/// The On PATH column's width: room for "Not found" whole and a path that wraps.
const PATH_WIDTH: f32 = 230.0;

/// One tool's On PATH cell: not checked, found with where, or not found.
fn on_path(ui: &mut Ui, p: &Palette, found: Option<&AiCliFound>) {
    match found {
        None => {
            ui.label(RichText::new("Not checked").color(p.ink_3));
        }
        Some(t) => match &t.path {
            Some(path) => {
                ui.vertical(|ui| {
                    pill(ui, p, PillTone::Ok, "Found");
                    ui.add(
                        egui::Label::new(
                            RichText::new(path.display().to_string())
                                .monospace()
                                .size(12.0)
                                .color(p.ink_3),
                        )
                        .wrap(),
                    );
                });
            }
            None => {
                pill(ui, p, PillTone::Warn, "Not found");
            }
        },
    }
}

/// The add or edit form (cli-03, cli-05): what closed it, once it was.
fn form_view(
    ui: &mut Ui,
    theme: &Theme,
    form: &mut CliForm,
    editing: Option<&AiCliTool>,
) -> Option<FormEnd> {
    let p = &theme.palette;
    let mut answer = None;
    ui.add_space(10.0);
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title = match editing {
                Some(tool) => format!("Edit {}", tool.name),
                None => "Add a CLI tool".to_owned(),
            };
            ui.label(RichText::new(title).font(theme::semibold_font(13.0)).color(p.ink));
            ui.add_space(6.0);
            ui.label(RichText::new("Name").color(p.ink_2));
            ui.add(egui::TextEdit::singleline(&mut form.name).hint_text("my-ai-cli").desired_width(f32::INFINITY));
            ui.add_space(6.0);
            ui.label(RichText::new("Command line").color(p.ink_2));
            ui.add(
                egui::TextEdit::singleline(&mut form.command)
                    .hint_text("my-ai-cli --flag {prompt}")
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Run as you, in your home folder, with KUBECONFIG set to the scoped file. {prompt} is the starter prompt as one argument; {mcp_config} is a temporary MCP client config for that tab (only when \"Also connect\" is ticked); {context} is the context name. Split at spaces and not run through a shell.",
                )
                .size(12.0)
                .color(p.ink_3),
            );
            ui.add_space(10.0);
            let command = command_of(&form.command);
            let name = form.name.trim().to_owned();
            let off = (name.is_empty() || command.is_empty()).then_some("Enter a name and a command line first.");
            ui.horizontal(|ui| {
                if widgets::button(ui, theme, "Save", None, Tone::Primary, off).clicked() {
                    answer = Some(FormEnd::Save(AiCliTool { name: name.clone(), command: command.clone() }));
                }
                if widgets::button(ui, theme, "Cancel", None, Tone::Plain, None).clicked() {
                    answer = Some(FormEnd::Cancel);
                }
            });
        });
    answer
}

/// The rows under the list: the scoped kubeconfig, the starter prompt, what KubeCortex AI checks.
fn info_rows(ui: &mut Ui, theme: &Theme) {
    ui.add_space(4.0);
    row(
        ui,
        theme,
        "Scoped kubeconfig",
        "Written for each tab.",
        |ui| {
            muted(
                ui,
                theme,
                "A new file in your runtime folder, mode 0600, holding one context, its cluster and its user. For an exec plugin that is the plugin command, not a token it returned; if your kubeconfig stores a token for that user, the file holds it too. Deleted when the tab closes, and when KubeCortex AI quits.",
            );
        },
    );
    row(
        ui,
        theme,
        "Starter prompt",
        "You see and edit it before anything starts.",
        |ui| {
            muted(
                ui,
                theme,
                "Built from what KubeCortex AI reads: the object's status, its recent events and problems about it. Never logs, Secret values, Helm values or terminal text.",
            );
        },
    );
    row(
        ui,
        theme,
        "What KubeCortex AI checks",
        "Shown in every handoff.",
        |ui| {
            muted(
                ui,
                theme,
                "Nothing the tool does. It runs with your own Kubernetes rights, outside KubeCortex AI's confirmation, dry run and Audit. Only proposals it sends through the KubeCortex AI MCP server are confirmed here.",
            );
        },
    );
}
