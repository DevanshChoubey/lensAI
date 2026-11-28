//! Reading contexts from kubeconfig files (rule D6: reads files, contacts no cluster).
//!
//! Only the fields the context list needs are deserialised: context names and their cluster,
//! user and namespace, cluster server URLs, and `current-context`. Tokens, certificates and
//! client keys are never parsed, held or logged (rule D7), and parse errors carry a position,
//! never a quoted line.

use crate::BackendError;
use lens_core::{ContextId, ContextInfo};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The kubeconfig files to read: `KUBECONFIG` split by the OS path separator with empty entries
/// skipped, or `<home>/.kube/config` when `KUBECONFIG` is unset or has no entries. Empty when
/// neither is available. Pure: the caller passes the environment in (rule E4).
pub fn kubeconfig_paths(env_kubeconfig: Option<&OsStr>, home: Option<&Path>) -> Vec<PathBuf> {
    let from_env: Vec<PathBuf> = env_kubeconfig.map_or_else(Vec::new, |value| {
        std::env::split_paths(value)
            .filter(|path| !path.as_os_str().is_empty())
            .collect()
    });
    if !from_env.is_empty() {
        return from_env;
    }
    home.map(|home| home.join(".kube").join("config"))
        .into_iter()
        .collect()
}

/// Reads every kubeconfig in `paths` and returns their contexts merged as kubectl merges them,
/// sorted by name (rule A7). A name defined in several files comes from the first; the first
/// non-empty `current-context` wins. Files that do not exist are skipped.
///
/// # Errors
///
/// [`BackendError::NoKubeconfig`] when no listed file exists, [`BackendError::Kubeconfig`] when
/// one cannot be read or parsed.
pub fn read_contexts(paths: &[PathBuf]) -> Result<Vec<ContextInfo>, BackendError> {
    let mut files = Vec::new();
    for path in paths {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(BackendError::Kubeconfig {
                    path: path.clone(),
                    message: format!("cannot read file: {}", e.kind()),
                });
            }
        };
        files.push(parse_file(&text, path)?);
    }
    if files.is_empty() {
        return Err(BackendError::NoKubeconfig {
            looked_in: paths.to_vec(),
        });
    }
    Ok(merge(&files))
}

