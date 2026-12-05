//! Opens the Edit YAML screen on an object the UI offers no Edit for, for the screenshots and
//! the tests (a Secret, which the screens never offer to edit).

use kubecortex_core::ObjectRef;

#[cfg(any(test, feature = "demo"))]
impl super::App {
    /// Opens the editor on `target` of the open context, as the detail panels' Edit would.
    /// `false` when the app is not running or `target` is not of the open context.
    pub fn open_editor_for(&mut self, target: ObjectRef) -> bool {
        match &mut self.mode {
            super::Mode::Running(running) if running.current.as_ref() == Some(&target.context) => {
                running.open_editor(target);
                true
            }
            super::Mode::Running(_) | super::Mode::Unavailable(_) => false,
        }
    }
}
