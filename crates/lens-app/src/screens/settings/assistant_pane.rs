//! The Assistant pane: provider, endpoint, API key, model, pod logs and what the assistant can
//! read (the mock's `SET_PANES.assistant`). The key goes to the system keychain only: this pane
//! never shows it, and the text field is emptied the moment Save is pressed (rule D7).

use super::{Action, Change, SettingsScreen, SettingsView, row, seg};
use crate::screens::assistant::{NoticeTone, notice};
use crate::theme::Theme;
use egui::{Button, RichText, TextEdit, Ui};
use lens_core::{AssistantStatus, KeychainState, LogsToModel, SetupStep};

pub(super) fn show(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) {
    let p = &view.theme.palette;
    ui.label(
        RichText::new(
            "The assistant answers when you ask and proposes changes; it never makes them. Nothing \
             is sent to a model until you press Send or Ask why. These settings never leave this \
             machine.",
        )
        .color(p.ink_2),
    );
    connection_rows(screen, ui, view, actions);
    row(
        ui,
        view.theme,
        "API key",
        "Stored in the system keychain only.",
        |ui| {
            key_row(screen, ui, view, actions);
        },
    );
    model_row(screen, ui, view, actions);
    logs_row(ui, view, actions);
    read_rows(ui, view);
}

fn connection_rows(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) {
    let a = &view.settings.assistant;
    row(
        ui,
        view.theme,
        "Model provider",
        "Your own account, or a model running on this machine.",
        |ui| {
            let current = a.provider;
            ui.horizontal_wrapped(|ui| {
                for choice in <lens_core::ProviderKind as lens_core::SettingValue>::ALL {
                    let on = current == Some(*choice);
                    let button = Button::new(lens_core::SettingValue::label(*choice)).selected(on);
                    if ui.add(button).clicked() && !on {
                        actions.push(Action::Set(Change::Provider(*choice)));
                    }
                }
            });
        },
    );
    row(
        ui,
        view.theme,
        "Endpoint",
        "For a compatible endpoint. An address on this machine, such as Ollama, needs no key.",
        |ui| {
            let text = screen
                .endpoint
                .get_or_insert_with(|| a.endpoint.clone().unwrap_or_default());
            let response = ui.add(
                TextEdit::singleline(text)
                    .hint_text("https://llm.example.com/v1 or http://127.0.0.1:11434/v1")
                    .desired_width(360.0),
            );
            if response.lost_focus() {
                actions.push(Action::Endpoint(text.clone()));
            }
        },
    );
}

fn model_row(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) {
    let a = &view.settings.assistant;
    let p = &view.theme.palette;
    row(ui, view.theme, "Model", "", |ui| {
        let text = screen
            .model
            .get_or_insert_with(|| a.model.clone().unwrap_or_default());
        let ready = !matches!(view.status, AssistantStatus::NotConfigured { missing } if missing.contains(&SetupStep::ChooseProvider));
        let response = ui.add_enabled(
            ready,
            TextEdit::singleline(text)
                .hint_text("Set up a provider first")
                .desired_width(240.0),
        );
        if response.lost_focus() {
            actions.push(Action::Model(text.clone()));
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(ready, Button::new("Load models")).clicked() {
                actions.push(Action::LoadModels);
            }
            if ui
                .add_enabled(ready, Button::new("Test connection"))
                .clicked()
            {
                actions.push(Action::TestConnection);
            }
        });
        if let Some(note) = view.note {
            ui.label(RichText::new(note).color(p.ink_2));
        }
    });
}

fn read_rows(ui: &mut Ui, view: &SettingsView<'_>) {
    let p = &view.theme.palette;
    row(
        ui,
        view.theme,
        "What it can read",
        "Through the same calls the screens use.",
        |ui| {
            ui.label(
            RichText::new(
                "Pods, workloads, nodes, events, topology, Helm releases (names, revisions, status \
                 and which objects changed), pod logs (above), Secret key names and sizes, \
                 ConfigMap key names. Never Secret values, Helm values, terminal contents, Secret \
                 YAML or ConfigMap values.",
            )
            .color(p.ink_2),
        );
        },
    );
    row(
        ui,
        view.theme,
        "Conversations",
        "Not written to disk.",
        |ui| {
            ui.label(RichText::new("Kept in memory until you quit.").color(p.ink_2));
        },
    );
}

fn key_row(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) {
    match view.keychain {
        KeychainState::Unchecked => {
            if ui.button("Check the system keychain").clicked() {
                actions.push(Action::CheckKeychain);
            }
        }
        KeychainState::Unavailable { reason } => unavailable(ui, view.theme, reason, actions),
        KeychainState::NoKey => {
            ui.add(
                TextEdit::singleline(&mut screen.key)
                    .password(true)
                    .hint_text("Paste your API key")
                    .desired_width(360.0),
            );
            let can = !screen.key.trim().is_empty();
            if ui
                .add_enabled(can, Button::new("Save to the system keychain"))
                .clicked()
            {
                actions.push(Action::SaveKey(std::mem::take(&mut screen.key)));
            }
        }
        KeychainState::KeySaved => {
            ui.label(
                RichText::new("Saved in the system keychain. It is never shown again, logged or sent anywhere except the provider.")
                    .color(view.theme.palette.ink_2),
            );
            if ui.button("Remove").clicked() {
                actions.push(Action::RemoveKey);
            }
        }
    }
}

fn unavailable(ui: &mut Ui, theme: &Theme, reason: &str, actions: &mut Vec<Action>) {
    notice(
        ui,
        theme,
        NoticeTone::Warn,
        "The system keychain is not available",
        &format!(
            "{reason} An API key cannot be saved, and lens-oss keeps keys nowhere else: not in \
             memory for the session, not on disk. Start a keychain and check again, or use a local \
             model endpoint that needs no key."
        ),
        |ui| {
            if ui.button("Check again").clicked() {
                actions.push(Action::CheckKeychain);
            }
        },
    );
}

fn logs_row(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let a = &view.settings.assistant;
    row(
        ui,
        view.theme,
        "Pod logs",
        "Logs often hold things nobody meant to log. Masking catches obvious credentials, not all. On protected contexts logs are not sent unless you turn them on there.",
        |ui| {
            if let Some(v) = seg::<LogsToModel>(ui, a.logs, &[], true) {
                actions.push(Action::Set(Change::Logs(v)));
            }
            let mut on = a.logs_on_protected;
            if ui.checkbox(&mut on, "Also on protected contexts").changed() {
                actions.push(Action::Set(Change::LogsOnProtected(on)));
            }
        },
    );
}
