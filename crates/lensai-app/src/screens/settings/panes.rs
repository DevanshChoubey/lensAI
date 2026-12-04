//! The built panes other than Assistant: Appearance, Clusters, Agent access, Security, Updates
//! (the mock's `SET_PANES`).

use super::widgets::{self, Item, LATER, Swatch, Tone, muted, row};
use super::{Action, Change, SettingsView};
use crate::screens::assistant::{NoticeTone, notice};
use crate::screens::pill::{PillTone, pill};
use crate::theme::Theme;
use crate::tick::tick;
use egui::{Color32, RichText, Ui};
use lensai_core::{
    ActionRisk, Density, LockState, ReduceMotion, TextSize, Theme as ThemeChoice, WatchReconnect,
    WatchReconnectEffect, WindowButtons,
};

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
                for choice in <ThemeChoice as lensai_core::SettingValue>::ALL {
                    let off = match choice {
                        ThemeChoice::HighContrast => Some(LATER),
                        ThemeChoice::System | ThemeChoice::Light | ThemeChoice::Dark => None,
                    };
                    let label = lensai_core::SettingValue::label(*choice);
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
            if let Some(choice) = widgets::seg::<TextSize>(ui, theme, Some(s.text_size), &[], None)
                && choice != s.text_size
            {
                actions.push(Action::Set(Change::TextSize(choice)));
            }
        },
    );
    row(ui, theme, "Row density", "", |ui| {
        if let Some(choice) = widgets::seg::<Density>(ui, theme, Some(s.density), &[], None)
            && choice != s.density
        {
            actions.push(Action::Set(Change::Density(choice)));
        }
    });
    row(
        ui,
        theme,
        "Row height",
        "Lists draw 28 px rows, so more of them fit. Off keeps the row density above.",
        |ui| {
            let on = s.compact_rows;
            if tick(ui, &theme.palette, on, "Compact rows (28 px)") {
                actions.push(Action::Set(Change::CompactRows(!on)));
            }
        },
    );
    reduce_motion(ui, view, actions);
    window_buttons(ui, view, actions);
}

/// "Window buttons" (Wave 22, Y4): Left (in the rail) or Right (end of the top bar). Where the
/// system draws the buttons (macOS) the choice is off and the row says so.
fn window_buttons(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let s = view.settings;
    let theme = view.theme;
    let system = !crate::shell::window_frame::Platform::current().app_draws_frame();
    let off: &[(WindowButtons, &'static str)] = if system {
        &[
            (WindowButtons::Left, "macOS draws its own window buttons"),
            (WindowButtons::Right, "macOS draws its own window buttons"),
        ]
    } else {
        &[]
    };
    row(
        ui,
        theme,
        "Window buttons",
        "Where close, minimise and maximise sit: three dots at the top of the rail, or round \
         buttons at the end of the top bar.",
        |ui| {
            if let Some(choice) =
                widgets::seg::<WindowButtons>(ui, theme, Some(s.window_buttons), off, None)
                && choice != s.window_buttons
            {
                actions.push(Action::Set(Change::WindowButtons(choice)));
            }
        },
    );
}

/// "Reduce motion" (Wave 18, owner decision 3): Follow system, Reduce, Full motion, the words
/// under it that say what Follow system does on this platform, and a sample placeholder drawn
/// with the choice in force.
fn reduce_motion(ui: &mut Ui, view: &SettingsView<'_>, actions: &mut Vec<Action>) {
    let s = view.settings;
    let theme = view.theme;
    row(
        ui,
        theme,
        "Reduce motion",
        "Slows the loading shimmer, the header's moving line included, to a gentle pulse and stops \
         the live dot. \"Follow system\" uses the system setting where the platform reports it.",
        |ui| {
            if let Some(choice) =
                widgets::seg::<ReduceMotion>(ui, theme, Some(s.reduce_motion), &[], None)
                && choice != s.reduce_motion
            {
                actions.push(Action::Set(Change::ReduceMotion(choice)));
            }
            muted(
                ui,
                theme,
                &reduce_motion_hint(s.reduce_motion, crate::skeleton::system_reduce_motion()),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                crate::skeleton::bar(ui, 180.0, 9.0, crate::skeleton::BarTone::One);
                crate::skeleton::pill(ui, 68.0);
                crate::skeleton::number(ui, 28.0);
            });
            muted(ui, theme, "How loading placeholders look with this choice.");
        },
    );
}

/// What the choice does here: for Follow system it says what the platform reports (`system` is
/// `None` when it does not report the setting, which today is every platform).
fn reduce_motion_hint(choice: ReduceMotion, system: Option<bool>) -> String {
    match (choice, system) {
        (ReduceMotion::Reduce, _) => {
            "Reduced: loading placeholders keep still and fade slowly.".to_owned()
        }
        (ReduceMotion::Full, _) => "Full motion, whatever the system says.".to_owned(),
        (ReduceMotion::FollowSystem, None) => {
            "The operating system's setting is not reported to this app on this platform, so \
             Follow system behaves as Full motion. Pick Reduce here to turn motion down."
                .to_owned()
        }
        (ReduceMotion::FollowSystem, Some(true)) => {
            "The system asks for reduced motion, so it is reduced.".to_owned()
        }
        (ReduceMotion::FollowSystem, Some(false)) => {
            "The system does not ask for reduced motion, so motion is on.".to_owned()
        }
    }
}

pub(super) fn clusters(ui: &mut Ui, view: &SettingsView<'_>) {
    let s = view.settings;
    let theme = view.theme;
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
    let all = lensai_api::capabilities();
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
                    "A lock needs something to unlock it, and this system offers no sign-in that lensAI can ask for. Set one up in your system settings.",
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