/// Parses the contexts of one kubeconfig document. `source` is recorded on each context and
/// named in errors; the file is not opened. `is_current` follows this document's own
/// `current-context`.
///
/// # Errors
///
/// [`BackendError::Kubeconfig`] when `yaml` is not a kubeconfig.
pub fn parse_contexts(yaml: &str, source: &Path) -> Result<Vec<ContextInfo>, BackendError> {
    Ok(merge(&[parse_file(yaml, source)?]))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawConfig {
    #[serde(rename = "current-context")]
    current_context: Option<String>,
    contexts: Option<Vec<NamedContext>>,
    clusters: Option<Vec<NamedCluster>>,
}

#[derive(Deserialize)]
struct NamedContext {
    name: String,
    #[serde(default)]
    context: Option<RawContext>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawContext {
    cluster: Option<String>,
    user: Option<String>,
    namespace: Option<String>,
}

#[derive(Deserialize)]
struct NamedCluster {
    name: String,
    #[serde(default)]
    cluster: Option<RawCluster>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawCluster {
    server: Option<String>,
}

struct ParsedFile {
    source: PathBuf,
    raw: RawConfig,
}

fn parse_file(yaml: &str, source: &Path) -> Result<ParsedFile, BackendError> {
    let raw = if yaml.trim().is_empty() {
        RawConfig::default()
    } else {
        serde_saphyr::from_str::<RawConfig>(yaml).map_err(|e| BackendError::Kubeconfig {
            path: source.to_path_buf(),
            message: match e.location() {
                Some(at) => format!(
                    "invalid kubeconfig YAML at line {}, column {}",
                    at.line(),
                    at.column()
                ),
                None => "invalid kubeconfig YAML".to_owned(),
            },
        })?
    };
    Ok(ParsedFile {
        source: source.to_path_buf(),
        raw,
    })
}

/// Merges parsed files the way kubectl does: first definition of a name wins, clusters resolve
/// across files, the first non-empty `current-context` wins.
fn merge(files: &[ParsedFile]) -> Vec<ContextInfo> {
    let current = files
        .iter()
        .filter_map(|f| f.raw.current_context.as_deref())
        .find(|name| !name.is_empty())
        .map(str::to_owned);

    let mut servers: BTreeMap<String, String> = BTreeMap::new();
    for file in files {
        for named in file.raw.clusters.iter().flatten() {
            servers.entry(named.name.clone()).or_insert_with(|| {
                named
                    .cluster
                    .as_ref()
                    .and_then(|c| c.server.clone())
                    .unwrap_or_default()
            });
        }
    }

    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for file in files {
        for named in file.raw.contexts.iter().flatten() {
            if !seen.insert(named.name.clone()) {
                continue;
            }
            let ctx = named.context.as_ref();
            let cluster = ctx.and_then(|c| c.cluster.clone()).unwrap_or_default();
            out.push(ContextInfo {
                is_current: current.as_deref() == Some(named.name.as_str()),
                server: servers.get(&cluster).cloned().unwrap_or_default(),
                user: ctx.and_then(|c| c.user.clone()).unwrap_or_default(),
                namespace: ctx
                    .and_then(|c| c.namespace.clone())
                    .filter(|ns| !ns.is_empty()),
                cluster,
                id: ContextId(named.name.clone()),
                source: file.source.clone(),
            });
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    // Fictional data only (rule E7): example.com, 10.x, made-up names. The token and key values
    // are placeholders that the tests assert never appear in output.
    const BASIC: &str = "\
apiVersion: v1
kind: Config
current-context: staging
clusters:
- name: c-staging
  cluster:
    server: https://10.0.0.1:6443
    certificate-authority-data: ZmFrZQ==
- name: c-dev
  cluster:
    server: https://dev.example.com:6443
users:
- name: u-ana
  user:
    token: FAKE-TOKEN-DO-NOT-LEAK
contexts:
- name: staging
  context:
    cluster: c-staging
    user: u-ana
    namespace: payments
- name: dev
  context:
    cluster: c-dev
    user: u-ana
";

    fn src() -> PathBuf {
        PathBuf::from("/fake/home/.kube/config")
    }

    #[test]
    fn parses_contexts_sorted_with_server_namespace_and_current() {
        // provenance: derived from the kubeconfig v1 schema
        // (https://kubernetes.io/docs/reference/config-api/kubeconfig.v1/, read 2026-11-29):
        // contexts name a cluster, user and optional namespace; clusters carry `server`;
        // `current-context` names one context. Output order is rule A7 (sorted by name).
        let got = parse_contexts(BASIC, &src()).unwrap_or_default();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].id.as_str(), "dev");
        assert_eq!(got[0].server, "https://dev.example.com:6443");
        assert_eq!(got[0].namespace, None);
        assert!(!got[0].is_current);
        assert_eq!(got[1].id.as_str(), "staging");
        assert_eq!(got[1].cluster, "c-staging");
        assert_eq!(got[1].user, "u-ana");
        assert_eq!(got[1].server, "https://10.0.0.1:6443");
        assert_eq!(got[1].namespace.as_deref(), Some("payments"));
        assert!(got[1].is_current);
        assert_eq!(got[1].source, src());
    }

    #[test]
    fn secrets_never_appear_in_output_or_errors() {
        // provenance: derived from rule D7 (docs/engineering-rules.md): tokens never reach
        // logs or UI; only the needed fields are read.
        let got = parse_contexts(BASIC, &src()).unwrap_or_default();
        assert!(!format!("{got:?}").contains("FAKE-TOKEN"));
        let bad = "token: FAKE-TOKEN-DO-NOT-LEAK\ncontexts: [unclosed";
        let err = parse_contexts(bad, &src()).err();
        assert!(matches!(err, Some(BackendError::Kubeconfig { .. })));
        assert!(!format!("{err:?}").contains("FAKE-TOKEN"));
    }

    #[test]
    fn malformed_yaml_is_a_typed_error() {
        // provenance: derived from BackendError::Kubeconfig docs (backend.rs).
        let err = parse_contexts("contexts: {not: a list}", &src()).err();
        assert!(matches!(err, Some(BackendError::Kubeconfig { path, .. }) if path == src()));
    }

    #[test]
    fn empty_and_context_free_documents_have_no_contexts() {
        // provenance: derived from the kubeconfig schema: every list is optional.
        assert_eq!(parse_contexts("", &src()), Ok(vec![]));
        assert_eq!(
            parse_contexts("contexts:\nclusters: null\n", &src()),
            Ok(vec![])
        );
    }

    #[test]
    fn dangling_cluster_keeps_the_context_with_empty_server() {
        // provenance: derived from kubectl behaviour documented at
        // https://kubernetes.io/docs/concepts/configuration/organize-cluster-access-kubeconfig/
        // (read 2026-11-29): a context may name a cluster that is not defined; listing contexts
        // does not validate it. We show the context with no server rather than invent one.
        let yaml = "contexts:\n- name: lone\n  context:\n    cluster: nowhere\n    user: u\n";
        let got = parse_contexts(yaml, &src()).unwrap_or_default();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].server, "");
    }

    #[test]
    fn paths_split_kubeconfig_and_skip_empty_entries() {
        // provenance: derived from kubectl docs (organize-cluster-access-kubeconfig, read
        // 2026-11-29): KUBECONFIG is a list separated by the OS path separator.
        let joined = std::env::join_paths(["/a/one", "/b/two"]).unwrap_or_default();
        let got = kubeconfig_paths(Some(&joined), Some(Path::new("/h")));
        assert_eq!(got, vec![PathBuf::from("/a/one"), PathBuf::from("/b/two")]);
        let sep = if cfg!(windows) { ";" } else { ":" };
        let gappy = OsString::from(format!("{sep}/a/one{sep}{sep}"));
        assert_eq!(
            kubeconfig_paths(Some(&gappy), None),
            vec![PathBuf::from("/a/one")]
        );
    }

    #[test]
    fn paths_fall_back_to_home_kube_config() {
        // provenance: derived from kubectl docs (read 2026-11-29): with KUBECONFIG unset the
        // default is $HOME/.kube/config. An empty KUBECONFIG counts as unset.
        let home = Path::new("/fake/home");
        let want = vec![home.join(".kube").join("config")];
        assert_eq!(kubeconfig_paths(None, Some(home)), want);
        assert_eq!(kubeconfig_paths(Some(OsStr::new("")), Some(home)), want);
        assert_eq!(kubeconfig_paths(None, None), Vec::<PathBuf>::new());
    }

    fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap_or_default();
        path
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lens-kubeconfig-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_default();
        dir
    }

    #[test]
    fn first_file_wins_on_duplicate_names_and_current_context() {
        // provenance: derived from kubectl docs (organize-cluster-access-kubeconfig, read
        // 2026-11-29): when merging, the first file to set a value or define a name wins, and
        // current-context comes from the first file that sets it. A context may use a cluster
        // defined in another file.
        let dir = scratch("merge");
        let a = write(
            &dir,
            "a.yaml",
            "current-context: shared\ncontexts:\n- name: shared\n  context: {cluster: k1, user: ua}\n",
        );
        let b = write(
            &dir,
            "b.yaml",
            "current-context: other\nclusters:\n- name: k1\n  cluster: {server: 'https://10.1.1.1'}\n\
contexts:\n- name: shared\n  context: {cluster: k2, user: ub}\n- name: other\n  context: {cluster: k1, user: ub}\n",
        );
        let got = read_contexts(&[a.clone(), b]).unwrap_or_default();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].id.as_str(), "other");
        assert!(!got[0].is_current);
        assert_eq!(got[1].id.as_str(), "shared");
        assert_eq!(got[1].user, "ua");
        assert_eq!(got[1].source, a);
        assert_eq!(got[1].server, "https://10.1.1.1");
        assert!(got[1].is_current);
        std::fs::remove_dir_all(&dir).unwrap_or_default();
    }

    #[test]
    fn missing_files_are_skipped_and_none_found_is_an_error() {
        // provenance: derived from the task brief and kubectl, which skips KUBECONFIG entries
        // that do not exist; BackendError::NoKubeconfig docs (backend.rs).
        let dir = scratch("missing");
        let real = write(&dir, "real.yaml", BASIC);
        let ghost = dir.join("ghost.yaml");
        let got = read_contexts(&[ghost.clone(), real]).unwrap_or_default();
        assert_eq!(got.len(), 2);
        assert_eq!(
            read_contexts(std::slice::from_ref(&ghost)),
            Err(BackendError::NoKubeconfig {
                looked_in: vec![ghost]
            })
        );
        assert!(matches!(
            read_contexts(&[]),
            Err(BackendError::NoKubeconfig { .. })
        ));
        std::fs::remove_dir_all(&dir).unwrap_or_default();
    }

    #[test]
    fn a_malformed_file_in_the_list_is_an_error() {
        // provenance: derived from BackendError::Kubeconfig docs (backend.rs): a file that
        // cannot be parsed is reported, not silently skipped.
        let dir = scratch("bad");
        let bad = write(&dir, "bad.yaml", "contexts: [unclosed");
        assert!(matches!(
            read_contexts(&[bad]),
            Err(BackendError::Kubeconfig { .. })
        ));
        std::fs::remove_dir_all(&dir).unwrap_or_default();
    }

    proptest::proptest! {
        #[test]
        fn parse_contexts_never_panics(text in "\\PC{0,400}") {
            // provenance: derived from rule B2: library code must not panic on outside input.
            let _ = parse_contexts(&text, Path::new("/fake/config"));
        }

        #[test]
        fn parse_contexts_output_is_sorted(names in proptest::collection::vec("[a-z]{1,6}", 0..8)) {
            // provenance: derived from rule A7 (deterministic output).
            let items: Vec<String> = names
                .iter()
                .map(|n| format!("{{name: {n}, context: {{cluster: c, user: u}}}}"))
                .collect();
            let yaml = format!("contexts: [{}]\n", items.join(", "));
            let got = parse_contexts(&yaml, Path::new("/fake/config")).unwrap_or_default();
            let mut sorted = got.clone();
            sorted.sort();
            proptest::prop_assert_eq!(got, sorted);
        }
    }
}
