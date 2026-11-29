//! The built panes other than Assistant: Appearance, Clusters, Agent access, Security, Updates
//! (the mock's `SET_PANES`).

use super::widgets::{self, Item, LATER, Swatch, Tone, muted, row};
use super::{Action, Change, SettingsView};
use crate::screens::assistant::{NoticeTone, notice};
use crate::screens::pill::{PillTone, pill};
use crate::theme::Theme;
use egui::{Color32, RichText, Ui};
use lens_core::{
    ActionRisk, Density, LockState, TextSize, Theme as ThemeChoice, WatchReconnect,
    WatchReconnectEffect,
};

/// Why text size cannot be chosen: the app saves it and applies nothing from it.
const TEXT_SIZE_OFF: &str = "Not available yet. The app does not resize text from this setting.";
/// Why row density cannot be chosen.
const DENSITY_OFF: &str = "Not available yet. Tables do not change row height from this setting.";

fn swatch_for(choice: ThemeChoice) -> Swatch {
    let white = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    let night = Color32::from_rgb(0x12, 0x15, 0x19);
    match choice {
        ThemeChoice::Light => Swatch::Solid(white),
        ThemeChoice::Dark => Swatch::Solid(night),
        ThemeChoice::System => Swatch::Split(white, night),
        ThemeChoice::HighContrast => Swatch::Solid(Color32::BLACK),
    }
}

pub(super) fn appearance(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let s = view.settings;
    let theme = view.theme;
    row(
        ui,
        theme,
        "Theme",
        "Follows the system until you choose.",
        |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for choice in <ThemeChoice as lens_core::SettingValue>::ALL {
                    let off = match choice {
                        ThemeChoice::HighContrast => Some(LATER),
                        ThemeChoice::System | ThemeChoice::Light | ThemeChoice::Dark => None,
                    };
                    let label = lens_core::SettingValue::label(*choice);
                    let on = s.theme == *choice;
                    let response =
                        widgets::swatch_button(ui, theme, label, swatch_for(*choice), on, off);
                    if response.clicked() && !on {
                        actions.push(Action::Set(Change::Theme(*choice)));
                    }
                }
            });
        },
    );
    row(
        ui,
        theme,
        "Text size",
        "Ctrl + and Ctrl \u{2212} change it anywhere.",
        |ui| {
            let _ =
                widgets::seg::<TextSize>(ui, theme, Some(s.text_size), &[], Some(TEXT_SIZE_OFF));
            muted(
                ui,
                theme,
                "Not applied yet. The app does not resize text from this setting.",
            );
        },
    );
    row(ui, theme, "Row density", "", |ui| {
        let _ = widgets::seg::<Density>(ui, theme, Some(s.density), &[], Some(DENSITY_OFF));
        muted(ui, theme, "Not applied yet. Tables keep one row height.");
    });
}

pub(super) fn clusters(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let s = view.settings;
    let theme = view.theme;
    row(
        ui,
        theme,
        "Protected contexts",
        "Destructive actions there need the object's name typed to confirm.",
        |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for name in view.contexts {
                let mut on = s.is_protected(name);
                if ui.checkbox(&mut on, name).changed() {
                    actions.push(Action::Set(Change::Protected(name.clone(), on)));
                }
            }
        },
    );
    row(
        ui,
        theme,
        "Watch reconnect",
        "After this long a dropped watch turns the view stale.",
        |ui| match &view.applied.watch_reconnect {
            WatchReconnectEffect::Unsupported { reason } => {
                let why = format!("Not available. {}", capitalised(reason));
                let _ = widgets::seg::<WatchReconnect>(
                    ui,
                    theme,
                    Some(s.watch_reconnect),
                    &[],
                    Some(why.as_str()),
                );
                muted(ui, theme, &why);
            }
            WatchReconnectEffect::Applied(applied) => {
                let off = "The engine applies a delay but this build cannot change it yet.";
                let _ = widgets::seg::<WatchReconnect>(ui, theme, Some(*applied), &[], Some(off));
            }
        },
    );
}

