//! The Toolbox screen's reads and installs (Wave 36, rule F7; the mock's `SCREENS.toolbox`).
//!
//! Two lists, both of what the machine says now (rule A1, C5): the command-line tools KubeCortex
//! AI can install (`kubectl`, `helm`) and where each is found, and the programs the kubeconfigs'
//! exec auth names, resolved the way the engine resolves them (`kubecortex_kube::toolbox`). Nothing
//! here runs an auth plugin, so nothing says "session expired" or "working": only whether the
//! program is found. An install is one explicit click (rule D6); it downloads from the vendor,
//! checks the vendor's SHA-256 and only then moves the file into `~/.kubecortex/bin` (the engine's
//! `install_binary`, which never leaves a half-written tool). The host (search paths, files, the
//! network) is injected so tests use a map and a temp dir, never the real network (rule E4).

pub use kubecortex_kube::toolbox::SearchPaths;
use kubecortex_kube::toolbox::{
    RequirementKind, context_requirements, diagnose, kubecortex_bin_dir, locate,
};
pub use kubecortex_kube::toolbox_install::InstallError;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A tool KubeCortex AI can install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// `kubectl`, from dl.k8s.io.
    Kubectl,
    /// `helm`, from get.helm.sh.
    Helm,
}

impl Tool {
    /// Every tool, in the mock's order.
    pub const ALL: [Tool; 2] = [Tool::Kubectl, Tool::Helm];

    /// The program's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Kubectl => "kubectl",
            Self::Helm => "helm",
        }
    }
}

/// Where a program is found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// On the app's PATH, so it can be used now.
    OnPath {
        /// Where.
        path: String,
        /// Its version, when it printed one (only the tools, never the auth plugins).
        version: Option<String>,
    },
    /// On this machine but not on the app's PATH.
    NotOnAppPath {
        /// Where.
        path: String,
    },
    /// Nowhere searched.
    Missing,
}

/// One command-line tool of the first panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRow {
    /// Which.
    pub tool: Tool,
    /// Where it is.
    pub found: Found,
}

/// One program the kubeconfigs' exec auth names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRow {
    /// The command as the kubeconfig writes it.
    pub command: String,
    /// The contexts that use it, sorted.
    pub contexts: Vec<String>,
    /// Where it is.
    pub found: Found,
}

/// Both panels.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolboxReport {
    /// kubectl and helm.
    pub tools: Vec<ToolRow>,
    /// The auth plugins the kubeconfigs use, by command.
    pub plugins: Vec<PluginRow>,
    /// Kubeconfig files that could not be read or parsed, so the plugin list may be short.
    pub unreadable: usize,
}

/// What an install put where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Which.
    pub tool: Tool,
    /// The version the vendor said is current.
    pub version: String,
    /// Where it was placed.
    pub path: String,
}

/// An install that did not finish. Nothing was placed.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ToolboxError(pub String);

impl From<InstallError> for ToolboxError {
    fn from(error: InstallError) -> Self {
        Self(error.to_string())
    }
}

/// The machine the Toolbox reads and installs on.
pub trait ToolboxHost: Send + Sync {
    /// The directories searched.
    fn search_paths(&self) -> SearchPaths;
    /// Whether `path` is a file.
    fn is_file(&self, path: &Path) -> bool;
    /// The version a found tool prints.
    fn version_of(&self, tool: Tool, path: &Path) -> Option<String>;
    /// The text of every kubeconfig file, or `None` for one that cannot be read.
    fn kubeconfigs(&self) -> Vec<Option<String>>;
    /// Where an installed tool goes.
    fn install_dir(&self) -> PathBuf;
    /// A blocking GET of `url`.
    ///
    /// # Errors
    ///
    /// The download failed.
    fn fetch(&self, url: &str) -> Result<Vec<u8>, InstallError>;
}

/// The real machine.
pub struct SystemToolbox;

