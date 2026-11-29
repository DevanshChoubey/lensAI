//! H7 findings in the app: a test here fails today because of a real defect, and stays in the
//! default run until the fix lands (never ignored). Each names the defect it proves.

use super::tests_h7_assistant::{frames, open_dialog, running, with_card};

#[test]
fn locking_closes_an_open_confirmation_dialog() {
    // derived: `docs/plans/wave-7.md`, H7 item 11 and the A5 line: "the dialog closes on context
    // switch and on lock". The dialog is open over a reviewed proposal; the user locks. After the
    // lock the dialog must not still be held: `Confirmations::is_open` must be false, so nothing
    // is waiting behind the lock screen to reappear on unlock.
    //
    // Defect: `App::on_locked` (app/wave7.rs) clears the assistant, the editor, Helm values and
    // reveals, but never closes `self.confirm`, so the dialog is kept through the lock.
    let mut h = with_card(false);
    open_dialog(&mut h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::L);
    h.run_steps(3);
    frames(&mut h, 10);
    assert!(
        !running(&mut h).confirm.is_open(),
        "the confirmation dialog survived the lock"
    );
}
