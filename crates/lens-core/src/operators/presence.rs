//! Whether an operator family is installed, and how far the app can read it (rule A1).

use crate::Access;
use serde::{Deserialize, Serialize};

/// An operator family the app knows. Closed (rule A3): a later wave adds a variant, and every
/// `match` over it then fails to compile until it decides what to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum OperatorFamily {
    /// Argo CD (`argoproj.io` `Application`).
    ArgoCd,
    /// Flux (`kustomize.toolkit.fluxcd.io` `Kustomization` and its siblings).
    Flux,
    /// Argo Rollouts (`argoproj.io` `Rollout`).
    ArgoRollouts,
    /// KEDA (`keda.sh` `ScaledObject`), Wave 11.
    Keda,
    /// Karpenter (`karpenter.sh` `NodePool`), Wave 11.
    Karpenter,
    /// Vertical Pod Autoscaler (`autoscaling.k8s.io` `VerticalPodAutoscaler`), Wave 11.
    Vpa,
    /// External Secrets (`external-secrets.io` `ExternalSecret`).
    ExternalSecrets,
}

impl OperatorFamily {
    /// The delivery and secret sync families, in the order screens show them.
    pub const ALL: [Self; 4] = [
        Self::ArgoCd,
        Self::Flux,
        Self::ArgoRollouts,
        Self::ExternalSecrets,
    ];

    /// The scaling families (Wave 11), in the order the scaling home shows them.
    pub const SCALING: [Self; 3] = [Self::Keda, Self::Vpa, Self::Karpenter];

    /// The name shown to the user: the upstream project's own name.
    pub fn label(self) -> &'static str {
        match self {
            Self::ArgoCd => "Argo CD",
            Self::Flux => "Flux",
            Self::ArgoRollouts => "Argo Rollouts",
            Self::Keda => "KEDA",
            Self::Karpenter => "Karpenter",
            Self::Vpa => "Vertical Pod Autoscaler",
            Self::ExternalSecrets => "External Secrets",
        }
    }

    /// The name of the `CustomResourceDefinition` whose presence means the family is installed.
    /// A screen for an absent family names it (wave-10.md "Done when").
    pub fn crd_name(self) -> &'static str {
        match self {
            Self::ArgoCd => "applications.argoproj.io",
            Self::Flux => "kustomizations.kustomize.toolkit.fluxcd.io",
            Self::ArgoRollouts => "rollouts.argoproj.io",
            Self::Keda => "scaledobjects.keda.sh",
            Self::Karpenter => "nodepools.karpenter.sh",
            Self::Vpa => "verticalpodautoscalers.autoscaling.k8s.io",
            Self::ExternalSecrets => "externalsecrets.external-secrets.io",
        }
    }

    /// The API group of the probed kind.
    pub fn group(self) -> &'static str {
        match self {
            Self::ArgoCd | Self::ArgoRollouts => "argoproj.io",
            Self::Flux => "kustomize.toolkit.fluxcd.io",
            Self::Keda => "keda.sh",
            Self::Karpenter => "karpenter.sh",
            Self::Vpa => "autoscaling.k8s.io",
            Self::ExternalSecrets => "external-secrets.io",
        }
    }

    /// The plural resource name of the probed kind (used for the access review).
    pub fn plural(self) -> &'static str {
        match self {
            Self::ArgoCd => "applications",
            Self::Flux => "kustomizations",
            Self::ArgoRollouts => "rollouts",
            Self::Keda => "scaledobjects",
            Self::Karpenter => "nodepools",
            Self::Vpa => "verticalpodautoscalers",
            Self::ExternalSecrets => "externalsecrets",
        }
    }

    /// The API versions of the probed kind this app parses.
    pub fn known_versions(self) -> &'static [&'static str] {
        match self {
            Self::ArgoCd | Self::ArgoRollouts | Self::Keda => &["v1alpha1"],
            Self::Flux | Self::Karpenter | Self::Vpa => &["v1"],
            Self::ExternalSecrets => &["v1", "v1beta1"],
        }
    }
}

/// What the cluster showed for a family's probe CRD, before it is judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrdSeen {
    /// The CRD does not exist (the server answered 404).
    Absent,
    /// The CRD list or read itself failed or was refused, so presence cannot be told.
    Unreadable {
        /// Why.
        reason: String,
    },
    /// The CRD exists.
    Present {
        /// The versions it serves, in any order.
        served: Vec<String>,
        /// Whether the user may list instances of the kind.
        access: Access,
    },
}

/// One family's presence, closed (wave-10.md "Done when"). Never an empty list standing in for
/// "absent" or "forbidden" (rule A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperatorPresence {
    /// The CRD exists, instances can be listed and a served version is one the app parses.
    Installed {
        /// Every served version of the kind, sorted.
        served_versions: Vec<String>,
    },
    /// No CRD: the operator is not installed.
    NotInstalled {
        /// The CRD that was looked for.
        crd: String,
    },
    /// The CRD exists (or could not be looked up) but instances cannot be read.
    NotReadable {
        /// Why, in words for the user.
        reason: String,
    },
    /// The CRD exists but serves no version this app parses.
    UnsupportedVersion {
        /// What it serves, sorted.
        served: Vec<String>,
        /// What the app parses.
        known: Vec<String>,
    },
}

