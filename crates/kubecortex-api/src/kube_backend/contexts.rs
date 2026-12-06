//! Listing contexts from kubeconfig files, with no cluster contact (rule D6).

use crate::backend::BackendError;
use kubecortex_core::{ContextId, ContextInfo};
use kubecortex_kube::context_resolve::{SourceConfig, resolve_from};
use kubecortex_kube::kube::config::Kubeconfig;
use std::path::PathBuf;

pub(super) fn list_contexts(paths: &[PathBuf]) -> Result<Vec<ContextInfo>, BackendError> {
    // Integrator note: KubeCortex's own resolver is used here so the ids listed are exactly the
    // names `ClientCache::get` accepts, including the file prefix it adds to a name that two
    // files share. `kubecortex-api`'s kubeconfig reader may replace this later.
    let mut looked_in = Vec::new();
    let mut configs = Vec::new();
    for path in paths {
        if !path.try_exists().unwrap_or(false) {
            looked_in.push(path.clone());
            continue;
        }
        // A parse error can quote credential values, so it is never passed on (rule D7).
        let config = Kubeconfig::read_from(path).map_err(|_| BackendError::Kubeconfig {
            path: path.clone(),
            message: "the file could not be read or is not a valid kubeconfig".to_owned(),
        })?;
        configs.push(SourceConfig {
            source: path.clone(),
            config,
        });
    }
    if configs.is_empty() {
        return Err(BackendError::NoKubeconfig { looked_in });
    }
    let mut contexts: Vec<ContextInfo> = resolve_from(&configs)
        .into_iter()
        .map(|c| ContextInfo {
            id: ContextId(c.display_name),
            cluster: c.cluster,
            server: c.server,
            user: c.user,
            namespace: Some(c.namespace).filter(|ns| !ns.is_empty()),
            source: c.source,
            is_current: c.is_current,
        })
        .collect();
    contexts.sort();
    Ok(contexts)
}

#[cfg(test)]
mod tests {
    use super::super::KubeBackend;
    use super::super::test_support::{KUBECONFIG, scratch, write_kubeconfig};
    use crate::backend::{BackendError, ClusterBackend};
    use kubecortex_core::ContextId;
    use std::path::PathBuf;

    #[test]
    fn contexts_are_listed_from_files_without_a_cluster() {
        // provenance: derived from the kubeconfig format (kubernetes.io "Organizing Cluster
        // Access Using kubeconfig Files"): fields are copied from the file just written.
        let dir = scratch("list");
        let path = write_kubeconfig(&dir, "config", KUBECONFIG);
        let list = KubeBackend::new(vec![path.clone()])
            .list_contexts()
            .expect("contexts");
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, ContextId("ctx-a".to_owned()));
        assert_eq!(list[0].namespace, None);
        assert!(!list[0].is_current);
        assert_eq!(list[1].id, ContextId("ctx-b".to_owned()));
        assert_eq!(list[1].namespace.as_deref(), Some("shop"));
        assert_eq!(list[1].server, "https://10.0.0.2:6443");
        assert_eq!(list[1].user, "user-a");
        assert!(list[1].is_current);
        assert_eq!(list[1].source, path);
    }

    #[test]
    fn no_file_is_no_kubeconfig() {
        // provenance: derived from BackendError::NoKubeconfig's doc.
        let missing = PathBuf::from("/nonexistent-lens-dir/config");
        let err = KubeBackend::new(vec![missing.clone()])
            .list_contexts()
            .expect_err("no file");
        assert_eq!(
            err,
            BackendError::NoKubeconfig {
                looked_in: vec![missing]
            }
        );
        assert!(matches!(
            KubeBackend::new(Vec::new()).list_contexts(),
            Err(BackendError::NoKubeconfig { .. })
        ));
    }

    #[test]
    fn a_broken_file_is_named_without_quoting_it() {
        // provenance: derived from rule D7: a parse error can quote credentials.
        let dir = scratch("broken");
        let path = write_kubeconfig(&dir, "config", "contexts: [token: hunter2-fictional");
        let err = KubeBackend::new(vec![path])
            .list_contexts()
            .expect_err("broken");
        std::fs::remove_dir_all(&dir).ok();
        match err {
            BackendError::Kubeconfig { message, .. } => assert!(!message.contains("hunter2")),
            BackendError::NoKubeconfig { .. } => panic!("wrong error"),
        }
    }
}
