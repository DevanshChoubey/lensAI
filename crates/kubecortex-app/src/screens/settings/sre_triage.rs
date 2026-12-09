//! The Triage command row of Settings > SRE agent: a radio per offered preset with the engine's
//! command line and what the command can see (`TriagePreset::sees`, the owner's words), the
//! ollama model and Custom fields, which presets were not found, Test and its result, and how a
//! run is contained.
//!
//! provenance: derived: `design/mock/index.html` `srePane` and `sretest` (2026-12-09); the
//! containment sentence reworded to the engine (`command::BASE_ENV`) and the owner decision of
//! 2026-12-09 (runs with the home folder).

use super::SettingsView;
use super::sre_pane::{FormParts, SreData, SreSet, TestLook, boxed, compact};
use super::sre_words::{self, CardTone};
use super::widgets::{self, Tone, muted};
use crate::screens::pill::{PillTone, pill};
use crate::theme;
use egui::{Margin, RichText, TextEdit, Ui};
use kubecortex_core::{SettingValue, TriagePreset};

/// The row's control.
pub(super) fn command(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    data: &SreData,
    form: &mut FormParts<'_>,
    asked: &mut Vec<SreSet>,
) {
    let theme = view.theme;
    let triage = &view.settings.sre_triage;
    for preset in &data.presets {
        preset_row(ui, view, *preset, form, asked);
    }
    if let Some(chosen) = triage.preset.filter(|p| !data.presets.contains(p)) {
        compact(
            ui,
            theme,
            &format!(
                "{} is chosen but was not found on PATH, so triage cannot run it. Choose another.",
                chosen.label()
            ),
        );
    }
    if let Some(line) = sre_words::not_offered(&data.presets) {
        muted(ui, theme, &line);
    }
    ui.horizontal(|ui| {
        // While a test runs the press does nothing more: the running card below says so.
        let label = format!("{}  Test", egui_phosphor::regular::PLAY);
        if widgets::button(ui, theme, &label, None, Tone::Plain, None).clicked() {
            asked.push(SreSet::Test);
        }
    });
    ui.add(
        egui::Label::new(
            RichText::new(
                "Test runs it once on a fixed sample brief, not on your clusters, and shows what came back.",
            )
            .size(12.0)
            .color(theme.palette.ink_3),
        )
        .wrap(),
    );
    test_result(ui, view, data, asked);
    muted(ui, theme, sre_words::CONTAINMENT);
}

fn preset_row(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    preset: TriagePreset,
    form: &mut FormParts<'_>,
    asked: &mut Vec<SreSet>,
) {
    let theme = view.theme;
    let p = &theme.palette;
    let triage = &view.settings.sre_triage;
    let chosen = triage.preset == Some(preset);
    if ui
        .add(egui::RadioButton::new(chosen, preset.label()))
        .clicked()
        && !chosen
    {
        asked.push(SreSet::Preset(preset));
    }
    ui.horizontal(|ui| {
        ui.add_space(24.0);
        ui.vertical(|ui| {
            if let Some(line) = sre_words::preset_line(preset, triage.model.as_deref()) {
                ui.add(
                    egui::Label::new(RichText::new(line).monospace().size(12.0).color(p.ink_3))
                        .wrap(),
                );
            }
            match preset {
                TriagePreset::Ollama => model_field(ui, view, form, asked),
                TriagePreset::Custom => custom_field(ui, view, form, asked),
                TriagePreset::ClaudeCode | TriagePreset::Codex | TriagePreset::Gemini => {}
            }
            ui.add(egui::Label::new(RichText::new(preset.sees()).size(12.0).color(p.ink_3)).wrap());
        });
    });
}

fn model_field(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    form: &mut FormParts<'_>,
    asked: &mut Vec<SreSet>,
) {
    let saved = view.settings.sre_triage.model.clone().unwrap_or_default();
    let mut text = form.model.clone().unwrap_or(saved);
    ui.horizontal(|ui| {
        let label = ui.label(RichText::new("Model").color(view.theme.palette.ink_2));
        let field = ui
            .add(
                TextEdit::singleline(&mut text)
                    .hint_text("the model name ollama runs")
                    .desired_width(220.0)
                    .margin(Margin::symmetric(8, 5)),
            )
            .labelled_by(label.id);
        if field.changed() {
            *form.model = Some(text.clone());
        }
        if field.lost_focus() && form.model.is_some() {
            asked.push(SreSet::Model(text.trim().to_owned()));
            *form.model = None;
        }
    });
}

fn custom_field(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    form: &mut FormParts<'_>,
    asked: &mut Vec<SreSet>,
) {
    let theme = view.theme;
    let saved = view.settings.sre_triage.custom_command.join(" ");
    let mut text = form.custom.clone().unwrap_or(saved);
    ui.horizontal(|ui| {
        let label = ui.label(RichText::new("Command").color(theme.palette.ink_2));
        let field = ui
            .add(
                TextEdit::singleline(&mut text)
                    .hint_text("reads the brief on stdin")
                    .desired_width(320.0)
                    .margin(Margin::symmetric(8, 5)),
            )
            .labelled_by(label.id);
        if field.changed() {
            *form.custom = Some(text.clone());
        }
        if field.lost_focus() && form.custom.is_some() {
            asked.push(SreSet::Custom(sre_words::custom_words(&text)));
            *form.custom = None;
        }
    });
    ui.label(
        RichText::new(
            "Split at spaces and run without a shell: no quoting, no variables, no pipes.",
        )
        .size(12.0)
        .color(theme.palette.ink_3),
    );
}

fn test_result(ui: &mut Ui, view: &SettingsView<'_>, data: &SreData, asked: &mut Vec<SreSet>) {
    let theme = view.theme;
    let p = &theme.palette;
    match &data.test {
        None => {}
        Some(TestLook::Lost) => compact(
            ui,
            theme,
            "The test was lost: the app's background work ended before it answered.",
        ),
        Some(TestLook::Running) => {
            boxed(ui, theme, |ui| {
                ui.horizontal(|ui| {
                    pill(ui, p, PillTone::Warn, "Running");
                    ui.label(
                        RichText::new(
                            "On the fixed sample brief. Nothing from your clusters is sent.",
                        )
                        .color(p.ink_2),
                    );
                });
            });
        }
        Some(TestLook::Done(at, result)) => match sre_words::test_card(result, *at, view.zone) {
            Err(line) => compact(ui, theme, &line),
            Ok(card) => boxed(ui, theme, |ui| {
                ui.horizontal(|ui| {
                    let tone = match card.tone {
                        CardTone::Ok => PillTone::Ok,
                        CardTone::Warn => PillTone::Warn,
                        CardTone::Bad => PillTone::Bad,
                    };
                    pill(ui, p, tone, card.chip);
                    ui.label(
                        RichText::new(&card.title)
                            .font(theme::semibold_font(13.0))
                            .color(p.ink),
                    );
                });
                for line in &card.lines {
                    ui.add(egui::Label::new(RichText::new(line).color(p.ink_2)).wrap());
                }
                if card.tone == CardTone::Bad
                    && widgets::button(ui, theme, "Test again", None, Tone::Plain, None).clicked()
                {
                    asked.push(SreSet::Test);
                }
            }),
        },
    }
}
