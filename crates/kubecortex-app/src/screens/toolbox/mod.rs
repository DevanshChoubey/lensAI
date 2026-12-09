//! The Toolbox screen (`SCREENS.toolbox` in `design/mock/index.html`, Wave 36, rule F7): two
//! panels, "Command-line tools" and "Auth plugins your kubeconfigs use".
//!
//! - Every row is what the machine said (`Api::toolbox_report`, rule C5): where kubectl and helm
//!   are found and the version kubectl or helm print, and which program each kubeconfig's exec
//!   auth names and whether it is found. Nothing here runs an auth plugin, so no row says
//!   "session expired" or "working" (the mock's rows do; the app cannot know that without running
//!   the plugin, which would be a side effect) and none has a Sign in button.
//! - Install is one explicit click (rule D6), only on a tool that is not found. It downloads from
//!   the vendor, checks the vendor's SHA-256 and only then places the file; a failure is one
//!   compact line under the panel with its reason, and nothing was placed.
//! - The screen starts its own reads and polls them while it is drawn; closing it drops them.

#![expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]

use super::Feeds;
use super::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use crate::theme;
use egui::{Button, Frame, Grid, Margin, RichText, ScrollArea, Stroke, Ui, WidgetInfo, WidgetType};
use kubecortex_api::{Found, Installed, Ticket, TicketPoll, Tool, ToolboxError, ToolboxReport};

/// What the screen remembers between frames.
#[derive(Default)]
pub(crate) struct State {
    report: Option<ToolboxReport>,
    read: Option<Ticket<ToolboxReport>>,
    install: Option<(Tool, Ticket<Result<Installed, ToolboxError>>)>,
    /// What the last install said, until the next one starts.
    last: Option<Result<Installed, (Tool, String)>>,
    /// Read again once the install in flight is done.
    again: bool,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("report", &self.report)
            .field("reading", &self.read.is_some())
            .field("installing", &self.install.as_ref().map(|(tool, _)| tool))
            .finish_non_exhaustive()
    }
}

/// A copy keeps what was read and forgets the requests in flight (a ticket has one owner), so a
/// copy of the screens asks again rather than sharing an answer.
impl Clone for State {
    fn clone(&self) -> Self {
        Self {
            report: self.report.clone(),
            ..Self::default()
        }
    }
}

impl State {
    /// Forgets what was read (a context switch, or leaving the screen).
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    fn poll(&mut self) {
        if let Some(ticket) = &mut self.read {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(report) => {
                    self.report = Some(report);
                    self.read = None;
                }
                TicketPoll::Lost => self.read = None,
            }
        }
        if let Some((tool, ticket)) = &mut self.install {
            let tool = *tool;
            let answer = match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(answer) => Some(answer.map_err(|e| (tool, e.to_string()))),
                TicketPoll::Lost => Some(Err((
                    tool,
                    "the install stopped before it finished".to_owned(),
                ))),
            };
            if let Some(answer) = answer {
                self.install = None;
                self.last = Some(answer);
                self.again = true;
            }
        }
    }
}

/// Draws the Toolbox body.
pub(crate) fn show(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut State, feeds: &Feeds<'_>) {
    state.poll();
    if state.again && state.read.is_none() {
        state.again = false;
        state.read = Some(feeds.api.toolbox_report());
    }
    if state.report.is_none() && state.read.is_none() {
        state.read = Some(feeds.api.toolbox_report());
    }
    let theme = ctx.theme;
    ui.add_space(8.0);
    let mut asked = Asked::default();
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let Some(report) = state.report.as_ref() else {
                let note = "Reading the tools on this machine\u{2026}";
                ui.label(RichText::new(note).color(theme.palette.ink_2));
                return;
            };
            let busy = state.install.as_ref().map(|(tool, _)| *tool);
            let half = ((ui.available_width() - 16.0) / 2.0).max(280.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                panel(ui, &theme, half, "Command-line tools", |ui| {
                    tools(ui, &theme, report, busy, state.last.as_ref(), &mut asked);
                });
                panel(
                    ui,
                    &theme,
                    half,
                    "Auth plugins your kubeconfigs use",
                    |ui| {
                        plugins(ui, &theme, report);
                    },
                );
            });
        });
    if let Some(tool) = asked.install {
        state.last = None;
        state.install = Some((tool, feeds.api.toolbox_install(tool)));
    }
    if asked.check && state.read.is_none() {
        state.read = Some(feeds.api.toolbox_report());
    }
    if state.read.is_some() || state.install.is_some() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
}

/// What a click asked for this frame.
#[derive(Default)]
struct Asked {
    install: Option<Tool>,
    check: bool,
}

