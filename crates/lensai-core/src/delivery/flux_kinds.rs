//! The Flux kinds the app reads, as one closed table (rule A3): one place says each kind's group,
//! plural, parsed versions, and whether the app may ask it to reconcile or suspend. One generic
//! parser in `flux.rs` reads all of them.

use crate::operators::KindProbe;
use serde::{Deserialize, Serialize};

/// A Flux kind. Closed: a new kind must fail to compile until every table below decides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FluxResourceKind {
    /// `source.toolkit.fluxcd.io` `GitRepository`.
    GitRepository,
    /// `source.toolkit.fluxcd.io` `OCIRepository`.
    OciRepository,
    /// `source.toolkit.fluxcd.io` `HelmRepository`.
    HelmRepository,
    /// `source.toolkit.fluxcd.io` `HelmChart`.
    HelmChart,
    /// `source.toolkit.fluxcd.io` `Bucket`.
    Bucket,
    /// `kustomize.toolkit.fluxcd.io` `Kustomization`.
    Kustomization,
    /// `helm.toolkit.fluxcd.io` `HelmRelease`.
    HelmRelease,
    /// `image.toolkit.fluxcd.io` `ImageRepository`.
    ImageRepository,
    /// `image.toolkit.fluxcd.io` `ImagePolicy`.
    ImagePolicy,
    /// `image.toolkit.fluxcd.io` `ImageUpdateAutomation`.
    ImageUpdateAutomation,
    /// `notification.toolkit.fluxcd.io` `Alert`.
    Alert,
    /// `notification.toolkit.fluxcd.io` `Provider`.
    Provider,
    /// `notification.toolkit.fluxcd.io` `Receiver`.
    Receiver,
}

impl FluxResourceKind {
    /// Every kind, in the order screens group them: sources, appliers, image automation,
    /// notification.
    pub const ALL: [Self; 13] = [
        Self::GitRepository,
        Self::OciRepository,
        Self::HelmRepository,
        Self::HelmChart,
        Self::Bucket,
        Self::Kustomization,
        Self::HelmRelease,
        Self::ImageRepository,
        Self::ImagePolicy,
        Self::ImageUpdateAutomation,
        Self::Alert,
        Self::Provider,
        Self::Receiver,
    ];

