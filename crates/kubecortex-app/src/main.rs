//! KubeCortex AI desktop app entry point. The only crate that depends on UI crates (rule C1).
//!
//! The window is the shell from `design/mock/index.html`: sidebar, tab bar and a content
//! slot. `--demo` runs it on fictional clusters; otherwise it reads the user's kubeconfig.

use kubecortex_api::{ClusterBackend, KubeBackend};
use kubecortex_core::{Clock, SystemClock};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use kubecortex_app::{
    app::{App, Services},
    shell::window_frame::Platform,
    theme,
};

fn main() -> anyhow::Result<()> {
    {
        // The console keeps the RUST_LOG filter it always had; the App log keeps INFO and above
        // whatever RUST_LOG says, so the screen is not empty in a normal run.
        use tracing_subscriber::{
            Layer as _, layer::SubscriberExt as _, util::SubscriberInitExt as _,
        };
        tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_filter(tracing_subscriber::EnvFilter::from_default_env()),
            )
            .with(
                kubecortex_app::applog_layer::AppLogLayer::new(kubecortex_api::applog::global())
                    .with_filter(tracing_subscriber::filter::LevelFilter::INFO),
            )
            .init();
    }
    kubecortex_app::tls::install_crypto_provider();
    let demo = std::env::args().any(|arg| arg == "--demo");
    if !demo {
        migrate_from_lensai();
    }
    let options = eframe::NativeOptions {
        viewport: viewport(),
        wgpu_options: wgpu_options(),
        ..eframe::NativeOptions::default()
    };
    eframe::run_native(
        // eframe's first window title (until the app sets its own) and nothing else here.
        "KubeCortex AI",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            let repaint_ctx = cc.egui_ctx.clone();
            let repaint: kubecortex_api::Repaint = Arc::new(move || repaint_ctx.request_repaint());
            // One clock for the app and its backend, so the restart stamp and the UI agree.
            let clock: Arc<dyn Clock> = Arc::new(SystemClock);
            let app = match make_backend(demo, &clock) {
                Ok(backend) => {
                    let services = services(demo);
                    let app = App::with_services(backend, clock, repaint, services);
                    if demo { demo_forwards(app) } else { app }
                }
                Err(error) => App::unavailable(format!("{error:#}")),
            };
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("could not open the window: {e}"))
}

/// The first launch after the rename to KubeCortex AI: the lensAI config, app-id, cache and
/// `~/.lensai` tools directories are copied to the new names when only the old ones exist, before anything reads
/// them. The old ones are kept. Each outcome is logged; a failed copy leaves the old settings to be
/// read in place (`settings_path`).
fn migrate_from_lensai() {
    let config = dirs::config_dir();
    let cache = dirs::cache_dir();
    // `HOME`, as the toolbox reads it for `~/.kubecortex/bin`.
    let home = std::env::var_os("HOME").map(PathBuf::from);
    for outcome in
        kubecortex_api::migrate_renamed_dirs(config.as_deref(), cache.as_deref(), home.as_deref())
    {
        match outcome.result {
            kubecortex_api::DirMigration::Copied => {
                tracing::info!(to = %outcome.to.display(), "copied the lensAI directory");
            }
            kubecortex_api::DirMigration::Failed { reason } => {
                tracing::warn!(%reason, to = %outcome.to.display(), "could not copy the lensAI directory");
            }
            kubecortex_api::DirMigration::AlreadyThere
            | kubecortex_api::DirMigration::NothingToCopy => {}
        }
    }
}

/// The window icon: the 256 px render of `design/icon/final/kubecortex.svg`, decoded by eframe's
/// own PNG loader. The PNG is built into the binary, so a failure to decode it is a build defect;
/// the window then opens with the platform's default icon and the failure is logged.
const WINDOW_ICON_PNG: &[u8] = include_bytes!("../assets/icon/kubecortex-256.png");

