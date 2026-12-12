//! Settings > Context > Saved history (Wave 40, `#screen=settings&setPane=context` in the mock):
//! how long and how much KubeCortex AI keeps of what it saw change, the store's state, and Clear
//! history with its confirmation. Everything shown is [`HistoryInfo`] from `kubecortex-api`.

use super::widgets::{self, Tone, row};
use super::{Action, SettingsScreen, SettingsView};
use crate::screens::notice::{NoticeTone, notice};
use egui::{RichText, Ui};
use kubecortex_api::history_store::{HistoryInfo, StoreStatus};
use kubecortex_core::{ContextId, sanitize_log_text};

/// One listed context and what its saved history holds.
pub(crate) struct ContextHistory {
    /// The context.
    pub id: ContextId,
    /// What the store says; `None` until the file has been read.
    pub info: Option<HistoryInfo>,
}

/// Tenths of a MiB as `3.4`.
fn mib(bytes: u64) -> String {
    let tenths = bytes.saturating_mul(10) / (1024 * 1024);
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// The words for the store's state, one line.
fn state_words(info: &HistoryInfo) -> String {
    match &info.status {
        StoreStatus::SessionOnly => {
            "No data folder is available, so changes are kept in memory until the app closes."
                .to_owned()
        }
        StoreStatus::Readable => format!(
            "{} {} saved, {} MiB of {} MiB used.",
            info.changes,
            if info.changes == 1 {
                "change"
            } else {
                "changes"
            },
            mib(info.used_bytes),
            mib(info.cap_bytes)
        ),
        StoreStatus::Unreadable { reason } => format!(
            "The file could not be read ({}). Nothing was changed or deleted.",
            sanitize_log_text(reason.clone())
        ),
        StoreStatus::OtherSchema { found } => format!(
            "The file was written with schema {found}, which this version does not read. Nothing was changed or deleted."
        ),
    }
}

/// The "Saved history" row and, under it, an open Clear history confirmation.
pub(super) fn show(
    screen: &mut SettingsScreen,
    ui: &mut Ui,
    view: &SettingsView<'_>,
    context: (&ContextId, &str),
    actions: &mut Vec<Action>,
) {
    let theme = view.theme;
    let (id, name) = context;
    let info = view
        .history
        .iter()
        .find(|h| &h.id == id)
        .and_then(|h| h.info.as_ref());
    row(
        ui,
        theme,
        "Saved history",
        "What KubeCortex AI saw change in this context, for the Timeline and each object's History tab. Secret values are never kept, only key names and sizes.",
        |ui| {
            let Some(info) = info else {
                ui.label(RichText::new("Not read yet.").color(theme.palette.ink_3));
                return;
            };
            let line = |ui: &mut Ui, text: String| {
                ui.label(RichText::new(text).color(theme.palette.ink_2));
            };
            line(
                ui,
                format!(
                    "Kept for {} days or {} MiB, the oldest dropped first.",
                    info.retention_days,
                    mib(info.cap_bytes)
                ),
            );
            line(ui, state_words(info));
            if let Some(path) = &info.path {
                ui.label(
                    RichText::new(sanitize_log_text(path.display().to_string()))
                        .monospace()
                        .size(12.0)
                        .color(theme.palette.ink_3),
                );
            }
            ui.add_space(4.0);
            if widgets::button(ui, theme, "Clear history", None, Tone::Danger, None).clicked() {
                screen.clearing = Some(id.0.clone());
            }
        },
    );
    if screen.clearing.as_deref() != Some(id.as_str()) {
        return;
    }
    let mut close = false;
    notice(
        ui,
        theme,
        NoticeTone::Warn,
        &format!("Clear the saved history for {name}?"),
        "This deletes every saved spec and status change for this context from this computer, and an unreadable or older file is replaced by an empty one. Events are not affected, and changes seen from now on are saved again. It cannot be undone.",
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if widgets::button(ui, theme, "Cancel", None, Tone::Plain, None).clicked() {
                    close = true;
                }
                if widgets::button(ui, theme, "Clear history", None, Tone::Danger, None).clicked() {
                    actions.push(Action::ClearHistory(id.clone()));
                    close = true;
                }
            });
        },
    );
    if close {
        screen.clearing = None;
    }
}
