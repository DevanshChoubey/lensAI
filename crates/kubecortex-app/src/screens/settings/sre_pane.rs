//! Settings > AI tools > SRE agent (Wave 34, slice C; the mock's `srePane`): On or Off with the
//! agent's state, the watched contexts, the triage command with Test, Triage automatically, runs
//! per hour, the detector thresholds this version uses, the mute rules, and where Send to AI goes.
//!
//! Every value is the engine's (`Api::sre_*`, the settings document); the screen reports what was
//! pressed as [`SreSet`] and the app carries it out (rule D1). Not drawn, because nothing in this
//! build does them (rule F7, `docs/plans/wave-34.md`): "Send log lines" (no collector sends any),
//! editable thresholds, and PATH's "Check again" (the triage service reads `PATH` once).
//!
//! provenance: derived: `design/mock/index.html` `srePane` (2026-12-09), with the engine's
//! differences from `docs/plans/wave-34.md`.

use super::sre_words::{self, McpLook};
use super::widgets::{self, Item, Tone, muted, row};
use super::{SettingsScreen, SettingsView};
use crate::screens::pill::{PillTone, pill};
use crate::theme::{self, Theme};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, TextEdit, Ui};
use kubecortex_api::SreAgentStatus;
use kubecortex_api::sre::TriageError;
use kubecortex_api::sre::triage::service::TestReport;
use kubecortex_core::sre::MuteRule;
use kubecortex_core::{ContextId, SreTriageSettings, TriagePreset};
use std::time::SystemTime;

/// What the user changed or asked for on the pane. The app carries it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SreSet {
    /// The agent On (also starts the MCP server when it is off) or Off (the server keeps running).
    On(bool),
    /// Watch a context, or stop watching it.
    Watch(ContextId, bool),
    /// The triage command's preset.
    Preset(TriagePreset),
    /// The ollama preset's model name, as typed.
    Model(String),
    /// The Custom command, split at spaces (run without a shell); choosing it too.
    Custom(Vec<String>),
    /// Triage automatically.
    Auto(bool),
    /// Triage runs per hour (already checked against the settings' range).
    RunsPerHour(u32),
    /// Test: one run of the chosen command on the fixed sample brief.
    Test,
    /// Remove a mute rule.
    Unmute(MuteRule),
}

/// The Test button's run, as the app sees it.
#[derive(Debug, Clone)]
pub(crate) enum TestLook {
    /// Running now.
    Running,
    /// Done at that time, with what came back.
    Done(SystemTime, Result<TestReport, TriageError>),
    /// The app's background work ended before it answered.
    Lost,
}

/// One context the user can tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WatchRow {
    /// The context.
    pub(crate) id: ContextId,
    /// Whether it is protected (production).
    pub(crate) protected: bool,
    /// Whether it is in the app's context list (a watched context may have left it).
    pub(crate) listed: bool,
}

