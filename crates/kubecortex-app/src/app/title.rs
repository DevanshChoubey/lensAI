//! The window title (UXR-G2): `"<screen> · <context display name> — KubeCortex AI"`, so the system's
//! window switcher can tell two windows apart. It is sent only when it changes.

use super::Running;
use crate::shell::ContextView;
use egui::{Id, Ui, ViewportCommand};

/// The app's name, at the end of every title.
const APP: &str = "KubeCortex AI";

/// The title for the screen on show (none with no tab open) in the context (none before one is
/// opened).
pub(super) fn window_title(screen: Option<&str>, context: Option<&str>) -> String {
    match (screen, context) {
        (Some(screen), Some(context)) => format!("{screen} · {context} — {APP}"),
        (Some(one), None) | (None, Some(one)) => format!("{one} — {APP}"),
        (None, None) => APP.to_owned(),
    }
}

impl Running {
    /// Sends the window title when it differs from the last one sent.
    pub(super) fn send_title(&self, ui: &Ui, views: &[ContextView]) {
        let screen = self.shell.active_label();
        let context = views
            .iter()
            .find(|v| Some(&v.id) == self.current.as_ref())
            .map(|v| v.name.as_str());
        let title = window_title(screen.as_deref(), context);
        let id = Id::new("window-title");
        let sent = ui.ctx().data(|d| d.get_temp::<String>(id));
        if sent.as_deref() != Some(title.as_str()) {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Title(title.clone()));
            ui.ctx().data_mut(|d| d.insert_temp(id, title));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::window_title;

    // derived: the UX recheck's UXR-G2 row (docs/plans/ux-recheck.md): "<screen> · <context
    // display name> — KubeCortex AI", with the fictional names of the mock.
    #[test]
    fn the_title_names_the_screen_and_the_context() {
        assert_eq!(
            window_title(Some("Pods"), Some("staging-eu")),
            "Pods · staging-eu — KubeCortex AI"
        );
    }

    // derived: with nothing to name, only the part there is; with neither, the app's name.
    #[test]
    fn a_missing_part_is_left_out() {
        assert_eq!(
            window_title(None, Some("staging-eu")),
            "staging-eu — KubeCortex AI"
        );
        assert_eq!(window_title(Some("Pods"), None), "Pods — KubeCortex AI");
        assert_eq!(window_title(None, None), "KubeCortex AI");
    }
}
