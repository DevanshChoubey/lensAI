//! The Clusters pane's protected (production) contexts, rule A11. Turning one on is a change like
//! any other. Turning one off never is: unticking opens the mock's "Turn off production"
//! confirmation (`openProtOff` in `design/mock/index.html`), where the context's name is typed,
//! and the app hands the typed text to `Api::turn_off_production`, which compares it again and
//! records the change. No [`Change`] can clear the flag.

use super::widgets::{self, Tone, row};
use super::{Action, Change, SettingsScreen, SettingsView};
use crate::screens::assistant::{NoticeTone, notice};
use egui::{RichText, TextEdit, Ui};

/// A turn-off confirmation being filled in.
#[derive(Debug, Default)]
pub(super) struct TurnOff {
    /// The context to turn production off for.
    context: String,
    /// What the user typed so far.
    typed: String,
}

/// The "Protected contexts" row and, under it, an open turn-off confirmation.
pub(super) fn show(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) {
    let s = view.settings;
    row(
        ui,
        view.theme,
        "Protected contexts",
        "Destructive actions there need the object's name typed to confirm.",
        |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for name in view.contexts {
                let on = s.is_protected(name);
                let mut ticked = on;
                if ui.checkbox(&mut ticked, name).changed() {
                    if ticked {
                        actions.push(Action::Set(Change::Protect(name.clone())));
                    } else {
                        screen.turning_off = Some(TurnOff {
                            context: name.clone(),
                            typed: String::new(),
                        });
                    }
                }
            }
        },
    );
    let still_on = screen
        .turning_off
        .as_ref()
        .is_some_and(|t| s.is_protected(&t.context));
    if !still_on {
        screen.turning_off = None;
    }
    let Some(pending) = screen.turning_off.as_mut() else {
        return;
    };
    if confirmation(pending, ui, view, actions) {
        screen.turning_off = None;
    }
}

/// The turn-off confirmation (the mock's `openProtOff` words). True when it should close.
fn confirmation(
    pending: &mut TurnOff,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    actions: &mut Vec<Action>,
) -> bool {
    let mut close = false;
    let name = pending.context.clone();
    notice(
        ui,
        view.theme,
        NoticeTone::Warn,
        &format!("Turn off production for {name}?"),
        "Production changes would no longer need a pull request on this context. That is the \
         owner's call; lens-oss does not make it for you. The change is recorded in Audit.",
        |ui| {
            let label = ui.label(
                RichText::new(format!("Type {name} to turn it off."))
                    .size(12.0)
                    .color(view.theme.palette.ink),
            );
            let field = ui.add(
                TextEdit::singleline(&mut pending.typed)
                    .margin(egui::Margin::symmetric(10, 7))
                    .desired_width(f32::INFINITY),
            );
            field.labelled_by(label.id);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if widgets::button(ui, view.theme, "Cancel", None, Tone::Plain, None).clicked() {
                    close = true;
                }
                let off = (pending.typed != name).then_some("Type the context name first.");
                if widgets::button(
                    ui,
                    view.theme,
                    "Turn off production",
                    None,
                    Tone::Danger,
                    off,
                )
                .clicked()
                {
                    actions.push(Action::TurnOffProduction {
                        context: name.clone(),
                        typed: std::mem::take(&mut pending.typed),
                    });
                    close = true;
                }
            });
        },
    );
    close
}
