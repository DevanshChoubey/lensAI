//! The Toolbox reads and installs over a fake machine: a map of files, and a map for the network
//! (rule E4: no real network, no real PATH). All names are fictional (rule E7).
//!
//! provenance: derived. The SHA-256 of the three bytes `abc` is the NIST FIPS 180-2 example
//! value `ba7816bf 8f01cfea 414140de 5dae2223 b00361a3 96177a9c b410ff61 f20015ad`, written out
//! below, not computed by the code under test. The URLs and the "never place an unverified file"
//! rule are the engine's published install contract (`kubecortex_kube::toolbox_install`); the two
//! panels and their rows are the mock's `SCREENS.toolbox` (kubectl and helm; the auth plugins by
//! command with their contexts).

use super::*;
use kubecortex_kube::toolbox::SearchPaths;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::Mutex;

const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

struct Fake {
    files: BTreeSet<PathBuf>,
    version: Option<String>,
    kubeconfigs: Vec<Option<String>>,
    dir: PathBuf,
    network: Vec<(&'static str, Result<Vec<u8>, String>)>,
    asked: Mutex<Vec<String>>,
}

impl Fake {
    fn new(dir: PathBuf) -> Self {
        Self {
            files: BTreeSet::new(),
            version: Some("1.99.0".to_owned()),
            kubeconfigs: Vec::new(),
            dir,
            network: Vec::new(),
            asked: Mutex::new(Vec::new()),
        }
    }

    /// A program in the app's one searched directory (with the Windows name too).
    fn with(mut self, name: &str) -> Self {
        self.files.insert(Path::new("/fake/bin").join(name));
        self.files
            .insert(Path::new("/fake/bin").join(format!("{name}.exe")));
        self
    }
}

impl ToolboxHost for Fake {
    fn search_paths(&self) -> SearchPaths {
        SearchPaths {
            app_path: "/fake/bin".to_owned(),
            system_path: String::new(),
        }
    }
    fn is_file(&self, path: &Path) -> bool {
        self.files.contains(path)
    }
    fn version_of(&self, _tool: Tool, _path: &Path) -> Option<String> {
        self.version.clone()
    }
    fn kubeconfigs(&self) -> Vec<Option<String>> {
        self.kubeconfigs.clone()
    }
    fn install_dir(&self) -> PathBuf {
        self.dir.clone()
    }
    fn fetch(&self, url: &str) -> Result<Vec<u8>, InstallError> {
        self.asked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(url.to_owned());
        for (tail, answer) in &self.network {
            if url.ends_with(tail) {
                return answer.clone().map_err(InstallError::Download);
            }
        }
        Err(InstallError::Download(format!("nothing at {url}")))
    }
}

fn kubeconfig(contexts: &[(&str, &str)]) -> String {
    let mut text = String::from(
        "apiVersion: v1\nkind: Config\nclusters:\n- name: c\n  cluster: {server: \"https://127.0.0.1:6443\"}\nusers:\n",
    );
    for (i, (_, command)) in contexts.iter().enumerate() {
        let _ = write!(
            text,
            "- name: u{i}\n  user:\n    exec:\n      apiVersion: client.authentication.k8s.io/v1\n      command: {command}\n"
        );
    }
    text.push_str("contexts:\n");
    for (i, (name, _)) in contexts.iter().enumerate() {
        let _ = write!(
            text,
            "- name: {name}\n  context: {{cluster: c, user: u{i}}}\n"
        );
    }
    text
}

#[test]
fn the_tools_panel_says_where_kubectl_and_helm_are_and_what_version_kubectl_prints() {
    let host = Fake::new(PathBuf::new()).with("kubectl");
    let report = read(&host);
    assert_eq!(report.tools.len(), 2);
    assert_eq!(report.tools[0].tool, Tool::Kubectl);
    assert!(
        matches!(&report.tools[0].found, Found::OnPath { version, .. } if version.as_deref() == Some("1.99.0")),
        "{:?}",
        report.tools[0]
    );
    assert_eq!(report.tools[1].tool, Tool::Helm);
    assert_eq!(report.tools[1].found, Found::Missing);
}

#[test]
fn the_plugin_panel_lists_each_command_once_with_every_context_that_uses_it() {
    let mut host = Fake::new(PathBuf::new()).with("example-auth");
    host.kubeconfigs = vec![
        Some(kubeconfig(&[
            ("edge-lab", "example-auth"),
            ("depot", "other-auth"),
        ])),
        Some(kubeconfig(&[("annex", "example-auth")])),
    ];
    let report = read(&host);
    let commands: Vec<&str> = report.plugins.iter().map(|p| p.command.as_str()).collect();
    assert_eq!(commands, ["example-auth", "other-auth"]);
    assert_eq!(report.plugins[0].contexts, ["annex", "edge-lab"]);
    assert!(matches!(report.plugins[0].found, Found::OnPath { .. }));
    assert_eq!(report.plugins[1].contexts, ["depot"]);
    assert_eq!(report.plugins[1].found, Found::Missing);
    assert_eq!(report.unreadable, 0);
}

#[test]
fn a_kubeconfig_that_cannot_be_read_is_counted_never_hidden() {
    let mut host = Fake::new(PathBuf::new());
    host.kubeconfigs = vec![None, Some("{ not: [valid".to_owned())];
    let report = read(&host);
    assert_eq!(report.unreadable, 2);
    assert_eq!(report.plugins.len(), 0);
}

#[test]
fn installing_kubectl_places_the_file_only_after_its_checksum_matches() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Fake::new(dir.path().to_path_buf());
    host.network = vec![
        ("stable.txt", Ok(b"v1.99.0\n".to_vec())),
        (".sha256", Ok(ABC_SHA256.as_bytes().to_vec())),
        ("kubectl", Ok(b"abc".to_vec())),
        ("kubectl.exe", Ok(b"abc".to_vec())),
    ];
    let done = install(&host, Tool::Kubectl).unwrap();
    assert_eq!(done.version, "1.99.0");
    assert_eq!(std::fs::read(&done.path).unwrap(), b"abc");
    assert!(Path::new(&done.path).starts_with(dir.path()));
}

#[test]
fn a_checksum_that_does_not_match_places_nothing_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Fake::new(dir.path().to_path_buf());
    host.network = vec![
        ("stable.txt", Ok(b"v1.99.0".to_vec())),
        (".sha256", Ok(ABC_SHA256.as_bytes().to_vec())),
        ("kubectl", Ok(b"abd".to_vec())),
        ("kubectl.exe", Ok(b"abd".to_vec())),
    ];
    let error = install(&host, Tool::Kubectl).unwrap_err();
    assert!(error.0.contains("checksum mismatch"), "{error}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_failed_download_is_reported_with_the_reason_and_places_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Fake::new(dir.path().to_path_buf());
    host.network = vec![("stable.txt", Err("connection refused".to_owned()))];
    let error = install(&host, Tool::Kubectl).unwrap_err();
    assert!(error.0.contains("connection refused"), "{error}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn reading_the_panels_downloads_nothing() {
    let host = Fake::new(PathBuf::new());
    let _ = read(&host);
    assert!(host.asked.lock().unwrap().is_empty());
}
