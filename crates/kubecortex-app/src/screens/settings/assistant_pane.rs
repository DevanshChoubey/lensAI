//! The Assistant pane: provider, endpoint, API key, model, pod logs and what the assistant can
//! read (the mock's `SET_PANES.assistant`). The key goes to the system keychain only: this pane
//! never shows it, and the text field is emptied the moment Save is pressed (rule D7).

use super::widgets::{self, Tone, muted, row};
use super::{Action, Change, SettingsScreen, SettingsView};
use crate::screens::assistant::{NoticeTone, notice};
use crate::theme::Theme;
use crate::tick::tick;
use egui::{RichText, TextEdit, Ui};
use kubecortex_core::{AssistantStatus, KeychainState, LogsToModel, ProviderKind, SetupStep};

pub(super) fn show(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) {
    ui.add_space(8.0);
    muted(
        ui,
        view.theme,
        "The assistant answers when you ask and proposes changes; it never makes them. Nothing is \
         sent to a model until you press Send or Ask why. These settings never leave this machine.",
    );
    connection_rows(screen, ui, view, actions);
    row(
        ui,
        view.theme,
        "API key",
        "Stored in the system keychain only.",
        |ui| key_row(screen, ui, view, actions),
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
            if let Some(v) = widgets::seg::<ProviderKind>(ui, view.theme, a.provider, &[], None) {
                actions.push(Action::Set(Change::Provider(v)));
            }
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
                    .font(egui::TextStyle::Monospace)
                    .hint_text("https://llm.example.com/v1 or http://127.0.0.1:11434/v1")
                    .margin(egui::Margin::symmetric(10, 7))
                    .desired_width(f32::INFINITY),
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
        let missing = matches!(
            view.status,
            AssistantStatus::NotConfigured { missing } if missing.contains(&SetupStep::ChooseProvider)
        );
        let response = ui.add_enabled(
            !missing,
            TextEdit::singleline(text)
                .font(egui::TextStyle::Monospace)
                .hint_text("Set up a provider first")
                .margin(egui::Margin::symmetric(10, 7))
                .desired_width(f32::INFINITY),
        );
        if response.lost_focus() {
            actions.push(Action::Model(text.clone()));
        }
        let off = missing.then_some("Set up a provider first.");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if widgets::button(ui, view.theme, "Load models", None, Tone::Plain, off).clicked() {
                actions.push(Action::LoadModels);
            }
            if widgets::button(ui, view.theme, "Test connection", None, Tone::Plain, off).clicked()
            {
                actions.push(Action::TestConnection);
            }
        });
        muted(
            ui,
            view.theme,
            "Both buttons contact the provider. They send no cluster data.",
        );
        if let Some(note) = view.note {
            ui.label(RichText::new(note).color(p.ink_2));
        }
    });
}

fn read_rows(ui: &mut Ui, view: &SettingsView<'_>) {
    row(
        ui,
        view.theme,
        "What it can read",
        "Through the same calls the screens use.",
        |ui| {
            muted(
                ui,
                view.theme,
                "Pods, workloads, nodes, events, topology, Helm releases (names, revisions, status \
                 and which objects changed), pod logs (above), Secret key names and sizes, \
                 ConfigMap key names. Never Secret values, Helm values, terminal contents, Secret \
                 YAML or ConfigMap values.",
            );
        },
    );
    row(
        ui,
        view.theme,
        "Conversations",
        "Not written to disk.",
        |ui| muted(ui, view.theme, "Kept in memory until you quit."),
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
            if widgets::button(
                ui,
                view.theme,
                "Check the system keychain",
                None,
                Tone::Plain,
                None,
            )
            .clicked()
            {
                actions.push(Action::CheckKeychain);
            }
        }
        KeychainState::Unavailable { reason } => unavailable(ui, view.theme, reason, actions),
        KeychainState::NoKey => key_field(screen, ui, view, actions),
        KeychainState::KeySaved => {
            if screen.replacing {
                key_field(screen, ui, view, actions);
            } else {
                saved_key(screen, ui, view, actions);
            }
        }
    }
}

/// The password field and its Save button.
fn key_field(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) {
    ui.add(
        TextEdit::singleline(&mut screen.key.0)
            .password(true)
            .hint_text("Paste your API key")
            .margin(egui::Margin::symmetric(10, 7))
            .desired_width(f32::INFINITY),
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let off = screen.key.is_blank().then_some("Paste the key first.");
        if widgets::button(
            ui,
            view.theme,
            "Save to the system keychain",
            None,
            Tone::Primary,
            off,
        )
        .clicked()
        {
            actions.push(Action::SaveKey(screen.key.take()));
            screen.replacing = false;
        }
        if screen.replacing
            && widgets::button(ui, view.theme, "Cancel", None, Tone::Plain, None).clicked()
        {
            screen.key = super::KeyText::empty();
            screen.replacing = false;
        }
    });
}

fn saved_key(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) {
    let p = &view.theme.palette;
    let host = match view.status {
        AssistantStatus::Ready { provider, .. } => provider.host.as_str(),
        AssistantStatus::NotConfigured { .. } => "the provider",
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("\u{2022}".repeat(16)).monospace().color(p.ink));
        muted(
            ui,
            view.theme,
            &format!(
                "Saved in the system keychain. It is never shown again, logged or sent anywhere except {host}."
            ),
        );
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if widgets::button(ui, view.theme, "Replace", None, Tone::Plain, None).clicked() {
            screen.replacing = true;
        }
        if widgets::button(ui, view.theme, "Remove", None, Tone::Danger, None).clicked() {
            actions.push(Action::RemoveKey);
        }
    });
}

fn unavailable(ui: &mut Ui, theme: &Theme, reason: &str, actions: &mut Vec<Action>) {
    notice(
        ui,
        theme,
        NoticeTone::Warn,
        "The system keychain is not available",
        &format!(
            "{reason} An API key cannot be saved, and KubeCortex AI keeps keys nowhere else: not in \
             memory for the session, not on disk. Start a keychain and check again, or use a local \
             model endpoint that needs no key."
        ),
        |_| {},
    );
    if widgets::button(ui, theme, "Check again", None, Tone::Plain, None).clicked() {
        actions.push(Action::CheckKeychain);
    }
}

fn logs_row(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let s = view.settings;
    let a = &s.assistant;
    row(
        ui,
        view.theme,
        "Pod logs",
        "Logs often hold things nobody meant to log. Masking catches obvious credentials, not all. On protected contexts logs are not sent unless you turn them on there.",
        |ui| {
            if let Some(v) = widgets::seg::<LogsToModel>(ui, view.theme, Some(a.logs), &[], None) {
                actions.push(Action::Set(Change::Logs(v)));
            }
            let names: Vec<&str> = s.protected.iter().map(String::as_str).collect();
            let label = if names.is_empty() {
                "Also on protected contexts".to_owned()
            } else {
                format!("Also on protected contexts ({})", names.join(", "))
            };
            let on = a.logs_on_protected;
            if tick(ui, &view.theme.palette, on, &label) {
                actions.push(Action::Set(Change::LogsOnProtected(!on)));
            }
        },
    );
}
