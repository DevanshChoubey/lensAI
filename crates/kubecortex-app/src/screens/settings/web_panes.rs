//! Settings > Updates (Wave 36, rule F7; the mock's `SET_PANES.updates`). Weekly is a standing
//! choice the user makes here, which counts as an explicit action (rule F6): it asks the release
//! feed. The words are the mock's.

use super::widgets::{self, Item, muted, row};
use super::{Action, SettingsView};
use crate::shell::format_hm;
use egui::{RichText, Ui};
use kubecortex_api::UpdateOutcome;
use kubecortex_core::UpdateCheck;
use std::time::{Duration, SystemTime};

/// What Weekly sends, when it is on (the mock).
pub(super) const WEEKLY_ON: &str = "Once a week KubeCortex AI asks its release feed whether a newer version exists. It sends nothing about you or your clusters, and downloads nothing: a newer version is shown here with a link.";
/// What Weekly sends, when it is off (the mock).
pub(super) const WEEKLY_OFF: &str =
    "Nothing is checked. Weekly asks the release feed once a week and downloads nothing.";
/// The Updates row's hint (the mock).
pub(super) const UPDATES_HINT: &str =
    "Only when you turn this on. Nothing else leaves your machine.";

/// What the update line shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum UpdateLine {
    /// Nothing asked in this run.
    #[default]
    Idle,
    /// Asked, no answer yet.
    Checking,
    /// Answered.
    Done(UpdateOutcome),
}

/// The Updates form.
#[derive(Debug, Default)]
pub(crate) struct WebForms {
    /// The update check's state.
    pub(super) update: UpdateLine,
}

impl WebForms {
    /// The app asked the feed.
    pub(crate) fn update_asked(&mut self) {
        self.update = UpdateLine::Checking;
    }

    /// The feed answered.
    pub(crate) fn update_answered(&mut self, outcome: UpdateOutcome) {
        self.update = UpdateLine::Done(outcome);
    }
}

fn at(seconds: i64) -> SystemTime {
    u64::try_from(seconds).map_or(SystemTime::UNIX_EPOCH, |s| {
        SystemTime::UNIX_EPOCH + Duration::from_secs(s)
    })
}

fn update_line(ui: &mut Ui, view: &SettingsView<'_>, forms: &WebForms) {
    let theme = view.theme;
    match &forms.update {
        UpdateLine::Idle => {
            if let (UpdateCheck::Weekly, Some(last)) = (
                view.settings.update_check,
                view.settings.update_last_checked,
            ) {
                muted(
                    ui,
                    theme,
                    &format!("Last checked {}.", format_hm(at(last), view.zone)),
                );
            }
        }
        UpdateLine::Checking => muted(ui, theme, "Asking the release feed."),
        UpdateLine::Done(UpdateOutcome::UpToDate { latest }) => {
            muted(
                ui,
                theme,
                &format!("Up to date: the latest release is {latest}."),
            );
        }
        UpdateLine::Done(UpdateOutcome::Newer { version, url }) => {
            ui.label(RichText::new(format!("{version} is available.")).color(theme.palette.ink));
            ui.hyperlink_to(url, url);
        }
        UpdateLine::Done(UpdateOutcome::Failed(failure)) => {
            muted(ui, theme, &format!("The check did not finish: {failure}."));
        }
    }
}

/// Settings > Updates.
pub(super) fn updates(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    forms: &WebForms,
    actions: &mut Vec<Action>,
) {
    let theme = view.theme;
    let current = view.settings.update_check;
    row(ui, theme, "Check for updates", UPDATES_HINT, |ui| {
        let items = [UpdateCheck::Off, UpdateCheck::Weekly].map(|choice| Item {
            label: if choice == UpdateCheck::Off {
                "Off"
            } else {
                "Weekly"
            },
            pressed: current == choice,
            off: None,
        });
        if let Some(i) = widgets::seg_items(ui, theme, &items, None) {
            let choice = if i == 0 {
                UpdateCheck::Off
            } else {
                UpdateCheck::Weekly
            };
            if choice != current {
                actions.push(Action::UpdateChoose(choice));
            }
        }
        ui.label(
            RichText::new(if current == UpdateCheck::Weekly {
                WEEKLY_ON
            } else {
                WEEKLY_OFF
            })
            .size(12.0)
            .color(theme.palette.ink_3),
        );
        update_line(ui, view, forms);
    });
}
