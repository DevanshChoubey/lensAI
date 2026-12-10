//! The Upgrade check (Wave 39, feature 7): what would stop a cluster from moving to a chosen
//! Kubernetes version. Pure data and arithmetic; the reads are in `kubecortex-api` and the drawing
//! in the app. Every part is a value or `Unsupported` with the reason, never "nothing found" for
//! something that was not looked at (rule A1).

mod table;

use crate::sre::{ApiServiceState, BudgetState, Input};
use crate::{ObjectRef, ReleaseRef};
pub use table::{GUIDE_COVERS_THROUGH, GUIDE_SOURCE, REMOVALS, Removal};
use thiserror::Error;

/// Why a version text is not a Kubernetes version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum VersionError {
    /// Nothing before the first dot, or no minor number.
    #[error("it has no major and minor number")]
    Shape,
    /// A number is not a whole number.
    #[error("its major or minor is not a number")]
    NotNumeric,
}

/// A major and minor Kubernetes version. Patch, pre-release and build parts are not kept: the
/// version skew policy and the removal guide speak in minor versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KubeVersion {
    /// The major version (1 for every release so far).
    pub major: u32,
    /// The minor version.
    pub minor: u32,
}

impl KubeVersion {
    /// Parses `v1.34.2`, `1.35`, `v1.31.6+k3s1` (build metadata) and `v1.30.2-gke.100`
    /// (pre-release): what follows the first `+` or `-` is dropped.
    ///
    /// # Errors
    /// [`VersionError`] when there is no numeric major and minor.
    pub fn parse(text: &str) -> Result<Self, VersionError> {
        let core = text.trim().trim_start_matches('v');
        let core = core.split(['+', '-']).next().unwrap_or_default();
        let mut parts = core.split('.');
        let (Some(major), Some(minor)) = (parts.next(), parts.next()) else {
            return Err(VersionError::Shape);
        };
        let number = |p: &str| p.parse::<u32>().map_err(|_| VersionError::NotNumeric);
        Ok(Self {
            major: number(major)?,
            minor: number(minor)?,
        })
    }
}

impl std::fmt::Display for KubeVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "v{}.{}", self.major, self.minor)
    }
}

/// One object of a release's stored manifest: only what the check needs. No object body is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestObject {
    /// `apiVersion` as written.
    pub api_version: String,
    /// `kind`.
    pub kind: String,
    /// `metadata.name`.
    pub name: String,
    /// `metadata.namespace`, when the manifest sets one.
    pub namespace: Option<String>,
}

/// The objects of one release's newest stored revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseObjects {
    /// The release.
    pub release: ReleaseRef,
    /// The revision whose manifest was read.
    pub revision: i64,
    /// Its objects.
    pub objects: Vec<ManifestObject>,
}

/// A node and the kubelet version it reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeKubelet {
    /// The node's name.
    pub name: String,
    /// `status.nodeInfo.kubeletVersion`; `None` until the kubelet has reported.
    pub kubelet_version: Option<String>,
}

/// Everything the check works from. Each part is read or says why not.
#[derive(Debug, Clone)]
pub struct UpgradeInputs {
    /// The API server's version text.
    pub server_version: Input<String>,
    /// Stored manifests of the releases.
    pub manifests: Input<ReleaseObjects>,
    /// The nodes.
    pub nodes: Input<NodeKubelet>,
    /// Disruption budgets.
    pub budgets: Input<BudgetState>,
    /// Aggregated APIs that are not available.
    pub api_services: Input<ApiServiceState>,
    /// What a partial read left out, one line each.
    pub partial: Vec<String>,
}

/// A part of the report: its rows, or why it was not checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradePart<T> {
    /// Read and worked out.
    Read(T),
    /// Not checked, and why.
    Unsupported(String),
}

/// An object whose API version the target no longer serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedUse {
    /// The release whose stored manifest holds it.
    pub release: ReleaseRef,
    /// That release's revision.
    pub revision: i64,
    /// `apiVersion` as written.
    pub api_version: String,
    /// The kind.
    pub kind: String,
    /// The object's name.
    pub name: String,
    /// The release that stopped serving it (minor of Kubernetes 1).
    pub removed_in: u32,
    /// What the guide says to use instead.
    pub replacement: &'static str,
}

/// The removed-API part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedApis {
    /// Objects found, oldest removal first, then by release, kind and name (rule A7).
    pub used: Vec<RemovedUse>,
    /// The releases after the guide's newest section up to the target, `(first, last)` minors, whose
    /// removals are not known. `None` when the guide covers the target.
    pub not_covered: Option<(u32, u32)>,
    /// How many releases' manifests were read.
    pub releases_read: usize,
}

/// What the kubelet version policy says of one node against the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkewVerdict {
    /// Within the policy, `behind` minor versions older than the target.
    Ok {
        /// The gap in minor versions.
        behind: u32,
    },
    /// Older than the policy allows.
    TooOld {
        /// The gap in minor versions.
        behind: u32,
        /// The most the policy allows for this kubelet.
        allowed: u32,
    },
    /// Newer than the target: a kubelet must not be newer than the API server.
    Newer {
        /// How many minor versions ahead of the target.
        ahead: u32,
    },
    /// The version could not be used.
    Unsupported(String),
}