/// The main window's viewport: no system title bar (the app draws its own window buttons, moves
/// and resizes the window itself; on macOS the traffic lights stay, over a full-size content
/// view), plus the app icon and the app id the desktop entry (`kubecortex.desktop`) is matched by.
fn viewport() -> egui::ViewportBuilder {
    framed(
        egui::ViewportBuilder::default().with_app_id("kubecortex"),
        Platform::current(),
    )
}

/// `viewport` with the window frame for `platform` (Wave 22, Y4).
fn framed(viewport: egui::ViewportBuilder, platform: Platform) -> egui::ViewportBuilder {
    let viewport = match platform {
        Platform::MacOs => viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false),
        Platform::Windows | Platform::Linux => viewport.with_decorations(false),
    };
    match eframe::icon_data::from_png_bytes(WINDOW_ICON_PNG) {
        Ok(icon) => viewport.with_icon(icon),
        Err(error) => {
            tracing::warn!(%error, "the built-in window icon did not decode; using the default");
            viewport
        }
    }
}

/// The wgpu surface configuration. Presenting does not wait on the compositor (`AutoNoVsync`,
/// which picks Mailbox or Immediate): the default FIFO mode can block in the driver's image
/// acquire when GNOME withholds frame callbacks, and the window then stops painting until the
/// process is killed (egui/winit on Wayland with NVIDIA; see `docs/plans/ux-recheck-freeze.md`).
/// The app repaints only on input or data, so this costs no idle CPU.
fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    eframe::egui_wgpu::WgpuConfiguration {
        surface: eframe::egui_wgpu::SurfaceConfig {
            present_mode: eframe::egui_wgpu::wgpu::PresentMode::AutoNoVsync,
            desired_maximum_frame_latency: Some(2),
        },
        ..eframe::egui_wgpu::WgpuConfiguration::default()
    }
}

