//! H7 findings in the app: a test here fails today because of a real defect, and stays in the
//! default run until the fix lands (never ignored). Each names the defect it proves.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::tests_support::{frames, running};
use super::tests_w21_isolation::staging_pod;
use super::*;
use kubecortex_api::{FixtureAuthenticator, FixtureBackend, FixtureSignIn};
use kubecortex_core::Action;

#[test]
fn locking_closes_an_open_confirmation_dialog() {
    // derived: `docs/plans/wave-7.md`, H7 item 11 and the A5 line: "the dialog closes on context
    // switch and on lock". The dialog is open; the user locks. After the lock the dialog must not
    // still be held: `Confirmations::is_open` must be false, so nothing is waiting behind the
    // lock screen to reappear on unlock.
    //
    // Defect: `App::on_locked` (app/wave7.rs) clears the editor, Helm values and reveals, but
    // never closes `self.confirm`, so the dialog is kept through the lock.
    //
    // Wave 31: the dialog is opened by a user's own Delete pod instead of a reviewed assistant
    // proposal (the assistant is removed); the assertion is unchanged.
    let services = Services {
        settings: None,
        authenticator: Some(Arc::new(FixtureAuthenticator::new([FixtureSignIn::Accept]))),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(FixtureBackend::demo()),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
        services,
    )
    .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| has_label(h, "Live, watching"));
    let r = running(&mut h);
    assert!(r.confirm.request(&r.api, Action::DeletePod, staging_pod()));
    frames(&mut h, 2);
    assert!(running(&mut h).confirm.is_open(), "the dialog is open");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::L);
    h.run_steps(3);
    frames(&mut h, 10);
    assert!(
        !running(&mut h).confirm.is_open(),
        "the confirmation dialog survived the lock"
    );
}