/// A family with its presence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperatorStatus {
    /// The family.
    pub family: OperatorFamily,
    /// Whether, and how far, it can be read.
    pub presence: OperatorPresence,
}

impl OperatorFamily {
    /// What to look for to tell whether the family's probe kind is installed.
    pub fn probe(self) -> KindProbe {
        KindProbe {
            label: self.label().to_owned(),
            crd_name: self.crd_name().to_owned(),
            group: self.group().to_owned(),
            plural: self.plural().to_owned(),
            known_versions: self
                .known_versions()
                .iter()
                .map(|v| (*v).to_owned())
                .collect(),
        }
    }
}

impl OperatorPresence {
    /// Judges what was seen. Order of checks when more than one applies: an unreadable lookup
    /// and a forbidden list are `NotReadable` before the version is judged, because nothing
    /// could be parsed either way.
    pub fn judge(family: OperatorFamily, seen: CrdSeen) -> Self {
        Self::judge_kind(&family.probe(), seen)
    }

    /// The same judgement for any one kind, named by its probe (Wave 10: Flux and Rollouts have
    /// several kinds per family, each its own CRD and its own versions).
    pub fn judge_kind(probe: &KindProbe, seen: CrdSeen) -> Self {
        match seen {
            CrdSeen::Absent => Self::NotInstalled {
                crd: probe.crd_name.clone(),
            },
            CrdSeen::Unreadable { reason } => Self::NotReadable { reason },
            CrdSeen::Present { mut served, access } => {
                served.sort();
                served.dedup();
                match access {
                    Access::Forbidden => Self::NotReadable {
                        reason: format!(
                            "{} is installed but listing {}.{} is forbidden for this user",
                            probe.label, probe.plural, probe.group
                        ),
                    },
                    Access::Listable => {
                        if served.iter().any(|v| probe.known_versions.contains(v)) {
                            Self::Installed {
                                served_versions: served,
                            }
                        } else {
                            Self::UnsupportedVersion {
                                served,
                                known: probe.known_versions.clone(),
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What to look for to tell whether one kind is installed: its CRD, the group and plural for the
/// access review, and the versions this app parses.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct KindProbe {
    /// The name shown when the kind cannot be read (the family or the kind).
    pub label: String,
    /// The `CustomResourceDefinition`'s name, `<plural>.<group>`.
    pub crd_name: String,
    /// The API group.
    pub group: String,
    /// The plural resource name.
    pub plural: String,
    /// The versions this app parses, newest preferred first.
    pub known_versions: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn present(versions: &[&str], access: Access) -> CrdSeen {
        CrdSeen::Present {
            served: versions.iter().map(|v| (*v).to_owned()).collect(),
            access,
        }
    }

    #[test]
    fn crd_names_are_plural_dot_group() {
        // derived: a CRD's metadata.name is `<plural>.<group>` (Kubernetes CRD docs,
        // kubernetes.io/docs/tasks/extend-kubernetes/custom-resources/custom-resource-definitions,
        // read 2026-11-30); the groups are argoproj.io and kustomize.toolkit.fluxcd.io
        // (wave-10.md "Tasks").
        for family in OperatorFamily::ALL {
            assert_eq!(
                family.crd_name(),
                format!("{}.{}", family.plural(), family.group())
            );
        }
    }

    #[test]
    fn an_absent_crd_is_not_installed_and_names_the_crd() {
        // derived: wave-10.md "Done when": NotInstalled (no CRD); the screen names the CRD.
        assert_eq!(
            OperatorPresence::judge(OperatorFamily::ArgoCd, CrdSeen::Absent),
            OperatorPresence::NotInstalled {
                crd: "applications.argoproj.io".into()
            }
        );
    }

    #[test]
    fn a_present_forbidden_crd_is_not_readable() {
        // derived: wave-10.md "Done when": NotReadable (CRD present, list forbidden).
        let got =
            OperatorPresence::judge(OperatorFamily::Flux, present(&["v1"], Access::Forbidden));
        assert!(matches!(got, OperatorPresence::NotReadable { .. }));
        let lookup = OperatorPresence::judge(
            OperatorFamily::Flux,
            CrdSeen::Unreadable {
                reason: "no".into(),
            },
        );
        assert_eq!(
            lookup,
            OperatorPresence::NotReadable {
                reason: "no".into()
            }
        );
    }

    #[test]
    fn a_crd_with_no_known_version_is_unsupported_and_lists_both_sides() {
        // derived: wave-10.md "Done when": UnsupportedVersion { served, known } (CRD present, no
        // version this app parses). Argo CD's Application is v1alpha1 only here.
        assert_eq!(
            OperatorPresence::judge(
                OperatorFamily::ArgoCd,
                present(&["v2beta1", "v2alpha3"], Access::Listable)
            ),
            OperatorPresence::UnsupportedVersion {
                served: vec!["v2alpha3".into(), "v2beta1".into()],
                known: vec!["v1alpha1".into()],
            }
        );
    }

    #[test]
    fn installed_keeps_every_served_version_sorted_once() {
        // derived: wave-10.md: Installed { served_versions }; one known version among several
        // served is enough to parse.
        assert_eq!(
            OperatorPresence::judge(
                OperatorFamily::Flux,
                present(&["v1", "v1beta2", "v1"], Access::Listable)
            ),
            OperatorPresence::Installed {
                served_versions: vec!["v1".into(), "v1beta2".into()]
            }
        );
    }
}