    /// The kind as written in `kind:`.
    pub fn kind_name(self) -> &'static str {
        match self {
            Self::GitRepository => "GitRepository",
            Self::OciRepository => "OCIRepository",
            Self::HelmRepository => "HelmRepository",
            Self::HelmChart => "HelmChart",
            Self::Bucket => "Bucket",
            Self::Kustomization => "Kustomization",
            Self::HelmRelease => "HelmRelease",
            Self::ImageRepository => "ImageRepository",
            Self::ImagePolicy => "ImagePolicy",
            Self::ImageUpdateAutomation => "ImageUpdateAutomation",
            Self::Alert => "Alert",
            Self::Provider => "Provider",
            Self::Receiver => "Receiver",
        }
    }

    /// The API group.
    pub fn group(self) -> &'static str {
        match self {
            Self::GitRepository
            | Self::OciRepository
            | Self::HelmRepository
            | Self::HelmChart
            | Self::Bucket => "source.toolkit.fluxcd.io",
            Self::Kustomization => "kustomize.toolkit.fluxcd.io",
            Self::HelmRelease => "helm.toolkit.fluxcd.io",
            Self::ImageRepository | Self::ImagePolicy | Self::ImageUpdateAutomation => {
                "image.toolkit.fluxcd.io"
            }
            Self::Alert | Self::Provider | Self::Receiver => "notification.toolkit.fluxcd.io",
        }
    }

    /// The plural resource name.
    pub fn plural(self) -> &'static str {
        match self {
            Self::GitRepository => "gitrepositories",
            Self::OciRepository => "ocirepositories",
            Self::HelmRepository => "helmrepositories",
            Self::HelmChart => "helmcharts",
            Self::Bucket => "buckets",
            Self::Kustomization => "kustomizations",
            Self::HelmRelease => "helmreleases",
            Self::ImageRepository => "imagerepositories",
            Self::ImagePolicy => "imagepolicies",
            Self::ImageUpdateAutomation => "imageupdateautomations",
            Self::Alert => "alerts",
            Self::Provider => "providers",
            Self::Receiver => "receivers",
        }
    }

    /// The `CustomResourceDefinition` name, `<plural>.<group>`.
    pub fn crd_name(self) -> String {
        format!("{}.{}", self.plural(), self.group())
    }

    /// The versions the app parses, newest first. Only each kind's GA version: an older Flux
    /// that serves only a beta version shows `UnsupportedVersion`, not a guess (rule A1). The
    /// table is `pending` verification against the API references (recalled, see the test).
    pub fn known_versions(self) -> &'static [&'static str] {
        match self {
            Self::GitRepository
            | Self::OciRepository
            | Self::HelmRepository
            | Self::HelmChart
            | Self::Bucket
            | Self::Kustomization
            | Self::ImageRepository
            | Self::ImagePolicy
            | Self::ImageUpdateAutomation
            | Self::Receiver => &["v1"],
            Self::HelmRelease => &["v2"],
            Self::Alert | Self::Provider => &["v1beta3"],
        }
    }

    /// What to look for to tell whether this kind is installed.
    pub fn probe(self) -> KindProbe {
        KindProbe {
            label: self.kind_name().to_owned(),
            crd_name: self.crd_name(),
            group: self.group().to_owned(),
            plural: self.plural().to_owned(),
            known_versions: self
                .known_versions()
                .iter()
                .map(|v| (*v).to_owned())
                .collect(),
        }
    }

    /// `None` when the kind takes a reconcile request (the annotation
    /// `reconcile.fluxcd.io/requestedAt`); otherwise why not. The kinds without a Flux CLI
    /// `reconcile` command (`ImagePolicy`, Alert, Provider) are refused rather than guessed.
    pub fn reconcile_refusal(self) -> Option<&'static str> {
        match self {
            Self::GitRepository
            | Self::OciRepository
            | Self::HelmRepository
            | Self::HelmChart
            | Self::Bucket
            | Self::Kustomization
            | Self::HelmRelease
            | Self::ImageRepository
            | Self::ImageUpdateAutomation
            | Self::Receiver => None,
            Self::ImagePolicy => {
                Some("an ImagePolicy has no reconcile request: it follows its ImageRepository")
            }
            Self::Alert | Self::Provider => {
                Some("Flux has no reconcile request for this kind: it is read when it changes")
            }
        }
    }

    /// `None` when the kind has `spec.suspend`; otherwise why not.
    pub fn suspend_refusal(self) -> Option<&'static str> {
        match self {
            Self::GitRepository
            | Self::OciRepository
            | Self::HelmRepository
            | Self::HelmChart
            | Self::Bucket
            | Self::Kustomization
            | Self::HelmRelease
            | Self::ImageRepository
            | Self::ImageUpdateAutomation
            | Self::Alert
            | Self::Provider
            | Self::Receiver => None,
            Self::ImagePolicy => Some("an ImagePolicy has no spec.suspend"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: `pending` verification, recalled from the Flux API references (fluxcd.io/flux/
    // components/*/api) and the Flux CLI command tree (`flux reconcile|suspend|resume ...`), not
    // re-read this session (no network). CRD names are `<plural>.<group>` (Kubernetes CRD docs).

    #[test]
    fn crd_names_are_plural_dot_group_and_unique() {
        let mut names: Vec<String> = FluxResourceKind::ALL.iter().map(|k| k.crd_name()).collect();
        assert!(names.contains(&"kustomizations.kustomize.toolkit.fluxcd.io".to_owned()));
        assert!(names.contains(&"ocirepositories.source.toolkit.fluxcd.io".to_owned()));
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 13);
    }

    #[test]
    fn the_probe_names_the_crd_and_the_versions_parsed() {
        let probe = FluxResourceKind::HelmRelease.probe();
        assert_eq!(probe.crd_name, "helmreleases.helm.toolkit.fluxcd.io");
        assert_eq!(probe.known_versions, vec!["v2".to_owned()]);
        // The step 0 family probe (`Kustomization`, v1) is the same answer as the kind's.
        let family = crate::OperatorFamily::Flux;
        let kind = FluxResourceKind::Kustomization.probe();
        assert_eq!(kind.crd_name, family.crd_name());
        assert_eq!(kind.known_versions, family.known_versions());
    }

    #[test]
    fn kinds_without_a_reconcile_request_or_suspend_say_why() {
        assert!(FluxResourceKind::ImagePolicy.reconcile_refusal().is_some());
        assert!(FluxResourceKind::ImagePolicy.suspend_refusal().is_some());
        assert!(FluxResourceKind::Alert.reconcile_refusal().is_some());
        assert!(FluxResourceKind::Alert.suspend_refusal().is_none());
        assert!(
            FluxResourceKind::Kustomization
                .reconcile_refusal()
                .is_none()
        );
    }
}
