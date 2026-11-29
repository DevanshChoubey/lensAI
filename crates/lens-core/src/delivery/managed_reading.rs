//! "Managed by" for one object, with the evidence and the honest gaps (wave-10.md "Done when"):
//! built from the object's labels and annotations and what the app could read of Argo CD's
//! tracking method, so a screen can say who manages it, why, and what it could not check.

use crate::operators::{ArgoTracking, FluxKind, ManagedBy, managed_by};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The labels and annotations of one object: all `managed_by` reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectMarks {
    /// `metadata.labels`.
    pub labels: BTreeMap<String, String>,
    /// `metadata.annotations`.
    pub annotations: BTreeMap<String, String>,
}

/// What the app knows about Argo CD's tracking method on the context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackingKnowledge {
    /// Read from the Argo CD configuration.
    Known(ArgoTracking),
    /// Not read, and why (no Argo CD configuration found, not readable, key not set).
    Unknown {
        /// Why, in words for the user.
        reason: String,
    },
}

/// The mark that made the object "managed".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ManagedByEvidence {
    /// The `argocd.argoproj.io/tracking-id` annotation.
    TrackingAnnotation,
    /// Argo CD's instance label, and the tracking method says label.
    InstanceLabel,
    /// A Flux name label.
    FluxLabel,
    /// Helm's `meta.helm.sh/release-name` annotation.
    HelmAnnotation,
    /// No mark found.
    NoMark,
}

/// Who manages an object, how it was told, and what could not be checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedByReading {
    /// The manager, or `None` when no mark was found.
    pub managed_by: ManagedBy,
    /// Which mark said so.
    pub evidence: ManagedByEvidence,
    /// Set when the object carries Argo CD's default instance label but the tracking method was
    /// not read, so the label was not taken as ownership. Says why, so a screen can show that
    /// "no manager found" is not "not managed" (rule A1).
    pub unchecked: Option<String>,
    /// What to tell the user before they edit, scale or delete the object; `None` when nothing
    /// manages it.
    pub revert_warning: Option<String>,
}

const DEFAULT_INSTANCE_LABEL: &str = "app.kubernetes.io/instance";

impl ManagedByReading {
    /// Reads who manages an object with these `marks`.
    pub fn read(marks: &ObjectMarks, tracking: &TrackingKnowledge) -> Self {
        let known = match tracking {
            TrackingKnowledge::Known(method) => Some(method),
            TrackingKnowledge::Unknown { .. } => None,
        };
        let managed = managed_by(&marks.labels, &marks.annotations, known);
        let evidence = Self::evidence_of(marks, &managed);
        let unchecked = match (&managed, tracking) {
            (ManagedBy::None, TrackingKnowledge::Unknown { reason })
                if marks.labels.contains_key(DEFAULT_INSTANCE_LABEL) =>
            {
                Some(format!(
                    "The object has the label {DEFAULT_INSTANCE_LABEL}, which Argo CD uses under \
                     label tracking, but the tracking method could not be read ({reason}), so it \
                     is not taken as ownership."
                ))
            }
            _ => None,
        };
        Self {
            revert_warning: Self::warning_for(&managed),
            managed_by: managed,
            evidence,
            unchecked,
        }
    }

    fn evidence_of(marks: &ObjectMarks, managed: &ManagedBy) -> ManagedByEvidence {
        match managed {
            ManagedBy::ArgoCd { .. } => {
                // With no labels and no method only the annotation can match.
                match managed_by(&BTreeMap::new(), &marks.annotations, None) {
                    ManagedBy::ArgoCd { .. } => ManagedByEvidence::TrackingAnnotation,
                    ManagedBy::Flux { .. } | ManagedBy::Helm { .. } | ManagedBy::None => {
                        ManagedByEvidence::InstanceLabel
                    }
                }
            }
            ManagedBy::Flux { .. } => ManagedByEvidence::FluxLabel,
            ManagedBy::Helm { .. } => ManagedByEvidence::HelmAnnotation,
            ManagedBy::None => ManagedByEvidence::NoMark,
        }
    }