pub(super) fn agent(ui: &mut Ui, view: &SettingsView<'_>) {
    let p = &view.theme.palette;
    let all = lens_api::capabilities();
    let stopping: Vec<_> = all.iter().filter(|c| c.needs_confirmation()).collect();
    ui.add_space(8.0);
    ui.label(
        RichText::new(
            "These capabilities stop for your confirmation whenever an agent calls them. The list \
             comes from the backend's catalog.",
        )
        .color(p.ink_3),
    );
    ui.add_space(8.0);
    egui::Grid::new("agent-capabilities")
        .num_columns(3)
        .spacing([24.0, 8.0])
        .show(ui, |ui| {
            for head in ["Capability", "Risk", "Why it stops"] {
                ui.label(RichText::new(head).size(12.0).color(p.ink_3));
            }
            ui.end_row();
            for capability in &stopping {
                ui.label(RichText::new(&capability.id).monospace().color(p.ink));
                let (tone, label) = match capability.risk {
                    ActionRisk::Destructive => (PillTone::Bad, "Destructive"),
                    ActionRisk::Write => (PillTone::Warn, "Write"),
                    ActionRisk::Read => (PillTone::Idle, "Read"),
                };
                pill(ui, p, tone, label);
                let why = if capability.risk.needs_confirmation() {
                    "destructive"
                } else {
                    "backend gate"
                };
                ui.label(RichText::new(why).color(p.ink));
                ui.end_row();
            }
        });
    ui.add_space(8.0);
    muted(
        ui,
        view.theme,
        &format!(
            "{} of {} capabilities need confirmation.",
            stopping.len(),
            all.len()
        ),
    );
}

pub(super) fn security(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let s = view.settings;
    let theme = view.theme;
    let unavailable = matches!(view.lock, LockState::Unavailable);
    row(
        ui,
        theme,
        "Secret values",
        "Hidden until revealed; never sent to the assistant.",
        |ui| {
            let items = [
                Item {
                    label: "Reveal one key at a time",
                    pressed: true,
                    off: None,
                },
                Item {
                    label: "Reveal all keys",
                    pressed: false,
                    off: Some(LATER),
                },
            ];
            let _ = widgets::seg_items(ui, theme, &items, None);
        },
    );
    row(
        ui,
        theme,
        "Lock now",
        "Hides this window until you sign in to your system again. Watches, forwards and terminals keep running, and your kubeconfig files are not protected.",
        |ui| {
            let off = unavailable.then_some("No system sign-in is available.");
            if widgets::button(ui, theme, "Lock", Some("Ctrl+L"), Tone::Plain, off).clicked() {
                actions.push(Action::Lock);
            }
            if unavailable {
                notice(
                    ui,
                    theme,
                    NoticeTone::Warn,
                    "No system sign-in is available",
                    "A lock needs something to unlock it, and this system offers no sign-in that lens-oss can ask for. Set one up in your system settings.",
                    |_| {},
                );
            }
        },
    );
    row(
        ui,
        theme,
        "Lock after idle",
        "No keyboard or pointer input in the window.",
        |ui| {
            let off = unavailable.then_some("No system sign-in is available.");
            // The mock presses nothing while there is no sign-in: the choice cannot take effect.
            let current = (!unavailable).then_some(s.lock_after);
            if let Some(v) = widgets::seg(ui, theme, current, &[], off) {
                actions.push(Action::Set(Change::LockAfter(v)));
            }
        },
    );
}

pub(super) fn updates(ui: &mut Ui, view: &SettingsView<'_>) {
    let theme: &Theme = view.theme;
    row(
        ui,
        theme,
        "Check for updates",
        "Only when you turn this on. Nothing else leaves your machine.",
        |ui| {
            let items = [
                Item {
                    label: "Off",
                    pressed: true,
                    off: None,
                },
                Item {
                    label: "Weekly",
                    pressed: false,
                    off: Some("Nothing is checked over the network by default."),
                },
            ];
            let _ = widgets::seg_items(ui, theme, &items, None);
        },
    );
}

/// The engine's reason with a capital, so it reads as a sentence. Only the first letter changes.
fn capitalised(reason: &str) -> String {
    let mut chars = reason.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect::<String>() + ".",
        None => String::new(),
    }
}
