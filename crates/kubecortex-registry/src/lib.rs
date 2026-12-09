// MIT licensed: see LICENSE-MIT in this crate (keep it).
//! The single place the app registers every backend capability.
//!
//! Each capability is exposed automatically through BOTH the Tauri command
//! bridge (for the WebView) and the MCP server (for external clients). The
//! `every_capability_is_mcp_exposed` test enforces that guarantee.

use std::path::PathBuf;
use std::sync::Arc;

use kubecortex_capability::{Capability, Registry};
use kubecortex_kube::client_cache::ClientCache;
use serde_json::json;

mod catalog;
mod durable;
pub use catalog::{catalog_of, CatalogEntry};
pub mod assistant;
mod extensions;
pub mod github;
mod settings;
pub mod skills;
/// The extension readers' fuzz entry points, for the targets in `fuzz/`. Not an API.
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub use extensions::fuzzing;
/// Installed apps' operations as MCP tools (#574), from [`ExtensionStreams::app_tools`],
/// and what their sidecars' calls are answered with ([`AppTools::serve_sidecars`]).
pub use extensions::sidecars::SidecarHost;
pub use extensions::streams::{ExtensionStreams, OpenStreamOut, INVENTORY_CHANNEL};
pub use extensions::tools::AppTools;
pub use extensions::{
    AppPolicy, Apps, InventoryKey, InventoryLock, InventoryStore, SharedCatalog, SharedPolicy,
    TrustRoot, MAX_POLICY_BYTES,
};
/// Who confirms a sidecar's gated call (#573): a host's own, or `NoConsent`.
pub use kubecortex_plugin_host::sidecar::{
    AppIdentity as SidecarApp, Consent as SidecarConsent, ConsentRequest as SidecarConsentRequest,
    NoConsent,
};
/// Making `.lensai-extension` packages (#562): what a publisher runs before a release, and
/// what `cargo run -p kubecortex-registry --example pack-extension` wraps.
pub mod extension_package {
    pub use crate::extensions::package::{digest_list, pack, MAX_PACKAGE_BYTES};
}
/// The host's metadata for `extension.secretStore`, for a host that renders
/// its confirmation from names it has vetted (#543).
pub use extensions::{declares_secret_setting, SECRET_STORE_ANNOTATIONS};
/// The secret store a host supplies for apps' secret settings (#543), so a
/// host implements it against this crate alone.
pub use kubecortex_plugin_host::{
    NoSecretStore, SecretStore, SecretValue, SECRET_STORE_PERMISSION,
};
pub use settings::default_settings_path;

// Test-only: every consumer of this module — `render_catalog` (regenerated via
// `UPDATE_CATALOG=1 cargo test`), the doc-scan tests below, and mcp_docs.rs's
// own unit tests — runs under `#[cfg(test)]`. Nothing in a normal build calls
// it, so `pub` would be the only thing keeping it from looking dead; gating
// the whole module here is more honest than papering over that with `pub`.
#[cfg(test)]
pub(crate) mod mcp_docs;

/// Sorted id + annotation-flag projection of the live registry, emitted to a
/// committed JSON so the frontend palette audit can cross-check it without
/// linking Rust. See `capability_catalog_json_is_in_sync`.
pub fn capability_catalog() -> Vec<CatalogEntry> {
    catalog_of(&build_registry())
}

pub use kubecortex_kube::connect::{default_kubeconfig_dir, managed_kubeconfig_files};

/// The STATIC kubeconfig sources: every `$KUBECONFIG` entry, else
/// `$HOME/.kube/config`.
///
/// Deliberately excludes the app's managed folder. That folder's contents
/// change while the app runs, and this result gets captured by long-lived
/// consumers — the capability registry snapshots it once at build time — so
/// folding volatile content in here means a file deleted at runtime is
/// reintroduced on every later call and never goes away. Callers that want the
/// managed folder as well should use [`all_kubeconfig_paths`], which resolves
pub fn kubeconfig_paths_in_home(home: &std::path::Path) -> Vec<PathBuf> {
    let dot_kube = home.join(".kube");
    let mut paths = vec![dot_kube.join("config")];
    if dot_kube.is_dir() {
        for file in kubecortex_kube::connect::discover_kubeconfig_files_in(&dot_kube) {
            if !paths.contains(&file) {
                paths.push(file);
            }
        }
    }
    paths
}

/// it at call time.
pub fn default_kubeconfig_paths() -> Vec<PathBuf> {
    if let Some(value) = std::env::var_os("KUBECONFIG") {
        let paths = std::env::split_paths(&value)
            .filter(|path| !path.as_os_str().is_empty())
            .collect::<Vec<_>>();
        if !paths.is_empty() {
            return paths;
        }
    }
    // `HOME` first, so a deliberate override keeps working on every platform
    // — including the Windows shells (Git Bash, MSYS, WSL interop) that set it
    // on purpose. Then `dirs::home_dir()`, which is the only one of the two
    // that answers on stock Windows: `HOME` is not part of the Windows
    // environment, so reading it alone yielded an EMPTY string and this
    // resolved to a relative `.kube/config` — searched in whatever directory
    // the app happened to be started from. A Windows user therefore saw zero
    // contexts unless they set `KUBECONFIG` themselves. The desktop app shares
    // this function, so it had the same blind spot.
    let home = std::env::var("HOME")
        .ok()
        .filter(|home| !home.trim().is_empty())
        .map(PathBuf::from)
        .or_else(dirs::home_dir)
        .unwrap_or_default();
    kubeconfig_paths_in_home(&home)
}

/// Every kubeconfig source as of RIGHT NOW: the static ones plus whatever is
/// currently in the app's managed folder.
///
/// For callers that resolve paths per operation (a terminal, a helm command,
/// the initial client cache). Anything that captures its result for later
/// reuse wants [`default_kubeconfig_paths`] plus a live folder read instead.
pub fn all_kubeconfig_paths() -> Vec<PathBuf> {
    let mut paths = default_kubeconfig_paths();
    for managed in kubecortex_kube::connect::managed_kubeconfig_files() {
        if !paths.contains(&managed) {
            paths.push(managed);
        }
    }
    paths
}