    /// The warning before a change to an object `managed` manages.
    pub fn warning_for(managed: &ManagedBy) -> Option<String> {
        match managed {
            ManagedBy::ArgoCd { app } => Some(format!(
                "Managed by Argo CD application {app}. A change made here is not written to Git, \
                 Argo CD will report the object as out of sync, and it may revert the change."
            )),
            ManagedBy::Flux { kind, name } => {
                let kind = match kind {
                    FluxKind::Kustomization => "Kustomization",
                    FluxKind::HelmRelease => "HelmRelease",
                };
                Some(format!(
                    "Managed by Flux {kind} {name}. A change made here is not written to Git, and \
                     the next reconcile may revert it."
                ))
            }
            ManagedBy::Helm { release } => Some(format!(
                "Installed by Helm release {release}. The next upgrade of the release may \
                 replace a change made here."
            )),
            ManagedBy::None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(labels: &[(&str, &str)], annotations: &[(&str, &str)]) -> ObjectMarks {
        let to_map = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        ObjectMarks {
            labels: to_map(labels),
            annotations: to_map(annotations),
        }
    }

    // provenance: derived from wave-10.md "Done when" ("Managed by ... Edits, scaling and deletes
    // of a managed object warn that the delivery tool will revert them") and the mock's chip text
    // (design/mock/index.html MANAGED: "tracking label on the object"). The wording is ours.

    #[test]
    fn annotation_evidence_beats_label_evidence() {
        let m = marks(
            &[("app.kubernetes.io/instance", "other")],
            &[("argocd.argoproj.io/tracking-id", "pay:apps/Deployment:p/x")],
        );
        let got =
            ManagedByReading::read(&m, &TrackingKnowledge::Known(ArgoTracking::label_default()));
        assert_eq!(got.managed_by, ManagedBy::ArgoCd { app: "pay".into() });
        assert_eq!(got.evidence, ManagedByEvidence::TrackingAnnotation);
        assert!(
            got.revert_warning
                .is_some_and(|w| w.contains("Argo CD application pay"))
        );
    }

    #[test]
    fn the_instance_label_needs_the_label_tracking_method() {
        let m = marks(&[("app.kubernetes.io/instance", "cart")], &[]);
        let known =
            ManagedByReading::read(&m, &TrackingKnowledge::Known(ArgoTracking::label_default()));
        assert_eq!(known.managed_by, ManagedBy::ArgoCd { app: "cart".into() });
        assert_eq!(known.evidence, ManagedByEvidence::InstanceLabel);
        let annotation =
            ManagedByReading::read(&m, &TrackingKnowledge::Known(ArgoTracking::Annotation));
        assert_eq!(annotation.managed_by, ManagedBy::None);
        assert_eq!(
            annotation.unchecked, None,
            "the method is known: nothing was left unchecked"
        );
    }

    #[test]
    fn an_unreadable_tracking_method_is_reported_not_guessed() {
        let m = marks(&[("app.kubernetes.io/instance", "cart")], &[]);
        let got = ManagedByReading::read(
            &m,
            &TrackingKnowledge::Unknown {
                reason: "argocd-cm was not found".into(),
            },
        );
        assert_eq!(got.managed_by, ManagedBy::None);
        assert_eq!(got.evidence, ManagedByEvidence::NoMark);
        assert!(
            got.unchecked
                .is_some_and(|u| u.contains("argocd-cm was not found"))
        );
        assert_eq!(got.revert_warning, None);
        // No instance label and no mark: nothing was left unchecked.
        let plain = ManagedByReading::read(
            &marks(&[], &[]),
            &TrackingKnowledge::Unknown { reason: "x".into() },
        );
        assert_eq!(plain.unchecked, None);
    }

    #[test]
    fn flux_and_helm_marks_carry_their_own_evidence_and_warning() {
        let flux = ManagedByReading::read(
            &marks(&[("kustomize.toolkit.fluxcd.io/name", "checkout")], &[]),
            &TrackingKnowledge::Unknown { reason: "x".into() },
        );
        assert_eq!(
            flux.managed_by,
            ManagedBy::Flux {
                kind: FluxKind::Kustomization,
                name: "checkout".into()
            }
        );
        assert_eq!(flux.evidence, ManagedByEvidence::FluxLabel);
        assert!(
            flux.revert_warning
                .is_some_and(|w| w.contains("Flux Kustomization checkout"))
        );
        let helm = ManagedByReading::read(
            &marks(&[], &[("meta.helm.sh/release-name", "metrics")]),
            &TrackingKnowledge::Unknown { reason: "x".into() },
        );
        assert_eq!(helm.evidence, ManagedByEvidence::HelmAnnotation);
        assert!(
            helm.revert_warning
                .is_some_and(|w| w.contains("Helm release metrics"))
        );
    }
}