/// The first panel: a row per tool, Check again, and what the last install said.
fn tools(
    ui: &mut Ui,
    theme: &theme::Theme,
    report: &ToolboxReport,
    busy: Option<Tool>,
    last: Option<&Result<Installed, (Tool, String)>>,
    asked: &mut Asked,
) {
    let p = theme.palette;
    Grid::new("toolbox-tools")
        .num_columns(4)
        .spacing([14.0, 8.0])
        .show(ui, |ui| {
            for row in &report.tools {
                let name = row.tool.name();
                ui.label(
                    RichText::new(name)
                        .font(theme::semibold_font(13.0))
                        .color(p.ink),
                );
                ui.label(RichText::new(version_text(&row.found)).color(p.ink_2));
                status(ui, &p, &row.found, TOOL_MISSING);
                if matches!(row.found, Found::Missing) {
                    if install_button(ui, row.tool, busy) {
                        asked.install = Some(row.tool);
                    }
                } else {
                    ui.label("");
                }
                ui.end_row();
            }
        });
    ui.add_space(8.0);
    if ui.button("Check again").clicked() {
        asked.check = true;
    }
    match last {
        Some(Ok(done)) => {
            ui.add_space(6.0);
            let said = format!(
                "Installed {} {} at {}.",
                done.tool.name(),
                done.version,
                done.path
            );
            ui.label(RichText::new(said).color(p.ink_2));
        }
        Some(Err((tool, why))) => {
            ui.add_space(6.0);
            let said = format!(
                "Could not install {}: {why}. Nothing was placed.",
                tool.name()
            );
            ui.label(RichText::new(said).color(p.bad));
        }
        None => {}
    }
}

/// The Install button of a missing tool; true when it was pressed.
fn install_button(ui: &mut Ui, tool: Tool, busy: Option<Tool>) -> bool {
    let name = tool.name();
    let text = if busy == Some(tool) {
        "Installing\u{2026}"
    } else {
        "Install"
    };
    let button = ui.add_enabled(busy.is_none(), Button::new(text));
    button.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            busy.is_none(),
            format!("Install {name}"),
        )
    });
    button
        .on_hover_text(format!(
            "Downloads {name} from its vendor and checks the vendor's SHA-256 before it places the file in your KubeCortex AI bin folder"
        ))
        .clicked()
}

/// The second panel: a row per program the kubeconfigs name, and the notes.
fn plugins(ui: &mut Ui, theme: &theme::Theme, report: &ToolboxReport) {
    let p = theme.palette;
    if report.plugins.is_empty() {
        ui.label(RichText::new("No kubeconfig names an auth plugin.").color(p.ink_2));
    }
    Grid::new("toolbox-plugins")
        .num_columns(3)
        .spacing([14.0, 8.0])
        .show(ui, |ui| {
            for row in &report.plugins {
                ui.label(
                    RichText::new(&row.command)
                        .font(theme::semibold_font(13.0))
                        .color(p.ink),
                );
                ui.label(RichText::new(row.contexts.join(", ")).color(p.ink_2));
                status(ui, &p, &row.found, PLUGIN_MISSING);
                ui.end_row();
            }
        });
    ui.add_space(8.0);
    ui.label(
        RichText::new(
            "The app runs these plugins as your kubeconfig says, and never stores what they return. This list only says whether each program is found; it does not run them.",
        )
        .color(p.ink_3),
    );
    if report.unreadable > 0 {
        ui.add_space(4.0);
        let said = format!(
            "{} kubeconfig file(s) could not be read, so this list may be short.",
            report.unreadable
        );
        ui.label(RichText::new(said).color(p.ink_3));
    }
}

/// What a missing tool and a missing plugin are called: a tool KubeCortex AI can install is
/// "Not installed"; a plugin a kubeconfig needs and the machine lacks is "Not found".
const TOOL_MISSING: (&str, PillTone) = ("Not installed", PillTone::Idle);
const PLUGIN_MISSING: (&str, PillTone) = ("Not found", PillTone::Bad);

fn version_text(found: &Found) -> String {
    match found {
        Found::OnPath { version, .. } => version.clone().unwrap_or_default(),
        Found::NotOnAppPath { .. } | Found::Missing => String::new(),
    }
}

fn status(ui: &mut Ui, p: &theme::Palette, found: &Found, missing: (&str, PillTone)) {
    // A pill's label truncates to the room it is given, so a grid cell is given enough.
    let response = ui
        .scope(|ui| {
            ui.set_min_width(190.0);
            match found {
                Found::OnPath { .. } => pill(ui, p, PillTone::Ok, "On PATH"),
                Found::NotOnAppPath { .. } => {
                    pill(ui, p, PillTone::Warn, "Found, not on the app's PATH")
                }
                Found::Missing => pill(ui, p, missing.1, missing.0),
            }
        })
        .inner;
    match found {
        Found::OnPath { path, .. } | Found::NotOnAppPath { path } => {
            response.on_hover_text(path.as_str());
        }
        Found::Missing => {}
    }
}

fn panel(ui: &mut Ui, theme: &theme::Theme, width: f32, title: &str, body: impl FnOnce(&mut Ui)) {
    let p = theme.palette;
    Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(10)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(width - 30.0);
            // The panels sit side by side, so the layout in here is horizontal; each panel's own
            // content runs top to bottom.
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold_font(15.0))
                        .color(p.ink),
                );
                ui.add_space(10.0);
                body(ui);
            });
        });
}
