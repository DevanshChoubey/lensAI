//! The lock screen (the mock's `openLock` card, Wave 7): an opaque window with a card in the
//! middle that says why it locked, what keeps running and what the lock did, with the sign-in
//! and quit buttons side by side. It cannot be dismissed: no key reaches the app while it is up
//! (`App::keys_locked`) and nothing behind it is drawn.
//!
//! The lock hides the window; it is not a security boundary against someone with the user's
//! account, and the card says so. It draws what `kubecortex-api` says (`LockState`, the last attempt)
//! and the idle setting, and derives nothing (rule C5).

use crate::screens::assistant::{NoticeTone, notice};
use crate::screens::settings::widgets::{self, BODY_LINE, SMALL_LINE, Tone};
use crate::theme::{self, Theme};
use egui::{Align2, CentralPanel, CornerRadius, Frame, Margin, RichText, Stroke, Ui, vec2};
use kubecortex_core::{LockAfter, LockState, LockWhy, SignInAttempt};

/// What the user asked of the lock screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LockEvent {
    /// "Sign in": ask the system to sign the user in.
    SignIn,
    /// "Quit KubeCortex AI": close the window.
    Quit,
}

/// What the lock did and what it left running (the mock's list, in its words).
const FACTS: [&str; 4] = [
    "Watches, port forwards and terminals keep running. Terminal text is hidden.",
    "Confirmations that were waiting were cancelled, and revealed values were hidden.",
    "A question the assistant was working on was stopped.",
    "Nothing can be confirmed or changed until you unlock.",
];

/// Why the window locked, in the mock's words. `after` is the idle setting the user chose.
pub(crate) fn because(why: LockWhy, after: LockAfter) -> &'static str {
    match (why, after) {
        (LockWhy::Manual, _) => "Locked with Ctrl+L.",
        (LockWhy::Idle, LockAfter::Min15) => {
            "Locked after 15 minutes without keyboard or pointer input."
        }
        (LockWhy::Idle, LockAfter::Hour1) => {
            "Locked after 1 hour without keyboard or pointer input."
        }
        (LockWhy::Idle, LockAfter::Never) => {
            "Locked after a time without keyboard or pointer input."
        }
    }
}

/// What the last sign-in attempt did, when it did not unlock.
fn attempt_notice(ui: &mut Ui, theme: &Theme, attempt: SignInAttempt) {
    match attempt {
        SignInAttempt::None => {}
        SignInAttempt::Cancelled => notice(
            ui,
            theme,
            NoticeTone::Info,
            "Sign-in cancelled",
            "KubeCortex AI is still locked.",
            |_| {},
        ),
        SignInAttempt::Failed => notice(
            ui,
            theme,
            NoticeTone::Bad,
            "The system did not accept the sign-in",
            "KubeCortex AI is still locked. Try again, or quit.",
            |_| {},
        ),
    }
}

/// The facts as a bulleted box (`.lock .card ul`).
fn facts(ui: &mut Ui, theme: &Theme) {
    let p = &theme.palette;
    Frame::new()
        .fill(p.sheet_2)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(theme.radii.l))
        .inner_margin(Margin {
            left: 14,
            right: 14,
            top: 10,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            for line in FACTS {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(RichText::new("\u{2022}").size(12.0).color(p.ink_2));
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(line)
                                .size(12.0)
                                .line_height(Some(SMALL_LINE))
                                .color(p.ink_2),
                        );
                    });
                });
            }
        });
}

/// The round lock icon (`.dic`).
fn badge(ui: &mut Ui, theme: &Theme) {
    let p = &theme.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), egui::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 22.0, p.accent_soft);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        theme::icons::LOCK_SIMPLE,
        egui::FontId::proportional(22.0),
        p.accent,
    );
}

/// The card's content. Returns what the user pressed.
fn card(
    ui: &mut Ui,
    theme: &Theme,
    why: LockWhy,
    attempt: SignInAttempt,
    after: LockAfter,
    signing_in: bool,
) -> Option<LockEvent> {
    let p = &theme.palette;
    let mut event = None;
    ui.set_width(388.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.vertical_centered(|ui| {
        badge(ui, theme);
        ui.add_space(12.0);
        ui.label(
            RichText::new("KubeCortex AI is locked")
                .font(theme::semibold_font(17.0))
                .line_height(Some(24.6))
                .color(p.ink),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(because(why, after))
                .line_height(Some(BODY_LINE))
                .color(p.ink_3),
        );
    });
    if !matches!(attempt, SignInAttempt::None) {
        ui.add_space(12.0);
    }
    attempt_notice(ui, theme, attempt);
    ui.add_space(12.0);
    facts(ui, theme);
    ui.add_space(12.0);
    let off = signing_in.then_some("Waiting for the system sign-in.");
    let buttons = [
        ("Unlock with system sign-in", Tone::Primary, off),
        ("Quit KubeCortex AI", Tone::Plain, None),
    ];
    match widgets::centred_buttons(ui, theme, &buttons) {
        Some(0) => event = Some(LockEvent::SignIn),
        Some(_) => event = Some(LockEvent::Quit),
        None => {}
    }
    ui.add_space(12.0);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(
                "Locking hides this window. It does not protect your kubeconfig files. Protected \
                 contexts still ask for the typed name after you unlock.",
            )
            .size(12.0)
            .line_height(Some(SMALL_LINE))
            .color(p.ink_3),
        );
    });
    event
}

/// Draws the lock screen over the whole window. Returns what the user asked for.
pub(crate) fn show(
    ui: &mut Ui,
    theme: &Theme,
    state: LockState,
    after: LockAfter,
    signing_in: bool,
) -> Option<LockEvent> {
    let LockState::Locked { why, attempt, .. } = state else {
        return None;
    };
    let p = &theme.palette;
    let mut event = None;
    crate::shell::window_frame::title_strip(ui, theme);
    CentralPanel::default()
        .frame(Frame::new().fill(p.chrome))
        .show(ui, |ui| {
            egui::Area::new(egui::Id::new("lock-card"))
                .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    Frame::new()
                        .fill(p.sheet)
                        .stroke(Stroke::new(1.0, p.line))
                        .corner_radius(CornerRadius::same(theme.radii.xl))
                        .shadow(theme.shadows.modal)
                        .inner_margin(Margin {
                            left: 26,
                            right: 26,
                            top: 26,
                            bottom: 20,
                        })
                        .show(ui, |ui| {
                            event = card(ui, theme, why, attempt, after, signing_in);
                        });
                });
        });
    event
}