/// What the pane shows this frame, from the engine.
#[derive(Debug, Clone)]
pub(crate) struct SreData {
    /// On, paused or off; watched contexts; Triage automatically.
    pub(crate) status: SreAgentStatus,
    /// The issues list's status line (its lead is the chip's word).
    pub(crate) line: crate::screens::sre::words::Line,
    /// The presets offered: those on `PATH`, then Custom.
    pub(crate) presets: Vec<TriagePreset>,
    /// The thresholds this build runs with.
    pub(crate) thresholds: Vec<(&'static str, String)>,
    /// The mute rules.
    pub(crate) mutes: Vec<MuteRule>,
    /// The last Test, or the one running.
    pub(crate) test: Option<TestLook>,
    /// Why turning the agent on did not start the MCP server, when it did not.
    pub(crate) note: Option<String>,
    /// The MCP server, for the On line.
    pub(crate) mcp: McpLook,
    /// The contexts to tick.
    pub(crate) contexts: Vec<WatchRow>,
}

/// The text fields being edited; `None` shows the saved value.
#[derive(Debug, Default)]
pub(super) struct SreForm {
    custom: Option<String>,
    model: Option<String>,
    runs: Option<String>,
    runs_note: Option<String>,
}

/// Draws the pane.
pub(super) fn show(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    asked: &mut Vec<SreSet>,
) {
    let Some(data) = view.sre else {
        return;
    };
    let theme = view.theme;
    let triage = &view.settings.sre_triage;
    ui.add_space(6.0);
    muted(
        ui,
        theme,
        "Finds problems with detectors that run no model, groups them by cause, and can ask your own AI command whether each one needs a person. It never changes a cluster and never proposes a change; your AI tool does that, through the MCP server, and you confirm.",
    );
    on_off(ui, view, data, asked);
    watched(ui, theme, data, asked);
    row(
        ui,
        theme,
        "Triage command",
        "Asked \"does this need a person now?\" for an issue, and runs Explain more. Use one you have installed and signed in to.",
        |ui| super::sre_triage::command(ui, view, data, &mut screen.sre_form.parts(), asked),
    );
    auto(ui, theme, data, triage, asked);
    runs(ui, theme, triage, &mut screen.sre_form, asked);
    thresholds(ui, theme, data);
    mutes(ui, theme, data, asked);
    let mut connect = false;
    row(ui, theme, "Your AI tool", "Where Send to AI goes.", |ui| {
        muted(
            ui,
            theme,
            "Sent issues wait in the MCP server's outbox for any AI tool you connect.",
        );
        connect = link(ui, theme, "Connect your AI tool");
    });
    if connect {
        screen.open_connect();
    }
}

/// A link-styled button (`.cite`).
pub(super) fn link(ui: &mut Ui, theme: &Theme, words: &str) -> bool {
    let text = RichText::new(words).color(theme.palette.accent).underline();
    ui.add(egui::Button::new(text).frame(false))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// An Off / On segmented control; `Some(on)` when the other side was pressed.
pub(super) fn off_on(ui: &mut Ui, theme: &Theme, on: bool) -> Option<bool> {
    let items = [
        Item {
            label: "Off",
            pressed: !on,
            off: None,
        },
        Item {
            label: "On",
            pressed: on,
            off: None,
        },
    ];
    widgets::seg_items(ui, theme, &items, None).map(|i| i == 1)
}

/// One compact line (never a banner).
pub(super) fn compact(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme.palette.warn)).wrap());
}

fn on_off(ui: &mut Ui, view: &SettingsView<'_>, data: &SreData, asked: &mut Vec<SreSet>) {
    let theme = view.theme;
    let on = data.status.run != kubecortex_api::SreRun::Off;
    row(
        ui,
        theme,
        "SRE agent",
        "Runs while the app is open. If it was on when you quit, it is on again at launch with the same contexts.",
        |ui| {
            ui.horizontal(|ui| {
                if let Some(on) = off_on(ui, theme, on) {
                    asked.push(SreSet::On(on));
                }
                let (word, running) = sre_words::chip(&data.line.lead);
                let tone = if running {
                    PillTone::Ok
                } else {
                    PillTone::Idle
                };
                pill(ui, &theme.palette, tone, word);
            });
            muted(ui, theme, &data.line.full());
            if let Some(line) = sre_words::mcp_line(data.status.run, data.mcp, view.zone) {
                muted(ui, theme, &line);
            }
            if let Some(note) = &data.note {
                compact(ui, theme, note);
            }
        },
    );
}

fn watched(ui: &mut Ui, theme: &Theme, data: &SreData, asked: &mut Vec<SreSet>) {
    let p = &theme.palette;
    row(
        ui,
        theme,
        "Watched contexts",
        "None until you pick. Only these are read in the background.",
        |ui| {
            if data.contexts.is_empty() {
                muted(ui, theme, "No contexts are listed yet.");
            }
            for c in &data.contexts {
                let on = data.status.watched.contains(&c.id);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let name = c.id.as_str();
                    if crate::tick::tick_bare(ui, p, on, &format!("Watch {name}")) {
                        asked.push(SreSet::Watch(c.id.clone(), !on));
                    }
                    ui.label(RichText::new(name).color(p.ink));
                    if c.protected {
                        widgets::badge(
                            ui,
                            theme,
                            &format!("{} protected", egui_phosphor::regular::LOCK_SIMPLE),
                        );
                    }
                    if !c.listed {
                        ui.label(RichText::new("not in the context list now").color(p.ink_3));
                    }
                });
            }
            muted(ui, theme, sre_words::NO_COLLECTOR);
        },
    );
}