/// One node against the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkewRow {
    /// The node's name.
    pub node: String,
    /// The version as the node reports it.
    pub kubelet: Option<String>,
    /// The verdict.
    pub verdict: SkewVerdict,
}

/// A disruption budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetRow {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
    /// `status.disruptionsAllowed`.
    pub allowed: i32,
}

/// An aggregated API that is not available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggregatedRow {
    /// The `APIService` name.
    pub name: String,
    /// The Service behind it.
    pub backing: ObjectRef,
    /// The condition's message (untrusted text).
    pub message: String,
}

/// The control plane and the steps to the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlPlane {
    /// The version as the server reported it.
    pub reported: String,
    /// Its minor version.
    pub version: KubeVersion,
    /// The minor versions to pass through, in order, ending at the target. Empty when the
    /// target is not newer.
    pub steps: Vec<KubeVersion>,
}

/// The whole check for one target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeReport {
    /// The version asked about.
    pub target: KubeVersion,
    /// The control plane, or why it is not known.
    pub control_plane: UpgradePart<ControlPlane>,
    /// Removed APIs in stored manifests.
    pub removed: UpgradePart<RemovedApis>,
    /// Kubelet skew.
    pub skew: UpgradePart<Vec<SkewRow>>,
    /// Disruption budgets.
    pub budgets: UpgradePart<Vec<BudgetRow>>,
    /// Aggregated APIs that are not available.
    pub aggregated: UpgradePart<Vec<AggregatedRow>>,
    /// What a partial read left out.
    pub partial: Vec<String>,
}

fn read<T: Clone>(input: &Input<T>, what: &str) -> UpgradePart<Vec<T>> {
    match input {
        Input::Read { rows, .. } => UpgradePart::Read(rows.clone()),
        Input::Unsupported { reason } => UpgradePart::Unsupported(format!("{what}: {reason}")),
    }
}

/// The most minor versions a kubelet may be older than the API server (observed 2026-12-10,
/// <https://kubernetes.io/releases/version-skew-policy/>): three, and two for a kubelet below 1.25.
const fn allowed_behind(kubelet_minor: u32) -> u32 {
    if kubelet_minor < 25 { 2 } else { 3 }
}

fn skew_of(target: KubeVersion, node: &NodeKubelet) -> SkewRow {
    let verdict = match node.kubelet_version.as_deref() {
        None => SkewVerdict::Unsupported("the kubelet has not reported its version".to_owned()),
        Some(text) => match KubeVersion::parse(text) {
            Err(e) => {
                SkewVerdict::Unsupported(format!("the version \"{text}\" is not usable: {e}"))
            }
            Ok(k) if k.major != target.major => SkewVerdict::Unsupported(format!(
                "the version {k} has a different major than {target}"
            )),
            Ok(k) if k.minor > target.minor => SkewVerdict::Newer {
                ahead: k.minor - target.minor,
            },
            Ok(k) => {
                let behind = target.minor - k.minor;
                let allowed = allowed_behind(k.minor);
                if behind > allowed {
                    SkewVerdict::TooOld { behind, allowed }
                } else {
                    SkewVerdict::Ok { behind }
                }
            }
        },
    };
    SkewRow {
        node: node.name.clone(),
        kubelet: node.kubelet_version.clone(),
        verdict,
    }
}

fn control_plane(target: KubeVersion, server: &Input<String>) -> UpgradePart<ControlPlane> {
    let Input::Read { rows, .. } = server else {
        let reason = match server {
            Input::Unsupported { reason } => reason.as_str(),
            Input::Read { .. } => "",
        };
        return UpgradePart::Unsupported(format!("the server version was not read: {reason}"));
    };
    let Some(text) = rows.first() else {
        return UpgradePart::Unsupported("the server did not say its version".to_owned());
    };
    match KubeVersion::parse(text) {
        Err(e) => {
            UpgradePart::Unsupported(format!("the server version \"{text}\" is not usable: {e}"))
        }
        Ok(version) if version.major != target.major => UpgradePart::Unsupported(format!(
            "the server version {version} has a different major than {target}"
        )),
        Ok(version) => UpgradePart::Read(ControlPlane {
            reported: text.clone(),
            version,
            steps: (version.minor + 1..=target.minor)
                .map(|minor| KubeVersion {
                    major: version.major,
                    minor,
                })
                .collect(),
        }),
    }
}