#[cfg(test)]
pub fn default_kubeconfig_path() -> PathBuf {
    default_kubeconfig_paths()
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// Blocking HTTP GET for Toolbox tool downloads (public: the desktop Toolbox screen installs
/// through `kubecortex-api`, which passes this as the fetcher). Called only from inside
/// `spawn_blocking` (the install capabilities), so blocking here is fine. A
/// non-2xx or transport error maps to the retryable `Download` variant.
pub fn http_get(url: &str) -> Result<Vec<u8>, kubecortex_kube::toolbox_install::InstallError> {
    use kubecortex_kube::toolbox_install::{
        ambient_github_token, github_api_wants_auth, InstallError,
    };
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("kubecortex/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| InstallError::Download(e.to_string()))?;
    let mut req = client.get(url);
    // Same rule as the desktop's progress fetch, from the same predicate:
    // api.github.com lookups authenticate with an ambient GITHUB_TOKEN so CI
    // (whose anonymous pool 403s intermittently) stays reliable; the token
    // never rides to other hosts.
    if github_api_wants_auth(url) {
        if let Some(token) = ambient_github_token() {
            req = req.bearer_auth(token);
        }
    }
    let resp = req
        .send()
        .map_err(|e| InstallError::Download(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(InstallError::Download(format!(
            "{} for {url}",
            resp.status()
        )));
    }
    resp.bytes()
        .map(|b| b.to_vec())
        .map_err(|e| InstallError::Download(e.to_string()))
}

/// Run a managed tool with args, mapping a non-zero exit (with stderr) to a
/// retryable error. Used for krew's self-bootstrap; called inside spawn_blocking.
///
/// Public (not `pub(crate)`) because the desktop crate's streaming toolbox
/// install (`toolbox.rs`) reuses this same helper via the re-export in
/// `apps/desktop/src-tauri/src/capabilities.rs`.
pub fn run_tool(
    bin: &std::path::Path,
    args: &[&str],
) -> Result<(), kubecortex_kube::toolbox_install::InstallError> {
    use kubecortex_kube::toolbox_install::InstallError;
    let output = std::process::Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| InstallError::Download(e.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(InstallError::Download(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }
}

/// Run `kubectl-krew` with args, returning stdout (or stderr as an error).
/// Prefers the krew shim under `~/.krew/bin`, falling back to PATH. Called
/// inside spawn_blocking by the plugin capabilities.
fn run_krew(args: &[&str]) -> Result<String, kubecortex_kube::toolbox_install::InstallError> {
    use kubecortex_kube::toolbox_install::InstallError;
    let shim = kubecortex_kube::toolbox::krew_bin_dir().join("kubectl-krew");
    let bin = if shim.is_file() {
        shim
    } else {
        std::path::PathBuf::from("kubectl-krew")
    };
    let output = std::process::Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| InstallError::Download(e.to_string()))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(InstallError::Download(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }
}

/// Probe a managed tool's version by running it and scanning for a semver.
/// Each tool prints its version differently, so we pass tool-specific flags and
/// let `first_semver` pull the `vX.Y.Z` out of whatever text comes back.
fn tool_version(name: &str, path: &std::path::Path) -> Option<String> {
    let args: &[&str] = match name {
        "kubectl" => &["version", "--client", "-o", "json"],
        "helm" => &["version", "--short"],
        _ => &["version"], // krew and any future tool
    };
    let output = std::process::Command::new(path).args(args).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    kubecortex_kube::toolbox::first_semver(&text)
}

/// Build the registry with a freshly-created client cache. Used by the MCP
/// stdio binary, which doesn't need to share the cache with watch tasks.
pub fn build_registry() -> Registry {
    build_registry_with(ClientCache::new_many(default_kubeconfig_paths()))
}

/// Build the registry using a caller-provided client cache AND kubeconfig
/// paths — for a host whose kubeconfigs are all one person's (the TUI, tests).
/// A web user's registry is [`build_registry_for_user`].
pub fn build_registry_with_paths(
    cache: Arc<ClientCache>,
    kubeconfig_paths: Vec<PathBuf>,
) -> Registry {
    build_registry_with_paths_and_settings(cache, kubeconfig_paths, None)
}

/// Build one web user's registry (#515): the host capabilities over their own
/// kubeconfig files, and the apps capabilities over `apps` — their own inventory
/// and the catalog the server shares between its users.
///
/// No desktop settings: web settings are per-user SQLite rows, served by the
/// server's own settings API rather than by a capability. No secret store
/// either: the web host has none per user yet (#522), so `extension.secretStore`
/// is not registered, and `extensions.list` reports the store unavailable.
///
/// And `k8s.listContexts` over their own kubeconfigs only: every user's
/// registry runs in one process as one UID, so a file a caller names could be
/// another user's kubeconfig, and the managed kubeconfig folder is the server
/// host's.
///
/// `network.http` only when `apps` are held to an administrator's policy whose
/// ceiling names a host (#578): each request then leaves from the shared server,
/// so it goes only where the policy lets it, over HTTPS.
pub fn build_registry_for_user(
    cache: Arc<ClientCache>,
    kubeconfig_paths: Vec<PathBuf>,
    apps: Apps,
) -> Registry {
    let network = if apps.has_network_ceiling() {
        BrokeredNetwork::Ceiling
    } else {
        BrokeredNetwork::Off
    };
    build_with(
        cache,
        kubeconfig_paths,
        Some(apps),
        None,
        network,
        Kubeconfigs::OwnOnly,
    )
    .0
}

/// Which kubeconfig files a registry's `k8s.listContexts` may reach.
#[derive(Clone, Copy)]
enum Kubeconfigs {
    /// The registry's own, the app's managed folder, and any file the caller
    /// names: a desktop, TUI or MCP host, where all of them are the person's.
    Local,
    /// The registry's own and nothing else: a web user's.
    OwnOnly,
}

/// Build a registry and optionally add the durable desktop settings surface.
/// Web-server registries omit it because web settings are per-user SQLite
/// rows; desktop GUI and MCP callers pass the stable desktop settings path.
pub fn build_registry_with_paths_and_settings(
    cache: Arc<ClientCache>,
    kubeconfig_paths: Vec<PathBuf>,
    settings_path: Option<PathBuf>,
) -> Registry {
    build_registry_and_app_streams(cache, kubeconfig_paths, settings_path).0
}

/// [`build_registry_with_paths_and_settings`], with `secrets` keeping apps'
/// secret settings (#543). The desktop passes its vault; a build with no
/// store refuses to keep a secret, and says why.
pub fn build_registry_with_paths_settings_and_secrets(
    cache: Arc<ClientCache>,
    kubeconfig_paths: Vec<PathBuf>,
    settings_path: Option<PathBuf>,
    secrets: Arc<dyn SecretStore>,
) -> Registry {
    build_registry_app_streams_and_secrets(cache, kubeconfig_paths, settings_path, secrets).0
}

/// The desktop build, plus the app streams (#565) its host opens streams
/// through. `None` when there is no settings path, so no apps either.
pub fn build_registry_and_app_streams(
    cache: Arc<ClientCache>,
    kubeconfig_paths: Vec<PathBuf>,
    settings_path: Option<PathBuf>,
) -> (Registry, Option<Arc<ExtensionStreams>>) {
    build_registry_app_streams_and_secrets(
        cache,
        kubeconfig_paths,
        settings_path,
        Arc::new(kubecortex_plugin_host::NoSecretStore),
    )
}

/// [`build_registry_and_app_streams`], with `secrets` keeping apps' secret
/// settings (#543). A store the host does not have is
/// [`kubecortex_plugin_host::NoSecretStore`], which stores and deletes nothing.
pub fn build_registry_app_streams_and_secrets(
    cache: Arc<ClientCache>,
    kubeconfig_paths: Vec<PathBuf>,
    settings_path: Option<PathBuf>,
    secrets: Arc<dyn SecretStore>,
) -> (Registry, Option<Arc<ExtensionStreams>>) {
    build_desktop(
        cache,
        kubeconfig_paths,
        settings_path,
        secrets,
        TrustRoot::pinned(),
    )
}

/// [`build_registry_with_paths_and_settings`], with the apps' catalog and publisher
/// signatures verified against `trust` rather than the root this build pins (#559): for
/// the end-to-end suite, whose catalog a test root signs.
pub fn build_registry_with_paths_settings_and_trust(
    cache: Arc<ClientCache>,
    kubeconfig_paths: Vec<PathBuf>,
    settings_path: PathBuf,
    trust: TrustRoot,
) -> Registry {
    build_desktop(
        cache,
        kubeconfig_paths,
        Some(settings_path),
        Arc::new(kubecortex_plugin_host::NoSecretStore),
        trust,
    )
    .0
}

fn build_desktop(
    cache: Arc<ClientCache>,
    kubeconfig_paths: Vec<PathBuf>,
    settings_path: Option<PathBuf>,
    secrets: Arc<dyn SecretStore>,
    trust: TrustRoot,
) -> (Registry, Option<Arc<ExtensionStreams>>) {
    // The desktop keeps its apps in one file beside its settings.
    let apps = settings_path
        .as_ref()
        .map(|path| Apps::with_trust(path.with_extension("extensions.json"), trust));
    let (mut reg, app_streams) = build_with(
        cache,
        kubeconfig_paths,
        apps,
        Some(secrets),
        BrokeredNetwork::Desktop,
        Kubeconfigs::Local,
    );
    if let Some(path) = settings_path {
        settings::register(&mut reg, path);
    }
    (reg, app_streams)
}

/// Every host capability, and the apps capabilities over `apps` when there are
/// any: with `secrets` keeping their secret settings, or with no way to keep
/// one when there is no store at all (`None`, the web host).
fn build_with(
    cache: Arc<ClientCache>,
    kubeconfig_paths: Vec<PathBuf>,
    apps: Option<Apps>,
    secrets: Option<Arc<dyn SecretStore>>,
    network: BrokeredNetwork,
    kubeconfigs: Kubeconfigs,
) -> (Registry, Option<Arc<ExtensionStreams>>) {
    let mut reg = Registry::new();

    reg.register(Capability::read_only(
        "ping",
        "health check; echoes the input back as { pong: <input> }",
        |input| async move { Ok(json!({ "pong": input })) },
    ));
    reg.register(match kubeconfigs {
        Kubeconfigs::Local => skills::skills_get_capability(None),
        Kubeconfigs::OwnOnly => skills::skills_get_builtin_only_capability(),
    });

    reg.register(match kubeconfigs {
        Kubeconfigs::Local => kubecortex_kube::contexts::list_contexts_capability(
            cache.clone(),
            kubeconfig_paths.clone(),
            kubecortex_kube::connect::default_kubeconfig_dir(),
        ),
        Kubeconfigs::OwnOnly => kubecortex_kube::contexts::list_own_contexts_capability(
            cache.clone(),
            kubeconfig_paths.clone(),
        ),
    });
    reg.register(kubecortex_kube::contexts::delete_context_capability(
        cache.clone(),
    ));

    reg.register(kubecortex_kube::toolbox::diagnose_context_capability(
        kubeconfig_paths.clone(),
        kubecortex_kube::toolbox::SearchPaths::from_env(),
        |path| path.is_file(),
    ));
    reg.register(kubecortex_kube::toolbox::install_kubectl_capability(
        kubecortex_kube::toolbox::kubecortex_bin_dir(),
        http_get,
    ));
    reg.register(kubecortex_kube::toolbox::install_helm_capability(
        kubecortex_kube::toolbox::kubecortex_bin_dir(),
        http_get,
    ));
    reg.register(kubecortex_kube::toolbox::install_krew_capability(
        std::env::temp_dir(),
        http_get,
        run_tool,
    ));
    reg.register(kubecortex_kube::toolbox::status_capability(
        kubecortex_kube::toolbox::SearchPaths::from_env(),
        vec![
            kubecortex_kube::toolbox::kubecortex_bin_dir(),
            kubecortex_kube::toolbox::krew_bin_dir(),
        ],
        |path| path.is_file(),
        tool_version,
    ));
    reg.register(kubecortex_kube::toolbox::search_plugins_capability(
        run_krew,
    ));
    reg.register(kubecortex_kube::toolbox::install_plugin_capability(
        run_krew,
    ));
    reg.register(kubecortex_kube::toolbox::upgrade_plugin_capability(
        run_krew,
    ));
    reg.register(kubecortex_kube::toolbox::remove_plugin_capability(run_krew));

    reg.register(kubecortex_kube::connect::cluster_info_capability(
        cache.clone(),
    ));
    // The overview rail's control-plane facts. Deliberately separate from the
    // reachability probe above, which runs for every cluster on every launch.
    reg.register(kubecortex_kube::connect::cluster_facts_capability(
        cache.clone(),
    ));
    // Add-cluster form support (desktop + web): synthesize a kubeconfig from
    // form fields, and probe a kubeconfig's reachability before saving it.
    reg.register(kubecortex_kube::cluster_synth::synthesize_cluster_capability());
    reg.register(kubecortex_kube::connect::test_cluster_connection_capability());
    reg.register(kubecortex_kube::workloads::list_namespaces_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::workloads::list_pods_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::workload_images::list_workload_images_capability(cache.clone()));
    reg.register(kubecortex_kube::workloads::pods_for_selector_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::workloads::pods_on_node_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::logs::pod_logs_capability(cache.clone()));
    reg.register(kubecortex_kube::endpoint_query::query_pod_endpoint_capability(cache.clone()));
    reg.register(kubecortex_kube::deployments::list_deployments_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::deployments::list_replicasets_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::statefulsets::list_statefulsets_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::daemonsets::list_daemonsets_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::jobs::list_jobs_capability(cache.clone()));
    reg.register(kubecortex_kube::cronjobs::list_cronjobs_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::cronjobs::cronjob_set_suspend_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::cronjobs::cronjob_trigger_now_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::configmaps::list_configmaps_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::secrets::list_secrets_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::resourcequotas::list_resourcequotas_capability(cache.clone()));
    reg.register(kubecortex_kube::limitranges::list_limitranges_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::services::list_services_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::ingresses::list_ingresses_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::endpoints::list_endpoints_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::endpointslices::list_endpointslices_capability(cache.clone()));
    reg.register(kubecortex_kube::networkpolicies::list_networkpolicies_capability(cache.clone()));
    reg.register(kubecortex_kube::pvcs::list_pvcs_capability(cache.clone()));
    reg.register(kubecortex_kube::pvcs::pods_for_pvc_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::persistentvolumes::list_pvs_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::storageclasses::list_storageclasses_capability(cache.clone()));
    reg.register(kubecortex_kube::serviceaccounts::list_serviceaccounts_capability(cache.clone()));
    reg.register(
        kubecortex_kube::serviceaccounts::pods_for_service_account_capability(cache.clone()),
    );
    reg.register(
        kubecortex_kube::serviceaccounts::bindings_for_service_account_capability(cache.clone()),
    );
    reg.register(kubecortex_kube::roles::list_roles_capability(cache.clone()));
    reg.register(kubecortex_kube::roles::list_clusterroles_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::rolebindings::list_rolebindings_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::rolebindings::list_clusterrolebindings_capability(cache.clone()));
    reg.register(kubecortex_kube::actions::delete_pod_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::actions::evict_pod_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::actions::delete_resource_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::actions::scale_capability(cache.clone()));
    reg.register(kubecortex_kube::actions::rollout_restart_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::deployments::rollout_undo_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::actions::update_config_data_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::actions::cordon_node_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::actions::drain_node_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::debug::debug_pod_capability(cache.clone()));
    reg.register(kubecortex_kube::debug::node_debug_pod_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::events::list_events_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::changed::list_changes_capability(
        cache.clone(),
    ));
    // Why a `k8s.listChanges` rollout happened: its Argo sync's GitHub PRs.
    // Desktop only, like `network.http` (#568): on the web host the request
    // would leave from the shared server, with the server's GITHUB_TOKEN,
    // for whichever user asked.
    if network == BrokeredNetwork::Desktop {
        reg.register(github::rollout_cause_capability());
    }
    reg.register(kubecortex_kube::metrics::node_metrics_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::metrics::pod_metrics_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::pod_count::pod_count_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::pod_overview::pod_overview_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::service_health::service_health_probe_capability(cache.clone()));
    reg.register(kubecortex_kube::why_not_ready::why_not_ready_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::why_pending::why_pending_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::topology::topology_graph_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::lineage::resource_tree_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::topology::topology_probe_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::prometheus::prometheus_discover_capability(
        cache.clone(),
    ));
    // No `k8s.prometheusQuery`: free PromQL is never a capability (Wave 16, owner decision
    // 2026-12-01); metrics are named queries in kubecortex-api.
    reg.register(kubecortex_kube::connections::pod_connections_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::nodes::list_nodes_capability(cache.clone()));
    reg.register(kubecortex_kube::nodes::node_capacity_overview_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::node_inspector::node_inspect_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::gpu_info::gpu_inventory_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::node_ssh::node_service_status_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::node_ssh::node_journal_logs_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::node_ssh::node_runtime_diagnostics_capability(cache.clone()));
    reg.register(kubecortex_kube::node_ssh::node_service_restart_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::manifest::get_manifest_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::manifest::get_object_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::secrets::get_secret_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::manifest::apply_manifest_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::manifest::validate_manifest_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::manifest::diff_manifest_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::manifest::diff_secret_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::access::can_i_capability(cache.clone()));
    // Collections (#881, #885): pure matching over what the caller hands in.
    // For KubeCortex's own views only for now: the collections live in the UI's
    // settings, so an agent has nothing to pass them.
    reg.register(kubecortex_kube::collections::validate_capability().only_in_the_ui());
    reg.register(kubecortex_kube::collections::resolve_namespaces_capability().only_in_the_ui());
    reg.register(kubecortex_kube::collections::match_names_capability().only_in_the_ui());
    // The kinds a collection's resource filter may name (#885), offered by
    // its editor.
    reg.register(
        kubecortex_kube::collections::list_api_kinds_capability(cache.clone()).only_in_the_ui(),
    );
    reg.register(kubecortex_kube::schema::open_api_schema_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::gitops::resource_capability(cache.clone()));
    // The host action primitives an app's manifest binds as `actions` (#549).
    // They are host capabilities like any other — one MCP tool and one catalog
    // row each.
    for primitive in kubecortex_kube::action_primitives::capabilities(cache.clone()) {
        reg.register(primitive);
    }
    reg.register(kubecortex_kube::crds::list_crds_capability(cache.clone()));
    reg.register(kubecortex_kube::crds::list_custom_resource_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm::list_helm_releases_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm::get_helm_release_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm_cli::helm_version_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm_cli::helm_template_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm_cli::helm_install_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm_cli::helm_upgrade_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm_cli::helm_rollback_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm_cli::helm_uninstall_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm_cli::helm_repo_add_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm_cli::helm_repo_update_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::helm_cli::helm_search_repo_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::manifest::list_resource_capability(
        cache.clone(),
    ));
    reg.register(kubecortex_kube::count::count_resources_capability(
        cache.clone(),
    ));

    let mut app_streams = None;
    if let Some(apps) = apps {
        let mut core = reg.clone();
        for capability in broker_only(cache.clone(), network) {
            core.register(capability);
        }
        let core = Arc::new(core);
        app_streams = Some(match secrets {
            Some(secrets) => {
                extensions::register_with_secrets(&mut reg, apps, core, cache, secrets)
            }
            None => extensions::register_without_secrets(&mut reg, apps, core, cache),
        });
    }

    (reg, app_streams)
}

/// Whether an apps registry's broker may send `network.http` requests (#568).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BrokeredNetwork {
    /// The desktop: a request leaves from the person's own computer, as their browser's
    /// would.
    Desktop,
    /// The web host: a request would leave from the shared server — from its network
    /// position, and to its loopback — so there is none.
    Off,
    /// The web host whose administrator's policy names hosts `network.http` may reach
    /// (#578): a request leaves from the shared server, but every request and redirect
    /// is held to that ceiling, over HTTPS, on every call.
    Ceiling,
}

/// The capabilities only the extension broker calls. Kept out of the registry the
/// catalog and MCP are built from, so neither offers them: the CRD check an app read
/// makes first, `network.http` (#568), which called directly would fetch any URL, and
/// the pod capabilities (#567), which run only as app streams.
fn broker_only(cache: Arc<ClientCache>, network: BrokeredNetwork) -> Vec<Capability> {
    let mut capabilities = vec![extensions::crd::check_capability(cache)];
    capabilities.push(extensions::jobs::capability());
    if network != BrokeredNetwork::Off {
        capabilities.push(extensions::network::capability());
    }
    // Logs, exec and port-forwards (#567) on both hosts, so an app that binds them
    // installs on either: they run only as app streams, which the web host refuses
    // until it runs them (#727), and each view says so.
    capabilities.extend(extensions::pods::capabilities());
    capabilities
}

/// Build the registry using a caller-provided client cache with the host's
/// default kubeconfig discovery (desktop + MCP behavior, unchanged).
pub fn build_registry_with(cache: Arc<ClientCache>) -> Registry {
    let settings = default_settings_path();
    build_registry_with_paths_and_settings(cache, default_kubeconfig_paths(), settings)
}

/// The real resource kind resolver, over `kubecortex_kube::manifest::gvk_for`.
///
/// `Secret` is excluded deliberately: it is the one read-only kind that is
/// consent-gated (`k8s.getSecret` is `SENSITIVE_READ`), and resource reads must
/// never trip the consent gate — clients auto-fetch resources to populate
/// context, so a confirm dialog there would be a consent-fatigue vector.
pub fn kind_resolver() -> std::sync::Arc<dyn kubecortex_capability_mcp::resources::KindResolver> {
    struct GvkKinds;
    impl kubecortex_capability_mcp::resources::KindResolver for GvkKinds {
        fn canonical_kind(&self, kind: &str) -> String {
            kubecortex_kube::manifest::gvk_for(kind)
                .map(|(gvk, _)| gvk.kind)
                .unwrap_or_else(|| kind.to_string())
        }

        fn scope(&self, kind: &str) -> Option<kubecortex_capability_mcp::resources::KindScope> {
            use kubecortex_capability_mcp::resources::KindScope;
            if kind == "Secret" {
                return None;
            }
            kubecortex_kube::manifest::gvk_for(kind).map(|(_, namespaced)| {
                if namespaced {
                    KindScope::Namespaced
                } else {
                    KindScope::ClusterScoped
                }
            })
        }
    }
    std::sync::Arc::new(GvkKinds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_capability_mcp::completeness::assert_every_capability_has_a_tool;
    use kubecortex_capability_mcp::McpServer;
    use std::sync::Arc;

    #[test]
    fn every_capability_is_mcp_exposed() {
        let reg = build_registry();
        let server = McpServer::new(Arc::new(reg.clone()));
        assert_eq!(assert_every_capability_has_a_tool(&reg, &server), Ok(()));
        kubecortex_capability_mcp::completeness::assert_mutating_capabilities_are_gated(&reg);
    }

    /// #920: Cursor drops the whole tool list when one `inputSchema` fails the MCP
    /// SDK's validation, so every tool `tools/list` serves must pass it.
    #[tokio::test]
    async fn every_listed_tool_has_an_object_input_schema() {
        let server = McpServer::new(Arc::new(build_registry()));
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let resp = kubecortex_capability_mcp::stdio::handle_request(
            &server,
            &request,
            kubecortex_capability_mcp::Transport::Http,
        )
        .await
        .unwrap();
        let tools = resp["result"]["tools"].as_array().unwrap();
        assert_eq!(
            kubecortex_capability_mcp::completeness::assert_every_input_schema_is_an_object(tools),
            Ok(())
        );
    }

    /// A page of `k8s.podLogs` is built to fit the MCP server's cap on one
    /// read-only answer, which `agent_text` would otherwise refuse whole.
    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn a_log_page_fits_the_mcp_result_cap() {
        assert!(
            kubecortex_kube::log_pages::MAX_ANSWER_BYTES
                <= kubecortex_capability_mcp::MAX_RESULT_BYTES
        );
    }

    /// #574: every installed app's reader, declared action and sidecar operation is
    /// an MCP tool — and a pod binding, a session a view opens, is not — and the app
    /// tools meet every rule the host's own capabilities do: listed, gated when they
    /// mutate, at an impact that agrees with the gate, and with a renderable host
    /// sentence wherever they are gated.
    #[tokio::test]
    async fn every_installed_apps_operation_is_mcp_exposed() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let (reg, streams) = build_registry_and_app_streams(
            ClientCache::new_many(vec![]),
            vec![],
            Some(dir.path().join("settings.json")),
        );
        let configure = |input: serde_json::Value| reg.invoke("extensions.configure", input);
        configure(json!({"action": "unsignedApps", "allowUnsignedApps": true}))
            .await
            .unwrap();
        let mut sources: Vec<serde_json::Value> = [
            include_str!("../../../testdata/backend/examples/extensions/argocd.json"),
            include_str!("../../../testdata/backend/examples/extensions/flux.json"),
        ]
        .iter()
        .map(|source| {
            let mut value: serde_json::Value = serde_json::from_str(source).unwrap();
            let id = value["id"]
                .as_str()
                .unwrap()
                .replace("org.lensai.", "org.example.");
            value["id"] = json!(id);
            value
        })
        .collect();
        sources.push(json!({
            "id": "org.example.releases", "name": "Releases", "version": "0.1.0",
            "lensaiApiVersion": "^0.5", "kind": "declarative",
            "permissions": [{"capability": "network.http", "hosts": ["api.github.com"]},
                "k8s.listDeployments", {"capability": "k8s.streamLogs", "namespaces": ["web"]}],
            "capabilities": [
                {"name": "latest", "title": "Latest release", "target": "network.http",
                 "arguments": {"url": "https://api.github.com", "path": "/repos/DevanshChoubey/lensAI/releases/latest"},
                 "inputs": []},
                {"name": "deployments", "title": "Deployments", "target": "k8s.listDeployments",
                 "arguments": {}, "inputs": ["context", "namespace"]},
                {"name": "logs", "title": "Logs", "target": "k8s.streamLogs",
                 "arguments": {}, "inputs": []}],
            "contributions": {"pages": [], "detailTabs": [], "detailLinks": []}
        }));
        for source in &sources {
            let grants: Vec<String> = source["permissions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_str().or(p["capability"].as_str()).unwrap().to_owned())
                .collect();
            configure(
                json!({"action": "install", "manifest": source.to_string(), "grants": grants}),
            )
            .await
            .unwrap_or_else(|e| panic!("{}: {e}", source["id"]));
        }
        // An executable app, from a package carrying a binary for every platform.
        let package = tempfile::tempdir().unwrap();
        let binaries: serde_json::Map<String, serde_json::Value> =
            kubecortex_plugin_host::SIDECAR_PLATFORMS
                .iter()
                .map(|platform| {
                    let path = format!("bin/{platform}/scanner");
                    let file = package.path().join(&path);
                    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                    std::fs::write(file, b"#!/bin/false\n").unwrap();
                    (platform.to_string(), json!(path))
                })
                .collect();
        let scanner = json!({
            "id": "org.example.scanner", "name": "Scanner", "version": "1.0.0",
            "lensaiApiVersion": "^0.6", "kind": "executable", "permissions": [], "capabilities": [],
            "sidecar": {"binaries": binaries, "operations": [
                {"name": "scan", "title": "Scan an image",
                 "inputs": [{"name": "image", "type": "string", "required": true}]}]},
            "contributions": {"pages": [], "detailTabs": [], "detailLinks": []}
        });
        std::fs::write(package.path().join("extension.json"), scanner.to_string()).unwrap();
        std::fs::write(
            package.path().join("digests.json"),
            extension_package::digest_list(package.path()).unwrap(),
        )
        .unwrap();
        let archive = extension_package::pack(package.path()).unwrap();
        configure(json!({"action": "installPackage", "grants": [],
            "package": base64::engine::general_purpose::STANDARD.encode(archive)}))
        .await
        .unwrap();

        let tools = streams.unwrap().app_tools();
        let server = McpServer::new(Arc::new(reg.clone())).with_app_tools(tools.clone());
        let snapshot = kubecortex_capability_mcp::ToolSource::tools(&*tools).await;
        let listed = reg.invoke("extensions.list", json!({})).await.unwrap();
        let mut operations = Vec::new();
        let mut sessions = Vec::new();
        for app in listed["plugins"].as_array().unwrap() {
            let manifest = &app["manifest"];
            let id = manifest["id"].as_str().unwrap();
            let named = |item: &serde_json::Value| {
                format!("plugin/{id}/{}", item["name"].as_str().unwrap())
            };
            for binding in manifest["capabilities"].as_array().unwrap() {
                if kubecortex_plugin_host::is_pod_target(binding["target"].as_str().unwrap()) {
                    sessions.push(named(binding));
                } else {
                    operations.push(named(binding));
                }
            }
            for item in manifest["actions"].as_array().into_iter().flatten() {
                operations.push(named(item));
            }
            for item in manifest["sidecar"]["operations"]
                .as_array()
                .into_iter()
                .flatten()
            {
                operations.push(named(item));
            }
        }
        assert_eq!(listed["plugins"].as_array().unwrap().len(), 4);
        assert!(operations.len() > 40, "{operations:?}");
        assert_eq!(sessions, ["plugin/org.example.releases/logs"]);
        assert_eq!(
            kubecortex_capability_mcp::completeness::assert_every_app_operation_has_a_tool(
                &operations,
                &server
            ),
            Ok(())
        );
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let resp = kubecortex_capability_mcp::stdio::handle_request(
            &server,
            &request,
            kubecortex_capability_mcp::Transport::Http,
        )
        .await
        .unwrap();
        assert_eq!(
            kubecortex_capability_mcp::completeness::assert_every_input_schema_is_an_object(
                resp["result"]["tools"].as_array().unwrap()
            ),
            Ok(())
        );
        let tool_names: Vec<String> = server.list_tools().into_iter().map(|t| t.name).collect();
        assert!(sessions.iter().all(|session| !tool_names.contains(session)));
        assert_eq!(
            assert_every_capability_has_a_tool(&snapshot, &server),
            Ok(())
        );
        kubecortex_capability_mcp::completeness::assert_mutating_capabilities_are_gated(&snapshot);
        kubecortex_capability_mcp::completeness::assert_impact_matches_the_gate(&snapshot);
        kubecortex_capability_mcp::completeness::assert_confirm_templates_are_renderable(&snapshot);
        let silent: Vec<&str> = snapshot
            .ids()
            .into_iter()
            .filter(|id| {
                snapshot.get(id).is_some_and(|c| {
                    c.annotations.requires_confirm && c.annotations.confirm.is_none()
                })
            })
            .collect();
        assert!(
            silent.is_empty(),
            "gated with no confirmation text: {silent:?}"
        );
    }

    /// An app's logs and runtime metrics are local (#575): KubeCortex's own UI
    /// reads them, and nothing sends them anywhere. The one path out of the
    /// registry to someone else is MCP, whose agent hands its context to an
    /// LLM provider; so they are not tools. Exactly these two are UI-only: a
    /// executable invocation also stays UI-only: MCP uses its existing per-app
    /// operation tools, with their declared schemas and consent annotations.
    #[tokio::test]
    async fn app_logs_and_metrics_never_leave_through_mcp_or_the_audit_trail() {
        let reg = build_registry();
        let ui_only: Vec<&str> = reg
            .entries()
            .filter(|capability| capability.ui_only)
            .map(|capability| capability.id.as_str())
            .collect();
        // Collections (#881) are kept in the UI's settings, so an agent would
        // have nothing to pass their two capabilities.
        assert_eq!(
            ui_only,
            [
                "collections.matchNames",
                "collections.resolveNamespaces",
                "collections.validate",
                "extensions.callOperation",
                "extensions.inspect",
                "extensions.logs",
                "k8s.listApiKinds",
            ]
        );
        for id in &ui_only {
            assert!(reg.get(id).unwrap().annotations.read_only, "{id}");
        }

        let server = McpServer::new(Arc::new(reg.clone()));
        let tools: Vec<String> = server.list_tools().into_iter().map(|t| t.name).collect();
        for id in &ui_only {
            assert!(!tools.iter().any(|tool| tool == id), "{id} is an MCP tool");
            let args = serde_json::json!({"id": "org.example.argocd"});
            for transport in [
                kubecortex_capability_mcp::Transport::Stdio,
                kubecortex_capability_mcp::Transport::Http,
            ] {
                assert!(matches!(
                    server
                        .call_tool_audited(id, args.clone(), transport, "auto")
                        .await,
                    Err(kubecortex_capability::CapabilityError::NotFound(_))
                ));
            }
        }
        let catalog = crate::mcp_docs::render_tools(&reg);
        for id in &ui_only {
            assert!(!catalog.contains(id), "{id} is in the MCP catalog");
        }

        // The UI's own reads of them are not recorded either.
        #[derive(Default)]
        struct Spy(std::sync::Mutex<usize>);
        impl kubecortex_capability::audit::AuditSink for Spy {
            fn record(&self, _: kubecortex_capability::audit::AuditRecord) {
                *self.0.lock().unwrap() += 1;
            }
        }
        let spy = Spy::default();
        for id in ["extensions.inspect", "extensions.logs"] {
            let _ = reg
                .invoke_audited(
                    id,
                    serde_json::json!({"id": "org.example.argocd"}),
                    &spy,
                    kubecortex_capability::audit::Source::Ui,
                    "auto",
                )
                .await;
        }
        assert_eq!(*spy.0.lock().unwrap(), 0);
    }

    /// A tripwire for the same rule: the code that keeps and reads an app's
    /// log and metrics names no network client. A change that needs one is a
    /// change to #575's "never transmitted", to make on purpose.
    #[test]
    fn the_code_that_holds_app_logs_and_metrics_opens_no_connection() {
        let sources = [
            include_str!("extensions/inspector.rs"),
            include_str!("../../kubecortex-plugin-host/src/app_log.rs"),
            include_str!("../../kubecortex-plugin-host/src/app_log/redact.rs"),
            include_str!("../../kubecortex-plugin-host/src/sidecar/metrics.rs"),
        ];
        for source in sources {
            for client in [
                "reqwest",
                "hyper",
                "ureq",
                "std::net",
                "tokio::net",
                "TcpStream",
                "UdpSocket",
            ] {
                assert!(!source.contains(client), "names {client}");
            }
        }
    }

    /// The host-owned metadata #548 adds, checked over the whole live registry
    /// rather than over a preset: a capability that spells its own annotations
    /// out is exactly the one that gets the level wrong, and a confirmation
    /// template only proves itself against the arguments its capability
    /// actually carries.
    #[test]
    fn every_capability_carries_coherent_v2_metadata() {
        let reg = build_registry();
        kubecortex_capability_mcp::completeness::assert_impact_matches_the_gate(&reg);
        kubecortex_capability_mcp::completeness::assert_confirm_templates_are_renderable(&reg);
    }

    /// Every gated capability has the host's own words for it. A gate with no
    /// sentence leaves a confirming surface to invent one, which is how the
    /// wording ended up in UI constants (`ExtensionResourceDetails.tsx`) in the
    /// first place.
    #[test]
    fn every_gated_capability_has_host_confirmation_text() {
        let reg = build_registry();
        let silent: Vec<&str> = reg
            .ids()
            .into_iter()
            .filter(|id| {
                reg.get(id).is_some_and(|c| {
                    c.annotations.requires_confirm && c.annotations.confirm.is_none()
                })
            })
            .collect();
        assert!(
            silent.is_empty(),
            "gated with no confirmation text: {silent:?}"
        );
    }

    #[test]
    fn the_app_action_gate_carries_the_primitive_ceiling() {
        let reg = build_registry();
        let app = reg.get("extensions.action").unwrap().annotations;
        assert!(app.requires_confirm);
        assert_eq!(
            app.impact,
            reg.get("k8s.mergePatch").unwrap().annotations.impact
        );
    }

    #[test]
    fn registers_core_capabilities() {
        let reg = build_registry();
        let mut ids = reg.ids();
        ids.sort();
        assert!(ids.contains(&"ping"));
        assert!(ids.contains(&"k8s.listContexts"));
        assert!(ids.contains(&"k8s.clusterInfo"));
    }

    #[tokio::test]
    async fn ping_echoes_input() {
        let reg = build_registry();
        let out = reg.invoke("ping", json!("hello")).await.unwrap();
        assert_eq!(out, json!({ "pong": "hello" }));
    }

    #[test]
    fn kubeconfig_path_prefers_env() {
        // Default falls back to a path under HOME when KUBECONFIG is unset.
        let path = default_kubeconfig_path();
        assert!(
            path.ends_with(std::path::Path::new(".kube").join("config"))
                || std::env::var("KUBECONFIG").is_ok()
        );
    }

    /// The default kubeconfig path must be ABSOLUTE. It was not on Windows:
    /// `HOME` is not part of that platform's environment, so an empty string
    /// made this a relative `.kube/config`, resolved against the current
    /// directory. Launched from a stock PowerShell the TUI found zero
    /// contexts, and so did the desktop app, which calls the same function.
    ///
    /// Asserting "absolute" rather than a specific prefix is what makes this
    /// meaningful on every platform at once: it fails for the empty-home case
    /// on Windows and for an empty `HOME` on Unix, without pinning either to
    /// a directory layout.
    #[test]
    fn the_default_kubeconfig_path_is_absolute_on_every_platform() {
        // Only meaningful for the HOME branch; KUBECONFIG is the caller's to
        // get right and may legitimately hold relative entries.
        if std::env::var_os("KUBECONFIG").is_some() {
            return;
        }
        let paths = default_kubeconfig_paths();
        assert!(!paths.is_empty(), "{paths:?}");
        for p in &paths {
            assert!(
                p.is_absolute(),
                "the default kubeconfig path must not depend on the working directory: {:?}",
                p
            );
        }
        assert!(paths.iter().any(|p| p.ends_with("config")), "{:?}", paths);
    }

    #[test]
    fn with_paths_and_settings_builds_same_capability_set() {
        let cache = ClientCache::new_many(vec![]);
        let reg = build_registry_with_paths_and_settings(
            cache,
            vec![std::path::PathBuf::from("/nonexistent")],
            default_settings_path(),
        );
        let mut ids = reg.ids();
        ids.sort();
        let default_reg = build_registry();
        let mut default_ids = default_reg.ids();
        default_ids.sort();
        assert_eq!(ids, default_ids, "same capabilities regardless of paths");
    }

    /// `build_registry_with_paths` has no settings path, so neither the desktop
    /// settings nor any app capability: apps need an inventory to act on.
    #[test]
    fn a_registry_without_a_settings_path_has_no_settings_or_apps() {
        let cache = ClientCache::new_many(vec![]);
        let reg = build_registry_with_paths(cache, vec![]);
        assert!(!reg.ids().contains(&"settings.get"));
        assert!(!reg.ids().contains(&"settings.set"));
        for id in [
            "extensions.catalog",
            "extensions.catalogManifest",
            "extensions.list",
            "extensions.configure",
            "extensions.validate",
            "extensions.read",
            "extensions.resolveColumns",
            "extensions.resolveCards",
            "extensions.streams",
            // Web storage of app secrets is #522's; until then the web host
            // has no secret store and registers no way to set one.
            "extension.secretStore",
        ] {
            assert!(reg.get(id).is_none());
        }
    }

    /// The desktop e2e's catalog steps (`extensions_and_gitops` in
    /// `apps/desktop/src-tauri/tests/e2e.rs`) with no cluster, on the builder it uses (#559):
    /// the test root and its shipped delegations reserve `org.lensai.` before any catalog is
    /// read, and a seeded signed catalog is read, checked and refused as the suite expects.
    /// The e2e runs only on a kind cluster, where a trust root without its delegations once
    /// let an unsigned `org.lensai.flux` through.
    #[tokio::test]
    async fn the_desktop_e2e_catalog_steps_hold_under_the_test_root() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let trust = TrustRoot::from_signed_documents(
            include_bytes!("../tests/fixtures/trust/root.json"),
            include_bytes!("../tests/fixtures/trust/publishers.json"),
        )
        .unwrap();
        let reg = build_registry_with_paths_settings_and_trust(
            ClientCache::new_many(vec![]),
            vec![],
            settings.clone(),
            trust,
        );
        let flux = include_str!("../../../testdata/backend/examples/extensions/flux.json");
        let grants =
            serde_json::from_str::<serde_json::Value>(flux).unwrap()["permissions"].clone();
        let codes = |report: &serde_json::Value| -> Vec<String> {
            report["errors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|error| {
                    format!(
                        "{} {}",
                        error["code"].as_str().unwrap(),
                        error["path"].as_str().unwrap()
                    )
                })
                .collect()
        };
        let out = reg
            .invoke(
                "extensions.validate",
                json!({"manifest": flux, "grants": grants}),
            )
            .await
            .unwrap();
        assert!(
            codes(&out).contains(&"EXTENSION_RESERVED_ID id".into()),
            "{out}"
        );
        let local = flux.replacen("\"id\": \"org.lensai.", "\"id\": \"org.example.", 1);
        let out = reg
            .invoke(
                "extensions.validate",
                json!({"manifest": local, "grants": grants}),
            )
            .await
            .unwrap();
        assert!(
            !codes(&out)
                .iter()
                .any(|code| code.starts_with("EXTENSION_RESERVED_ID")),
            "{out}"
        );

        // The cache as the e2e seeds it: the signed fixture, fetched now.
        let fetched_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let signed: serde_json::Value = serde_json::from_slice(include_bytes!(
            "../tests/fixtures/extension-catalog.signed.json"
        ))
        .unwrap();
        std::fs::write(
            settings.with_extension("extensions.catalog.json"),
            serde_json::to_vec(&json!({"signedCatalog": signed, "fetchedAt": fetched_at})).unwrap(),
        )
        .unwrap();
        let catalog = reg
            .invoke("extensions.catalog", json!({"refresh": false}))
            .await
            .unwrap();
        assert_eq!(catalog["fetchedAt"], fetched_at, "{catalog}");
        assert_eq!(catalog["stale"], false, "{catalog}");
        let sha256 = catalog["catalog"]["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == "org.lensai.argocd")
            .unwrap()["release"]["sha256"]
            .clone();
        let argocd = include_str!("../tests/fixtures/argocd-manifest.json");
        let argocd_grants =
            serde_json::from_str::<serde_json::Value>(argocd).unwrap()["permissions"].clone();
        let signature = include_bytes!("../tests/fixtures/argocd-manifest.sig").to_vec();
        let old = reg
            .invoke(
                "extensions.validate",
                json!({"manifest": argocd, "grants": argocd_grants, "signature": signature}),
            )
            .await
            .unwrap();
        let old_codes = codes(&old);
        assert!(
            old_codes
                .iter()
                .any(|code| code.starts_with("EXTENSION_API_INCOMPATIBLE")),
            "{old}"
        );
        assert!(
            !old_codes
                .iter()
                .any(|code| code.starts_with("EXTENSION_INVALID_SIGNATURE")),
            "{old}"
        );
        let refused = reg
            .invoke(
                "extensions.catalogManifest",
                json!({"id": "org.lensai.argocd", "sha256": sha256}),
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(refused.contains("different host API version"), "{refused}");
    }

    /// A web user's registry (#515) has every capability the desktop's has except the
    /// desktop settings file's, which the web keeps as per-user SQLite rows.
    /// (Upstream also held this list to KubeCortex's TypeScript `HOST_ONLY_CAPABILITY_IDS`;
    /// that half reads a file we do not have and was not imported.)
    #[test]
    fn a_web_users_registry_has_apps_but_no_desktop_settings() {
        let dir = tempfile::tempdir().unwrap();
        let apps = Apps::with_shared_catalog(
            Arc::new(dir.path().join("inventory.json")),
            SharedCatalog::new(dir.path().join("catalog.json")),
        );
        let reg = build_registry_for_user(ClientCache::new_many(vec![]), vec![], apps);
        let web: std::collections::BTreeSet<&str> = reg.ids().into_iter().collect();
        let desktop_reg = build_registry();
        let desktop: std::collections::BTreeSet<&str> = desktop_reg.ids().into_iter().collect();
        let host_only: Vec<&str> = desktop.difference(&web).copied().collect();
        // No secret store on the web yet (#522), so no way to hand one a secret;
        // no GitHub reads made from the shared server with its token.
        assert_eq!(
            host_only,
            [
                "extension.secretStore",
                "github.rolloutCause",
                "settings.get",
                "settings.set"
            ]
        );
        assert!(web.is_subset(&desktop));
    }

    /// #568: on the web host a `network.http` request would leave from the shared
    /// server, not from the person's own computer: from its network position, and to
    /// its loopback. So a web user's registry has no `network.http`, and an app that
    /// binds it is refused there as a target this host does not provide.
    #[tokio::test]
    async fn a_web_users_apps_cannot_send_network_requests() {
        let dir = tempfile::tempdir().unwrap();
        let apps = Apps::with_shared_catalog(
            Arc::new(dir.path().join("inventory.json")),
            SharedCatalog::new(dir.path().join("catalog.json")),
        );
        let reg = build_registry_for_user(ClientCache::new_many(vec![]), vec![], apps);
        let manifest = json!({
            "id": "org.example.releases", "name": "Releases", "version": "0.1.0",
            "lensaiApiVersion": "^0.4", "kind": "declarative",
            "permissions": [{"capability": "network.http", "hosts": ["api.github.com"]}],
            "capabilities": [{"name": "latest", "title": "Latest release", "target": "network.http",
                "arguments": {"url": "https://api.github.com", "path": "/repos/DevanshChoubey/lensAI/releases/latest"},
                "inputs": []}],
            "contributions": {"pages": [], "detailTabs": [], "detailLinks": []}
        })
        .to_string();
        let report = reg
            .invoke(
                "extensions.validate",
                json!({"manifest": manifest, "grants": ["network.http"]}),
            )
            .await
            .unwrap();
        let refused = report["errors"].as_array().unwrap().iter().any(|error| {
            error["code"] == "EXTENSION_UNSUPPORTED_TARGET"
                && error["path"] == "capabilities[0].target"
                && error["message"] == "This host does not provide network.http"
        });
        assert!(refused, "{report}");
        let installed = reg
            .invoke(
                "extensions.configure",
                json!({"action": "install", "manifest": manifest, "grants": ["network.http"]}),
            )
            .await;
        assert!(installed.is_err(), "{installed:?}");
        // The desktop's broker has it, and only the desktop's.
        assert!(
            broker_only(ClientCache::new_many(vec![]), BrokeredNetwork::Desktop)
                .iter()
                .any(|capability| capability.id == kubecortex_plugin_host::NETWORK_HTTP)
        );
        assert!(
            !broker_only(ClientCache::new_many(vec![]), BrokeredNetwork::Off)
                .iter()
                .any(|capability| capability.id == kubecortex_plugin_host::NETWORK_HTTP)
        );
    }

    /// #578: a web user's broker offers `network.http` only when their apps are held
    /// to a policy whose ceiling names a host, and then only toward those hosts.
    #[tokio::test]
    async fn a_web_users_apps_reach_the_network_only_under_a_ceiling() {
        let releases = json!({
            "id": "org.example.releases", "name": "Releases", "version": "0.1.0",
            "lensaiApiVersion": "^0.4", "kind": "declarative",
            "permissions": [{"capability": "network.http", "hosts": ["api.github.com"]}],
            "capabilities": [{"name": "latest", "title": "Latest release", "target": "network.http",
                "arguments": {"url": "https://api.github.com", "path": "/repos/DevanshChoubey/lensAI/releases/latest"},
                "inputs": []}],
            "contributions": {"pages": [], "detailTabs": [], "detailLinks": []}
        })
        .to_string();
        let validate = json!({"manifest": releases, "grants": ["network.http"]});
        for (policy, provided) in [
            (json!({}), false),
            (json!({"networkCeiling": []}), false),
            (json!({"networkCeiling": ["api.github.com"]}), true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let policy = AppPolicy::parse(&policy.to_string()).unwrap();
            let apps = Apps::with_shared_catalog(
                Arc::new(dir.path().join("inventory.json")),
                SharedCatalog::new(dir.path().join("catalog.json")),
            )
            .governed_by(SharedPolicy::new(policy));
            let reg = build_registry_for_user(ClientCache::new_many(vec![]), vec![], apps);
            let report = reg
                .invoke("extensions.validate", validate.clone())
                .await
                .unwrap();
            let missing = report["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|error| error["message"] == "This host does not provide network.http");
            assert_eq!(!missing, provided, "{report}");
            if provided {
                assert_eq!(report["errors"], json!([]), "{report}");
            }
        }
    }

    /// #543, then #568: the one place the host may put an app's secret is the
    /// `secretHeaders` of `network.http`, and that capability is the broker's
    /// alone. Nothing the catalog or MCP offers declares a slot, and no
    /// settable position anywhere takes a `secret-reference`. Another slot has
    /// to change this test on purpose.
    #[test]
    fn only_the_brokers_network_http_takes_a_secret() {
        let reg = build_registry();
        let broker = broker_only(ClientCache::new_many(vec![]), BrokeredNetwork::Desktop);
        for capability in reg.entries().chain(broker.iter()) {
            let expected: &[&str] = if capability.id == kubecortex_plugin_host::NETWORK_HTTP {
                &["secretHeaders"]
            } else {
                &[]
            };
            assert_eq!(
                capability.secret_slots, expected,
                "{} secret slots",
                capability.id
            );
            for position in &capability.settable {
                assert!(
                    !position
                        .accepts
                        .contains(&kubecortex_capability::settings::SettingType::SecretReference),
                    "{}.{} takes a secret",
                    capability.id,
                    position.argument
                );
            }
        }
        // Called directly, network.http would fetch any URL: neither the catalog
        // nor MCP may offer it, on any build.
        assert!(reg.get(kubecortex_plugin_host::NETWORK_HTTP).is_none());
        assert!(capability_catalog()
            .iter()
            .all(|entry| entry.id != kubecortex_plugin_host::NETWORK_HTTP));
        let dir = tempfile::tempdir().unwrap();
        let desktop = build_registry_with_paths_and_settings(
            ClientCache::new_many(vec![]),
            vec![],
            Some(dir.path().join("settings.json")),
        );
        assert!(desktop.get(kubecortex_plugin_host::NETWORK_HTTP).is_none());
        let tools = kubecortex_capability_mcp::McpServer::new(Arc::new(desktop)).list_tools();
        assert!(tools
            .iter()
            .all(|tool| tool.name != kubecortex_plugin_host::NETWORK_HTTP));
    }

    /// The desktop hands its vault to the registry; every other build says
    /// it has no store, and so refuses to keep a secret.
    #[tokio::test]
    async fn the_secret_store_a_host_supplies_is_the_one_the_apps_use() {
        struct Open;
        impl kubecortex_plugin_host::SecretStore for Open {
            fn status(&self) -> Result<(), String> {
                Ok(())
            }
            fn put(&self, _: &str, _: &kubecortex_plugin_host::SecretValue) -> Result<(), String> {
                Ok(())
            }
            fn contains(&self, _: &str) -> Result<bool, String> {
                Ok(false)
            }
            fn retain(&self, _: &std::collections::BTreeSet<String>) -> Result<(), String> {
                Ok(())
            }
            fn reveal(
                &self,
                _: &str,
            ) -> Result<Option<kubecortex_plugin_host::SecretValue>, String> {
                Ok(None)
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let with_store = build_registry_with_paths_settings_and_secrets(
            ClientCache::new_many(vec![]),
            vec![],
            Some(settings.clone()),
            Arc::new(Open),
        );
        let listed = with_store
            .invoke("extensions.list", json!({}))
            .await
            .unwrap();
        assert_eq!(listed["secretStore"], json!({"available": true}));

        let without = build_registry_with_paths_and_settings(
            ClientCache::new_many(vec![]),
            vec![],
            Some(settings),
        );
        let listed = without.invoke("extensions.list", json!({})).await.unwrap();
        assert_eq!(listed["secretStore"]["available"], false);
        assert!(
            without.get("extension.secretStore").is_some(),
            "its metadata is still the catalog's"
        );
    }

    #[test]
    fn event_resource_aliases_read_the_same_kind_as_the_watch() {
        use kubecortex_capability_mcp::resources::{plan_read, ResourceUri};
        let kinds = crate::kind_resolver();
        for (alias, canonical, namespace) in [
            ("pod", "Pod", "ns"),
            ("pods", "Pod", "ns"),
            ("cm", "ConfigMap", "ns"),
            ("nodes", "Node", "-"),
        ] {
            let uri =
                ResourceUri::parse(&format!("k8s://c/{namespace}/{alias}/web-0/events")).unwrap();
            let read = plan_read(&uri, kinds.as_ref()).unwrap();
            let (gvk, _) = kubecortex_kube::manifest::gvk_for(alias).unwrap();
            assert_eq!(gvk.kind, canonical);
            assert_eq!(read.args["objectKind"], gvk.kind);
            assert_eq!(read.args["objectName"], "web-0");
        }
    }

    #[test]
    fn the_real_kind_resolver_covers_namespaced_and_cluster_scoped_kinds() {
        use kubecortex_capability_mcp::resources::KindScope;
        let r = crate::kind_resolver();
        assert_eq!(r.scope("Pod"), Some(KindScope::Namespaced));
        assert_eq!(r.scope("Deployment"), Some(KindScope::Namespaced));
        assert_eq!(r.scope("Node"), Some(KindScope::ClusterScoped));
        assert_eq!(r.scope("PersistentVolume"), Some(KindScope::ClusterScoped));
        assert_eq!(r.scope("Nonsense"), None);
    }

    /// The curation that makes "the consent gate never fires on a resource
    /// read" true: Secrets are reachable only through the gated
    /// `k8s.getSecret` tool, never as an addressable resource.
    #[test]
    fn the_real_kind_resolver_excludes_secrets() {
        assert_eq!(crate::kind_resolver().scope("Secret"), None);
    }

    /// Wave 16 (owner decision 2026-12-01): metrics are asked for by a named query, never by
    /// `PromQL` a caller writes. No registered capability, and so nothing that exposes the
    /// registry (kubecortex-capability-mcp, the app's palette), takes free `PromQL`.
    #[test]
    fn no_capability_takes_free_promql() {
        let reg = build_registry();
        assert!(reg.get("k8s.prometheusQuery").is_none());
        for id in reg.ids() {
            let Some(cap) = reg.get(id) else {
                continue;
            };
            for (what, text) in [
                ("id", cap.id.clone()),
                ("summary", cap.summary.clone()),
                ("input schema", cap.input_schema.to_string()),
            ] {
                assert!(
                    !text.to_ascii_lowercase().contains("promql"),
                    "{id}: its {what} mentions PromQL: {text}"
                );
            }
        }
    }

    #[test]
    fn capability_catalog_json_is_in_sync() {
        // The committed JSON is the bridge to the frontend palette audit. It MUST
        // equal the live registry; regenerate with `UPDATE_CATALOG=1 cargo test`.
        // Lives with the service layer it describes (@kubecortex/core), which is
        // what the frontend palette audit reads.
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testdata/backend/packages/core/src/lib/capability-catalog.json"
        );
        let want = serde_json::to_string_pretty(&capability_catalog()).unwrap() + "\n";
        if std::env::var("UPDATE_CATALOG").is_ok() {
            std::fs::write(path, &want).unwrap();
            return;
        }
        // LF in the index but CRLF in a `core.autocrlf=true` checkout; `want` is LF.
        let got = std::fs::read_to_string(path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert_eq!(
            got, want,
            "capability-catalog.json is stale — run UPDATE_CATALOG=1 cargo test -p kubecortex-registry"
        );
    }

    #[test]
    fn default_kubeconfig_paths_discovers_all_files_in_dot_kube_dir() {
        let temp = tempfile::tempdir().unwrap();
        let dot_kube = temp.path().join(".kube");
        std::fs::create_dir_all(&dot_kube).unwrap();
        let valid_yaml = "apiVersion: v1\nkind: Config\nclusters: [{name: c, cluster: {server: 'https://127.0.0.1:1'}}]\ncontexts: [{name: test, context: {cluster: c, user: u}}]\nusers: [{name: u, user: {}}]\n";
        std::fs::write(dot_kube.join("config"), valid_yaml).unwrap();
        std::fs::write(dot_kube.join("cluster-a.yaml"), valid_yaml).unwrap();
        std::fs::write(dot_kube.join("cluster-b"), valid_yaml).unwrap();
        std::fs::write(dot_kube.join(".hidden"), valid_yaml).unwrap();

        let paths = kubeconfig_paths_in_home(temp.path());
        assert!(paths.contains(&dot_kube.join("config")));
        assert!(paths.contains(&dot_kube.join("cluster-a.yaml")));
        assert!(paths.contains(&dot_kube.join("cluster-b")));
        assert!(!paths.contains(&dot_kube.join(".hidden")));
    }
}
