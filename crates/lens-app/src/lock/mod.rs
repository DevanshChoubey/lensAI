//! The lock screen (the mock's lock states, Wave 7). Step 0 draws the placeholder: an opaque
//! window that says why it locked and what the lock is not, with a sign-in button. Task G7 builds
//! the real overlay.
//!
//! The lock hides the window; it is not a security boundary against someone with the user's
//! account, and the screen says so (the plan's "Lock" section). It draws what `lens-api` says
//! (`LockState`, the last attempt) and derives nothing (rule C5).

use crate::screens::assistant::{NoticeTone, notice};
use crate::theme::{self, Theme};
use egui::{CentralPanel, Frame, RichText, Ui};
use lens_core::{LockState, LockWhy, SignInAttempt};

/// What the user asked of the lock screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LockEvent {
    /// "Sign in": ask the system to sign the user in.
    SignIn,
    /// "Quit lens-oss": close the window.
    Quit,
}

/// What the last sign-in attempt did, when it did not unlock.
fn attempt_notice(ui: &mut Ui, theme: &Theme, attempt: SignInAttempt) {
    match attempt {
        SignInAttempt::None => {}
        SignInAttempt::Cancelled => notice(
            ui,
            theme,
            NoticeTone::Warn,
            "Sign-in cancelled",
            "lens-oss is still locked.",
            |_| {},
        ),
        SignInAttempt::Failed => notice(
            ui,
            theme,
            NoticeTone::Bad,
            "The system did not accept the sign-in",
            "lens-oss is still locked. Try again, or quit.",
            |_| {},
        ),
    }
}

/// Draws the lock screen over the whole window. Returns what the user asked for.
pub(crate) fn show(
    ui: &mut Ui,
    theme: &Theme,
    state: LockState,
    signing_in: bool,
) -> Option<LockEvent> {
    let LockState::Locked { why, attempt, .. } = state else {
        return None;
    };
    let p = &theme.palette;
    let mut event = None;
    CentralPanel::default()
        .frame(Frame::new().fill(p.chrome))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(120.0);
                ui.label(
                    RichText::new(theme::icons::LOCK_SIMPLE)
                        .size(40.0)
                        .color(p.ink_2),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new("lens-oss is locked")
                        .font(theme::semibold_font(22.0))
                        .color(p.ink),
                );
                let because = match why {
                    LockWhy::Idle => "Locked after no keyboard or pointer input.",
                    LockWhy::Manual => "Locked with Ctrl+L.",
                };
                ui.label(RichText::new(because).color(p.ink_2));
                ui.add_space(8.0);
                ui.set_max_width(460.0);
                attempt_notice(ui, theme, attempt);
                for line in [
                    "Watches, port forwards and terminals keep running. Terminal text is hidden.",
                    "Confirmations that were waiting were cancelled, and revealed values were hidden.",
                    "A question the assistant was working on was stopped.",
                    "Nothing can be confirmed or changed until you unlock.",
                ] {
                    ui.label(RichText::new(line).color(p.ink));
                }
                ui.add_space(12.0);
                let go = egui::Button::new(
                    RichText::new("Unlock with system sign-in").color(p.accent_ink),
                )
                .fill(p.accent);
                if ui.add_enabled(!signing_in, go).clicked() {
                    event = Some(LockEvent::SignIn);
                }
                if ui.button("Quit lens-oss").clicked() {
                    event = Some(LockEvent::Quit);
                }
                ui.add_space(12.0);
                ui.label(
                    RichText::new(
                        "Locking hides this window. It does not protect your kubeconfig files. \
                         Protected contexts still ask for the typed name after you unlock.",
                    )
                    .color(p.ink_3),
                );
            });
        });
    event
}
