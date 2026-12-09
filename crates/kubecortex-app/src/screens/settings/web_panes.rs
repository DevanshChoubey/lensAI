//! Settings > Updates and Settings > Git hosts (Wave 36, rule F7; the mock's `SET_PANES.updates`
//! and `githostsPane()`). Both are standing choices the user makes here, which count as explicit
//! actions (rule F6): Weekly asks the release feed, Connect checks the token with GitHub. The
//! words are the mock's, except where this build does less (the report lists each difference).

use super::widgets::{self, Item, Tone, muted, row};
use super::{Action, SettingsView};
use crate::screens::pill::{PillTone, pill};
use crate::shell::format_hm;
use egui::{Margin, RichText, TextEdit, Ui};
use kubecortex_api::{ExternalSecret, GitHostError, UpdateOutcome};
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

/// The words above the Git host rows. The mock's text continues "Until a host is connected, Copy
/// patch and Create branch and commit (with a local clone) work, and Open pull request says it
/// needs a host", which this build cannot say: it has no production dialog yet.
pub(super) const GIT_INTRO: &str = "Production changes are proposed as pull requests on a Git host you connect here. KubeCortex AI never applies them to a production context.";
/// What is not built, in one line.
pub(super) const GIT_NO_DIALOG: &str = "Opening a pull request from a production change is not in this build yet; connecting a host keeps the token ready.";
/// The token row's hint (the mock).
pub(super) const TOKEN_HINT: &str = "A token you create on GitHub, with access to the repositories you open pull requests in. Kept in the system keychain only, never shown again or logged.";

/// A token being typed. `Debug` never prints it.
#[derive(Default, PartialEq, Eq)]
struct Typed(String);

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typed(..)")
    }
}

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

/// The Updates and Git hosts forms.
#[derive(Debug, Default)]
pub(crate) struct WebForms {
    token: Typed,
    /// Connect was pressed and the check has not answered.
    pub(super) connecting: bool,
    /// Why the last Connect or Remove did not work, in words.
    note: Option<String>,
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

    /// Connect answered: the token field is cleared either way (a refused token is not kept in
    /// the box), and a failure is put into words.
    pub(crate) fn connect_answered(&mut self, error: Option<&GitHostError>) {
        self.connecting = false;
        self.token.0.clear();
        self.note = error.map(ToString::to_string);
    }

    /// Remove answered.
    pub(crate) fn remove_answered(&mut self, error: Option<&GitHostError>) {
        self.note = error.map(ToString::to_string);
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

/// Settings > Git hosts.
pub(super) fn git_hosts(
    ui: &mut Ui,
    view: &SettingsView<'_>,
    forms: &mut WebForms,
    actions: &mut Vec<Action>,
) {
    let theme = view.theme;
    let link = view.settings.git_host.as_ref();
    ui.add_space(8.0);
    muted(ui, theme, GIT_INTRO);
    muted(ui, theme, GIT_NO_DIALOG);
    row(ui, theme, "Git host", "Pull requests go to GitHub.", |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("GitHub")
                    .font(crate::theme::medium_font(13.0))
                    .color(theme.palette.ink),
            );
            match link {
                Some(link) => pill(
                    ui,
                    &theme.palette,
                    PillTone::Ok,
                    &format!(
                        "Connected as {}, {}",
                        link.login,
                        format_hm(at(link.connected_at), view.zone)
                    ),
                ),
                None => pill(ui, &theme.palette, PillTone::Idle, "Not connected"),
            };
        });
    });
    row(ui, theme, "Token", TOKEN_HINT, |ui| {
        if link.is_some() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("\u{2022}".repeat(16))
                        .monospace()
                        .color(theme.palette.ink),
                );
                if widgets::button(ui, theme, "Remove", None, Tone::Plain, None).clicked() {
                    actions.push(Action::GitHostRemove);
                }
            });
        } else {
            ui.add(
                TextEdit::singleline(&mut forms.token.0)
                    .password(true)
                    .hint_text("Paste a token")
                    .margin(Margin::symmetric(10, 7))
                    .desired_width(360.0),
            )
            .on_hover_text("GitHub token");
            let off = if forms.connecting {
                Some("Checking the token with GitHub.")
            } else if forms.token.0.trim().is_empty() {
                Some("Paste a token first.")
            } else {
                None
            };
            if widgets::button(ui, theme, "Connect", None, Tone::Primary, off).clicked() {
                actions.push(Action::GitHostConnect(ExternalSecret::new(std::mem::take(
                    &mut forms.token.0,
                ))));
                forms.connecting = true;
            }
        }
        if let Some(note) = &forms.note {
            muted(ui, theme, note);
        }
    });
}