fn removed_of(target: KubeVersion, manifests: &Input<ReleaseObjects>) -> UpgradePart<RemovedApis> {
    let Input::Read { rows, .. } = manifests else {
        let reason = match manifests {
            Input::Unsupported { reason } => reason.as_str(),
            Input::Read { .. } => "",
        };
        return UpgradePart::Unsupported(format!("release manifests were not read: {reason}"));
    };
    if target.major != 1 {
        return UpgradePart::Unsupported(format!(
            "the removal guide is for Kubernetes 1, not {target}"
        ));
    }
    let mut used = Vec::new();
    for release in rows {
        for object in &release.objects {
            let hit = REMOVALS.iter().find(|r| {
                r.removed_in <= target.minor
                    && r.group_version == object.api_version
                    && r.kind == object.kind
            });
            if let Some(r) = hit {
                used.push(RemovedUse {
                    release: release.release.clone(),
                    revision: release.revision,
                    api_version: object.api_version.clone(),
                    kind: object.kind.clone(),
                    name: object.name.clone(),
                    removed_in: r.removed_in,
                    replacement: r.replacement,
                });
            }
        }
    }
    used.sort_by(|a, b| {
        (a.removed_in, &a.kind, &a.release, &a.name, &a.api_version).cmp(&(
            b.removed_in,
            &b.kind,
            &b.release,
            &b.name,
            &b.api_version,
        ))
    });
    let not_covered =
        (target.minor > GUIDE_COVERS_THROUGH).then_some((GUIDE_COVERS_THROUGH + 1, target.minor));
    UpgradePart::Read(RemovedApis {
        used,
        not_covered,
        releases_read: rows.len(),
    })
}

/// Works the check out for `target`.
pub fn check_upgrade(target: KubeVersion, inputs: &UpgradeInputs) -> UpgradeReport {
    let skew = match read(&inputs.nodes, "nodes") {
        UpgradePart::Read(nodes) => {
            let mut rows: Vec<SkewRow> = nodes.iter().map(|n| skew_of(target, n)).collect();
            rows.sort_by(|a, b| a.node.cmp(&b.node));
            UpgradePart::Read(rows)
        }
        UpgradePart::Unsupported(r) => UpgradePart::Unsupported(r),
    };
    let budgets = match read(&inputs.budgets, "disruption budgets") {
        UpgradePart::Read(rows) => {
            let mut rows: Vec<BudgetRow> = rows
                .iter()
                .map(|b| BudgetRow {
                    namespace: b.anchor.name.clone(),
                    name: b.budget.clone(),
                    allowed: b.disruptions_allowed,
                })
                .collect();
            // Budgets that allow none (they hold up a drain) come first; the sort is stable.
            rows.sort_by_key(|b| b.allowed != 0);
            UpgradePart::Read(rows)
        }
        UpgradePart::Unsupported(r) => UpgradePart::Unsupported(r),
    };
    let aggregated = match read(&inputs.api_services, "aggregated APIs") {
        UpgradePart::Read(rows) => UpgradePart::Read(
            rows.iter()
                .map(|a| AggregatedRow {
                    name: a.name.clone(),
                    backing: a.backing.clone(),
                    message: a.message.clone(),
                })
                .collect(),
        ),
        UpgradePart::Unsupported(r) => UpgradePart::Unsupported(r),
    };
    UpgradeReport {
        target,
        control_plane: control_plane(target, &inputs.server_version),
        removed: removed_of(target, &inputs.manifests),
        skew,
        budgets,
        aggregated,
        partial: inputs.partial.clone(),
    }
}

impl UpgradeReport {
    /// Removed APIs still in use, as a count; `None` when that part was not checked.
    pub fn removed_count(&self) -> Option<usize> {
        match &self.removed {
            UpgradePart::Read(r) => Some(r.used.len()),
            UpgradePart::Unsupported(_) => None,
        }
    }

    /// Nodes that block: older than the policy allows, or newer than the target.
    pub fn skew_blockers(&self) -> Option<usize> {
        match &self.skew {
            UpgradePart::Read(rows) => Some(
                rows.iter()
                    .filter(|r| {
                        matches!(
                            r.verdict,
                            SkewVerdict::TooOld { .. } | SkewVerdict::Newer { .. }
                        )
                    })
                    .count(),
            ),
            UpgradePart::Unsupported(_) => None,
        }
    }

    /// Disruption budgets that allow no disruption.
    pub fn budgets_at_zero(&self) -> Option<usize> {
        match &self.budgets {
            UpgradePart::Read(rows) => Some(rows.iter().filter(|b| b.allowed == 0).count()),
            UpgradePart::Unsupported(_) => None,
        }
    }

    /// Aggregated APIs that need a look.
    pub fn aggregated_count(&self) -> Option<usize> {
        match &self.aggregated {
            UpgradePart::Read(rows) => Some(rows.len()),
            UpgradePart::Unsupported(_) => None,
        }
    }

    /// Things that block the target: removed APIs in use, kubelets outside the policy and
    /// budgets that allow nothing. Parts that were not checked count nothing here and are
    /// named by [`UpgradeReport::unchecked`].
    pub fn blocks(&self) -> usize {
        self.removed_count().unwrap_or(0)
            + self.skew_blockers().unwrap_or(0)
            + self.budgets_at_zero().unwrap_or(0)
    }

    /// Names of the parts that were not checked at all.
    pub fn unchecked(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.removed_count().is_none() {
            out.push("Removed APIs");
        }
        if self.skew_blockers().is_none() {
            out.push("Kubelet version skew");
        }
        if self.budgets_at_zero().is_none() {
            out.push("Disruption budgets");
        }
        if self.aggregated_count().is_none() {
            out.push("Aggregated APIs");
        }
        out
    }
}

#[cfg(test)]
mod tests;