fn auto(
    ui: &mut Ui,
    theme: &Theme,
    data: &SreData,
    triage: &SreTriageSettings,
    asked: &mut Vec<SreSet>,
) {
    let on = data.status.triage_automatic;
    row(
        ui,
        theme,
        "Triage automatically",
        "Off until you turn it on.",
        |ui| {
            if let Some(on) = off_on(ui, theme, on) {
                asked.push(SreSet::Auto(on));
            }
            muted(ui, theme, &sre_words::auto_words(on, triage.preset));
            muted(ui, theme, sre_words::BRIEF_HOLDS);
        },
    );
}

fn runs(
    ui: &mut Ui,
    theme: &Theme,
    triage: &SreTriageSettings,
    form: &mut SreForm,
    asked: &mut Vec<SreSet>,
) {
    let hint = sre_words::runs_hint(triage.timeout_secs);
    row(ui, theme, "Triage runs per hour", &hint, |ui| {
        ui.horizontal(|ui| {
            let mut text = form
                .runs
                .clone()
                .unwrap_or_else(|| triage.runs_per_hour.to_string());
            let field = ui.add(
                TextEdit::singleline(&mut text)
                    .desired_width(80.0)
                    .margin(Margin::symmetric(8, 5)),
            );
            if field.changed() {
                form.runs = Some(text.clone());
            }
            if field.lost_focus() && form.runs.is_some() {
                match sre_words::parse_runs(&text) {
                    Ok(n) => {
                        asked.push(SreSet::RunsPerHour(n));
                        form.runs = None;
                        form.runs_note = None;
                    }
                    Err(why) => form.runs_note = Some(why),
                }
            }
            ui.label(
                RichText::new(
                    "Over the limit, issues wait as Not triaged for the next free run. Triage now still runs and counts.",
                )
                .color(theme.palette.ink_3),
            );
        });
        if let Some(note) = &form.runs_note {
            compact(ui, theme, note);
        }
    });
}

fn thresholds(ui: &mut Ui, theme: &Theme, data: &SreData) {
    let p = &theme.palette;
    row(
        ui,
        theme,
        "Detector thresholds",
        "When a reading becomes a finding.",
        |ui| {
            ui.label(
                RichText::new("What this version uses")
                    .font(theme::semibold_font(13.0))
                    .color(p.ink),
            );
            egui::Grid::new("sre-thresholds")
                .num_columns(2)
                .spacing([18.0, 6.0])
                .show(ui, |ui| {
                    for (what, value) in &data.thresholds {
                        ui.label(RichText::new(*what).color(p.ink));
                        ui.label(RichText::new(value).color(p.ink_2));
                        ui.end_row();
                    }
                });
            muted(
                ui,
                theme,
                "They are fixed in this version; changing them is not built.",
            );
        },
    );
}

fn mutes(ui: &mut Ui, theme: &Theme, data: &SreData, asked: &mut Vec<SreSet>) {
    let p = &theme.palette;
    row(
        ui,
        theme,
        "Mute rules",
        "Made with Mute this kind here on an issue: one detector in one namespace or owner.",
        |ui| {
            if data.mutes.is_empty() {
                muted(
                    ui,
                    theme,
                    "No mute rules. Every detector reports everywhere it runs.",
                );
                return;
            }
            egui::Grid::new("sre-mutes")
                .num_columns(3)
                .spacing([18.0, 8.0])
                .show(ui, |ui| {
                    for rule in &data.mutes {
                        ui.label(
                            RichText::new(rule.detector.label())
                                .font(theme::semibold_font(13.0))
                                .color(p.ink),
                        );
                        ui.label(RichText::new(sre_words::mute_place(rule)).color(p.ink_2));
                        if widgets::button(ui, theme, "Remove", None, Tone::Plain, None).clicked() {
                            asked.push(SreSet::Unmute(rule.clone()));
                        }
                        ui.end_row();
                    }
                });
        },
    );
}

/// A bordered box (`.msrc`).
pub(super) fn boxed(ui: &mut Ui, theme: &Theme, inner: impl FnOnce(&mut Ui)) {
    let p = &theme.palette;
    Frame::new()
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            inner(ui);
        });
}

/// The fields the triage command row edits.
pub(super) struct FormParts<'a> {
    pub(super) custom: &'a mut Option<String>,
    pub(super) model: &'a mut Option<String>,
}

impl SreForm {
    /// The triage command row's fields.
    pub(super) fn parts(&mut self) -> FormParts<'_> {
        FormParts {
            custom: &mut self.custom,
            model: &mut self.model,
        }
    }
}
