//! lens-oss desktop app entry point. The only crate that depends on UI crates (rule C1).
//!
//! The window is the shell from `design/mock/index.html`: rail, sidebar, tab bar and a content
//! slot. `--demo` runs it on fictional clusters; otherwise it reads the user's kubeconfig.

use lens_api::{ClusterBackend, SrelensBackend};
use lens_core::{Clock, SystemClock};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use lens_app::{app::App, theme};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let demo = std::env::args().any(|arg| arg == "--demo");
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "lens-oss",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            let repaint_ctx = cc.egui_ctx.clone();
            let repaint: lens_api::Repaint = Arc::new(move || repaint_ctx.request_repaint());
            // One clock for the app and its backend, so the restart stamp and the UI agree.
            let clock: Arc<dyn Clock> = Arc::new(SystemClock);
            let app = match make_backend(demo, &clock) {
                Ok(backend) => {
                    let app = App::new(backend, clock, repaint);
                    if demo { demo_protected(app) } else { app }
                }
                Err(error) => App::unavailable(format!("{error:#}")),
            };
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("could not open the window: {e}"))
}

/// The one place the app picks its backend. `--demo` serves fictional clusters (when built with
/// the `demo` feature); otherwise the srelens backend reads the user's kubeconfig files and
/// contacts no cluster until a context is opened (rule D6).
fn make_backend(demo: bool, clock: &Arc<dyn Clock>) -> anyhow::Result<Arc<dyn ClusterBackend>> {
    if demo {
        return demo_backend();
    }
    let paths = kubeconfig_paths(
        std::env::var_os("KUBECONFIG"),
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")),
    )?;
    Ok(Arc::new(SrelensBackend::new_with_clock(
        paths,
        Arc::clone(clock),
    )))
}

#[cfg(feature = "demo")]
#[expect(
    clippy::unnecessary_wraps,
    reason = "same signature as the build without the demo feature"
)]
fn demo_backend() -> anyhow::Result<Arc<dyn ClusterBackend>> {
    Ok(Arc::new(lens_api::FixtureBackend::demo()))
}

#[cfg(not(feature = "demo"))]
fn demo_backend() -> anyhow::Result<Arc<dyn ClusterBackend>> {
    anyhow::bail!("this build has no demo mode (built without the `demo` feature)")
}

/// The demo's protected context: the mock's demo data marks `prod-payments` protected, so
/// destructive actions there ask for the typed name. Demo only: there is no settings source for
/// protected contexts yet, and a real run marks none.
fn demo_protected(app: App) -> App {
    let app = app.with_protected([lens_core::ContextId("prod-payments".to_owned())]);
    // The mock's three port forwards, as the fixture would report them (demo only).
    #[cfg(feature = "demo")]
    let app = app.with_demo_forwards();
    app
}

/// The kubeconfig files to read: `KUBECONFIG` split by the OS path separator, else
/// `<home>/.kube/config`. Reads no file.
fn kubeconfig_paths(
    kubeconfig: Option<OsString>,
    home: Option<OsString>,
) -> anyhow::Result<Vec<PathBuf>> {
    if let Some(value) = kubeconfig.filter(|v| !v.is_empty()) {
        let paths: Vec<PathBuf> = std::env::split_paths(&value)
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if !paths.is_empty() {
            return Ok(paths);
        }
    }
    match home.filter(|h| !h.is_empty()) {
        Some(home) => Ok(vec![PathBuf::from(home).join(".kube").join("config")]),
        None => anyhow::bail!("no kubeconfig location: set KUBECONFIG, or HOME for ~/.kube/config"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from the kubectl documentation on KUBECONFIG ("a list of paths"
    // separated by the OS path-list separator) and the default ~/.kube/config.
    #[test]
    fn kubeconfig_env_splits_by_the_os_separator() {
        let joined = std::env::join_paths(["/tmp/a.yaml", "/tmp/b.yaml"]).expect("joinable");
        let paths = kubeconfig_paths(Some(joined), Some("/home/u".into())).expect("paths");
        assert_eq!(
            paths,
            vec![PathBuf::from("/tmp/a.yaml"), PathBuf::from("/tmp/b.yaml")]
        );
    }

    #[test]
    fn falls_back_to_home_kube_config() {
        let paths = kubeconfig_paths(None, Some("/home/u".into())).expect("paths");
        assert_eq!(paths, vec![PathBuf::from("/home/u/.kube/config")]);
        let empty = kubeconfig_paths(Some(OsString::new()), Some("/home/u".into())).expect("paths");
        assert_eq!(empty, paths);
    }

    #[test]
    fn no_kubeconfig_and_no_home_is_an_error() {
        assert!(kubeconfig_paths(None, None).is_err());
    }
}
