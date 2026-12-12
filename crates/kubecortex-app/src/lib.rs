//! The KubeCortex AI desktop app as a library, so the shell and the app can be tested with
//! `egui_kittest` and the binary stays a thin `main` (rule C1: the only crate that depends on UI
//! crates).
//!
//! - [`theme`]: tokens, fonts and icons from the mock.
//! - [`shell`]: sidebar, tab bar, scope chips and the freshness line.
//! - [`screens`]: the Namespaces and Pods lists and the states they share.
//! - [`confirm`]: the confirmation dialog for cluster-changing actions.
//! - [`keymap`]: the one table of key bindings, and the `?` overlay and hint bar drawn from it.
//! - [`palette`]: the `Ctrl+K` command palette.
//! - [`tls`]: the process-wide TLS crypto provider, installed once at start.
//! - [`app`]: owns the `Api`, the open context, the scope and the watches.

pub mod app;
pub mod applog_layer;
pub mod confirm;
mod dock;
mod jobs;
mod jobs_w40;
pub mod keymap;
mod lock;
mod menu;
pub mod palette;
pub mod screens;
pub mod shell;
mod skeleton;
pub mod theme;
mod tick;
pub mod tls;

#[cfg(test)]
mod test_support {
    /// Installs the app's fonts and themes on the first frame and returns false for it, true from
    /// then on. egui applies new fonts at the start of the next frame, so a test must not draw
    /// text (Geist semi-bold is a named family) in the frame that installs them. The real app
    /// installs them before its first frame.
    pub(crate) fn ready(ctx: &egui::Context) -> bool {
        let id = egui::Id::new("test-support-theme-installed");
        if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
            return true;
        }
        crate::theme::install(ctx);
        ctx.data_mut(|d| d.insert_temp(id, true));
        false
    }

    /// Steps until `at` finds the widget in the same place two frames running, so a click lands
    /// on it: kittest clicks where the widget was last drawn, and a row or button that is still
    /// moving (a pane sliding in, a list growing above it) takes the click somewhere else, after
    /// which the test waits for something that never comes. The bound is the same as
    /// `wait_until`'s; it never decides the outcome.
    pub(crate) fn wait_still<S>(
        h: &mut egui_kittest::Harness<'static, S>,
        what: &str,
        at: impl Fn(&egui_kittest::Harness<'static, S>) -> Option<egui::Rect>,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut last = None;
        loop {
            h.step();
            let now = at(h);
            if now.is_some() && now == last {
                return;
            }
            last = now;
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {what} to stop moving"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}