impl ToolboxHost for SystemToolbox {
    fn search_paths(&self) -> SearchPaths {
        SearchPaths::from_env()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn version_of(&self, tool: Tool, path: &Path) -> Option<String> {
        let args: &[&str] = match tool {
            Tool::Kubectl => &["version", "--client", "-o", "json"],
            Tool::Helm => &["version", "--short"],
        };
        let out = std::process::Command::new(path).args(args).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        kubecortex_kube::toolbox::first_semver(&text).map(|v| v.trim_start_matches('v').to_owned())
    }

    fn kubeconfigs(&self) -> Vec<Option<String>> {
        kubecortex_registry::all_kubeconfig_paths()
            .iter()
            .map(|p| std::fs::read_to_string(p).ok())
            .collect()
    }

    fn install_dir(&self) -> PathBuf {
        kubecortex_bin_dir()
    }

    fn fetch(&self, url: &str) -> Result<Vec<u8>, InstallError> {
        kubecortex_registry::http_get(url)
    }
}

fn found_of(
    host: &dyn ToolboxHost,
    paths: &SearchPaths,
    binary: &str,
    version: impl FnOnce(&Path) -> Option<String>,
) -> Found {
    match locate(binary, paths, &|p| host.is_file(p)) {
        None => Found::Missing,
        Some(l) if !l.on_app_path => Found::NotOnAppPath { path: l.path },
        Some(l) => {
            let version = version(Path::new(&l.path));
            Found::OnPath {
                path: l.path,
                version,
            }
        }
    }
}

/// Reads both panels from `host`.
#[must_use]
pub(crate) fn read(host: &dyn ToolboxHost) -> ToolboxReport {
    let paths = host.search_paths();
    let tools = Tool::ALL
        .iter()
        .map(|&tool| ToolRow {
            tool,
            found: found_of(host, &paths, tool.name(), |p| host.version_of(tool, p)),
        })
        .collect();
    let mut by_command: BTreeMap<String, (Vec<String>, Found)> = BTreeMap::new();
    let mut unreadable = 0;
    for text in host.kubeconfigs() {
        let Some(contexts) = text.and_then(|t| context_requirements(&t).ok()) else {
            unreadable += 1;
            continue;
        };
        for context in &contexts {
            let report = diagnose(context, &paths, &|p| host.is_file(p), &|_| None);
            for item in report.items {
                // kubectl is the first panel's row; every other program is an auth plugin.
                if matches!(item.requirement.kind, RequirementKind::Kubectl) {
                    continue;
                }
                let found = match item.resolution {
                    kubecortex_kube::toolbox::Resolution::Found { path, .. } => Found::OnPath {
                        path,
                        version: None,
                    },
                    kubecortex_kube::toolbox::Resolution::NotOnAppPath { path } => {
                        Found::NotOnAppPath { path }
                    }
                    kubecortex_kube::toolbox::Resolution::Missing => Found::Missing,
                };
                let entry = by_command
                    .entry(item.requirement.binary)
                    .or_insert_with(|| (Vec::new(), found));
                if !entry.0.contains(&context.context) {
                    entry.0.push(context.context.clone());
                }
            }
        }
    }
    let plugins = by_command
        .into_iter()
        .map(|(command, (mut contexts, found))| {
            contexts.sort();
            PluginRow {
                command,
                contexts,
                found,
            }
        })
        .collect();
    ToolboxReport {
        tools,
        plugins,
        unreadable,
    }
}

/// Downloads `tool`, checks the vendor's SHA-256 and places it in the host's install dir.
///
/// # Errors
///
/// A download, checksum, archive or file error; nothing is placed.
pub(crate) fn install(host: &dyn ToolboxHost, tool: Tool) -> Result<Installed, ToolboxError> {
    let dir = host.install_dir();
    let fetch = |url: &str| host.fetch(url);
    let out = match tool {
        Tool::Kubectl => kubecortex_kube::toolbox::run_kubectl_install(&dir, &fetch)?,
        Tool::Helm => kubecortex_kube::toolbox::run_helm_install(&dir, &fetch)?,
    };
    Ok(Installed {
        tool,
        version: out.version.trim_start_matches('v').to_owned(),
        path: out.path,
    })
}

#[cfg(test)]
mod tests;
