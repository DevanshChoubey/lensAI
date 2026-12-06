//! Where the kubeconfig files are (rule D6: finding them contacts no cluster).
//!
//! Contexts themselves are read by [`crate::KubeBackend::list_contexts`], through kubecortex, so
//! a context's id is exactly the name KubeCortex's client cache connects with. One reader, one
//! set of names.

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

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
}