/// The one place the app picks its backend. `--demo` serves fictional clusters (when built with
/// the `demo` feature); otherwise the Kubernetes backend reads the user's kubeconfig files and
/// contacts no cluster until a context is opened (rule D6).
fn make_backend(demo: bool, clock: &Arc<dyn Clock>) -> anyhow::Result<Arc<dyn ClusterBackend>> {
    if demo {
        return demo_backend();
    }
    let paths = kubeconfig_paths(
        std::env::var_os("KUBECONFIG"),
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")),
    )?;
    Ok(Arc::new(KubeBackend::new_with_clock(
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
    Ok(Arc::new(kubecortex_api::FixtureBackend::demo()))
}

#[cfg(not(feature = "demo"))]
fn demo_backend() -> anyhow::Result<Arc<dyn ClusterBackend>> {
    anyhow::bail!("this build has no demo mode (built without the `demo` feature)")
}

/// The Wave 7 services. A real run reads and writes `settings.toml` in the user's config
/// directory, has no system sign-in (the lock ships disabled, decision O1(c)). `--demo` keeps its settings in
/// memory, with the mock's protected context and a scripted sign-in, so the lock can be seen
/// without an account.
fn services(demo: bool) -> Services {
    if demo {
        return demo_services();
    }
    // `settings_path` copies the file from the pre-rename `lens-oss/` directory once, so the
    // protected (production) flags it holds are kept (rule A11). The audit log sits beside it.
    let file = dirs::config_dir().map(|dir| kubecortex_api::settings_path(&dir));
    let settings = file
        .as_deref()
        .map(|file| Arc::new(kubecortex_api::SettingsStore::open(file)));
    if let Some(store) = &settings {
        forget_old_git_host_token(Arc::clone(store));
    }
    let audit = file.as_deref().map(kubecortex_api::open_audit_log);
    // The SRE agent's issues and state sit in the config directory beside `settings.toml`.
    let sre_dir = dirs::config_dir().map(|dir| dir.join("kubecortex").join("sre"));
    // Saved changes (Timeline, History tabs) sit in the data folder, one file per context.
    let history_dir = dirs::data_dir().map(|dir| dir.join("kubecortex").join("history"));
    Services {
        settings,
        audit,
        sre_dir,
        history_dir,
        ..Services::default()
    }
}

/// The GitHub token the dropped Settings > Git hosts pane kept: removed best effort, off the UI
/// thread (the keychain may block), and only when the settings still have that pane's table. It
/// logs its own outcome.
fn forget_old_git_host_token(store: Arc<kubecortex_api::SettingsStore>) {
    let spawned = std::thread::Builder::new()
        .name("forget-git-host-token".to_owned())
        .spawn(move || kubecortex_api::forget_git_host_token(&store));
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start removing the old Git host token");
    }
}

#[cfg(feature = "demo")]
fn demo_services() -> Services {
    use kubecortex_api::{FixtureAuthenticator, FixtureSignIn, SettingsStore};
    let mut settings = kubecortex_core::Settings::default();
    // The mock's demo data marks `prod-payments` protected, so destructive actions there ask for
    // the typed name.
    settings.protected.insert("prod-payments".to_owned());
    Services {
        settings: Some(Arc::new(SettingsStore::in_memory(settings))),
        authenticator: Some(Arc::new(FixtureAuthenticator::new([
            FixtureSignIn::Cancel,
            FixtureSignIn::Accept,
        ]))),
        audit: None,
        toolbox: None,
        app_log: None,
        sre_triage: None,
        sre_dir: None,
        history_dir: None,
        live_probe: None,
    }
}

#[cfg(not(feature = "demo"))]
fn demo_services() -> Services {
    Services::default()
}

/// The mock's three port forwards, as the fixture would report them (demo only).
#[cfg_attr(
    not(feature = "demo"),
    expect(
        clippy::missing_const_for_fn,
        reason = "empty without the demo feature"
    )
)]
fn demo_forwards(app: App) -> App {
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

    // provenance: derived from design/icon/final/README.md: the window icon is the 256 px render,
    // square RGBA. Checks the bundled bytes decode with eframe's loader and land on the viewport.
    #[test]
    fn the_window_icon_is_the_256_px_render() {
        let icon = eframe::icon_data::from_png_bytes(WINDOW_ICON_PNG).expect("icon decodes");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        assert!(viewport().icon.is_some());
    }

    // provenance: derived from the desktop entry installed as `kubecortex.desktop`
    // (design/icon/final/README.md): GNOME matches a Wayland window to its entry by app id, so the
    // id must equal the entry's basename for the dock to show the app icon.
    #[test]
    fn the_window_app_id_matches_the_desktop_entry() {
        assert_eq!(viewport().app_id.as_deref(), Some("kubecortex"));
    }

    // provenance: derived from the field reports in docs/plans/ux-recheck-freeze.md (FIFO present
    // blocks on Wayland when frame callbacks stop): the surface must not use a vsync-waiting mode.
    #[test]
    fn the_surface_does_not_wait_on_the_compositor() {
        use eframe::egui_wgpu::wgpu::PresentMode;
        let mode = wgpu_options().surface.present_mode;
        assert!(!matches!(
            mode,
            PresentMode::AutoVsync | PresentMode::Fifo | PresentMode::FifoRelaxed
        ));
    }

    // provenance: derived from Wave 22 Y4 (design/mock/NOTES.md): no system title bar; Linux and
    // Windows draw their own frame (no decorations), macOS keeps the traffic lights over a
    // full-size content view with the title and title bar hidden.
    #[test]
    fn the_window_frame_follows_the_platform() {
        let base = egui::ViewportBuilder::default;
        for platform in [Platform::Linux, Platform::Windows] {
            let v = framed(base(), platform);
            assert_eq!(v.decorations, Some(false), "{platform:?}");
            assert_eq!(v.fullsize_content_view, None, "{platform:?}");
        }
        let mac = framed(base(), Platform::MacOs);
        assert_eq!(mac.decorations, None);
        assert_eq!(mac.fullsize_content_view, Some(true));
        assert_eq!(mac.titlebar_shown, Some(false));
        assert_eq!(mac.title_shown, Some(false));
    }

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
