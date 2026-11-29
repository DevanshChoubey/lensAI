//! The External Secrets kinds the app reads, and the API version it reads them at.

use crate::{Access, CrdKind};
use serde::{Deserialize, Serialize};

/// The API group of every kind here (external-secrets.io API reference, read 2026-11-30).
pub const GROUP: &str = "external-secrets.io";

/// The annotation that asks the controller to refresh one ExternalSecret now. Derived:
/// external-secrets.io FAQ and the ExternalSecret API page, read 2026-11-30:
/// `kubectl annotate es my-es force-sync=$(date +%s) --overwrite`.
pub const FORCE_SYNC_ANNOTATION: &str = "force-sync";

/// A version of `external-secrets.io` the app reads. Closed (rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EsoVersion {
    /// `external-secrets.io/v1`, preferred when served.
    V1,
    /// `external-secrets.io/v1beta1`, used only when `v1` is not served.
    V1beta1,
}

impl EsoVersion {
    /// The version string as it appears in `apiVersion`.
    pub fn name(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V1beta1 => "v1beta1",
        }
    }

    /// `external-secrets.io/<version>`, the `apiVersion` of an object written at this version.
    pub fn api_version(self) -> String {
        format!("{GROUP}/{}", self.name())
    }

    /// Every version the app parses, in preference order.
    pub const PREFERENCE: [Self; 2] = [Self::V1, Self::V1beta1];

    /// The version to read at: `v1` if the cluster serves it, else `v1beta1`, else `None`
    /// (the app parses no version the cluster serves).
    pub fn pick(served: &[String]) -> Option<Self> {
        Self::PREFERENCE
            .into_iter()
            .find(|v| served.iter().any(|s| s == v.name()))
    }
}

/// A kind the app lists. PushSecret is not here: it is reported as not read (see
/// `EsyncView::push_secrets`), because the version it is served at was not verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EsoKind {
    /// A namespaced store.
    SecretStore,
    /// A cluster-scoped store.
    ClusterSecretStore,
    /// A namespaced request to sync one Secret.
    ExternalSecret,
    /// A cluster-scoped request that creates ExternalSecrets in namespaces.
    ClusterExternalSecret,
}

impl EsoKind {
    /// Every listed kind.
    pub const ALL: [Self; 4] = [
        Self::SecretStore,
        Self::ClusterSecretStore,
        Self::ExternalSecret,
        Self::ClusterExternalSecret,
    ];

    /// The kind name.
    pub fn kind_name(self) -> &'static str {
        match self {
            Self::SecretStore => "SecretStore",
            Self::ClusterSecretStore => "ClusterSecretStore",
            Self::ExternalSecret => "ExternalSecret",
            Self::ClusterExternalSecret => "ClusterExternalSecret",
        }
    }

    /// The plural resource name.
    pub fn plural(self) -> &'static str {
        match self {
            Self::SecretStore => "secretstores",
            Self::ClusterSecretStore => "clustersecretstores",
            Self::ExternalSecret => "externalsecrets",
            Self::ClusterExternalSecret => "clusterexternalsecrets",
        }
    }

    /// Whether instances live in namespaces.
    pub fn namespaced(self) -> bool {
        match self {
            Self::SecretStore | Self::ExternalSecret => true,
            Self::ClusterSecretStore | Self::ClusterExternalSecret => false,
        }
    }

    /// The kind as the generic watcher and the merge patch address it, at `version`.
    pub fn crd(self, version: EsoVersion) -> CrdKind {
        CrdKind {
            group: GROUP.to_owned(),
            version: version.name().to_owned(),
            kind: self.kind_name().to_owned(),
            plural: self.plural().to_owned(),
            namespaced: self.namespaced(),
            access: Access::Listable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn served(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn v1_wins_and_v1beta1_is_the_fallback() {
        // derived: wave-11.md "External Secrets": `external-secrets.io/v1`, falling back to
        // `v1beta1` if only that is served.
        assert_eq!(
            EsoVersion::pick(&served(&["v1beta1", "v1"])),
            Some(EsoVersion::V1)
        );
        assert_eq!(
            EsoVersion::pick(&served(&["v1beta1"])),
            Some(EsoVersion::V1beta1)
        );
        assert_eq!(EsoVersion::pick(&served(&["v2"])), None);
        assert_eq!(EsoVersion::pick(&[]), None);
    }

    #[test]
    fn api_versions_and_plurals_are_the_documented_ones() {
        // derived: external-secrets.io API reference (read 2026-11-30): group
        // external-secrets.io; resources secretstores, clustersecretstores, externalsecrets,
        // clusterexternalsecrets; the first two pairs are namespaced and cluster-scoped.
        assert_eq!(EsoVersion::V1.api_version(), "external-secrets.io/v1");
        assert_eq!(
            EsoVersion::V1beta1.api_version(),
            "external-secrets.io/v1beta1"
        );
        let plurals: Vec<_> = EsoKind::ALL.iter().map(|k| k.plural()).collect();
        assert_eq!(
            plurals,
            [
                "secretstores",
                "clustersecretstores",
                "externalsecrets",
                "clusterexternalsecrets"
            ]
        );
        assert!(EsoKind::SecretStore.namespaced() && !EsoKind::ClusterSecretStore.namespaced());
        assert!(
            EsoKind::ExternalSecret.namespaced() && !EsoKind::ClusterExternalSecret.namespaced()
        );
    }
}
