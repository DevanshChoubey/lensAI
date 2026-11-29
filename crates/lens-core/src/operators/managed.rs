//! "Managed by": which delivery tool owns an object, from its labels and annotations alone
//! (wave-10.md "Done when"). A pure function, so every backend and screen agrees (rule C5).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The annotation Argo CD stamps for annotation tracking. Its value is
/// `<application>:<group>/<kind>:<namespace>/<name>` (argo-cd.readthedocs.io/en/stable/
/// user-guide/resource_tracking/, read 2026-11-30).
const ARGO_TRACKING_ID: &str = "argocd.argoproj.io/tracking-id";
/// Argo CD's default instance label (`application.instanceLabelKey` default).
pub(super) const ARGO_DEFAULT_INSTANCE_LABEL: &str = "app.kubernetes.io/instance";
const FLUX_KUSTOMIZE_NAME: &str = "kustomize.toolkit.fluxcd.io/name";
const FLUX_HELM_NAME: &str = "helm.toolkit.fluxcd.io/name";
const HELM_RELEASE_NAME: &str = "meta.helm.sh/release-name";

/// How Argo CD tracks resources (`application.resourceTrackingMethod`). Whether the instance
/// label means ownership depends on it, so the caller passes what it read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArgoTracking {
    /// `annotation` (Argo CD's default): only the tracking-id annotation means ownership.
    Annotation,
    /// `annotation+label`: the label is informational only, so it never means ownership.
    AnnotationAndLabel,
    /// `label`: the instance label means ownership.
    Label {
        /// The label key (`application.instanceLabelKey`; default `app.kubernetes.io/instance`).
        instance_label_key: String,
    },
}

impl ArgoTracking {
    /// Label tracking with Argo CD's default instance label.
    pub fn label_default() -> Self {
        Self::Label {
            instance_label_key: ARGO_DEFAULT_INSTANCE_LABEL.to_owned(),
        }
    }
}

/// The kind of Flux object that applies a managed object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FluxKind {
    /// A Flux `Kustomization`.
    Kustomization,
    /// A Flux `HelmRelease`.
    HelmRelease,
}

/// Who manages an object. `None` means no delivery-tool mark was found in the labels and
/// annotations given, nothing more.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ManagedBy {
    /// An Argo CD Application.
    ArgoCd {
        /// The Application's name.
        app: String,
    },
    /// A Flux object.
    Flux {
        /// Its kind.
        kind: FluxKind,
        /// Its name.
        name: String,
    },
    /// A Helm release.
    Helm {
        /// The release's name.
        release: String,
    },
    /// No mark found.
    None,
}

fn non_empty<'a>(map: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    map.get(key).map(String::as_str).filter(|v| !v.is_empty())
}

/// The Application name from a tracking-id value, or `None` when the value does not have the
/// documented shape (`app:group/Kind:namespace/name`) and so says nothing.
fn app_of_tracking_id(value: &str) -> Option<&str> {
    let (app, rest) = value.split_once(':')?;
    // The rest is `<group>/<kind>:<namespace>/<name>`: it must hold one more colon.
    (!app.is_empty() && rest.contains(':')).then_some(app)
}

/// Who manages the object with these `labels` and `annotations`. Rules, in order; the first that
/// matches wins:
///
/// 1. Argo CD: the `argocd.argoproj.io/tracking-id` annotation names the Application. Failing
///    that, the instance label, only when `argo_tracking` is [`ArgoTracking::Label`]. With
///    `None` (the tracking method is not known) the label is not used (rule A1).
/// 2. Flux: label `kustomize.toolkit.fluxcd.io/name` (a Kustomization), then
///    `helm.toolkit.fluxcd.io/name` (a `HelmRelease`).
/// 3. Helm: annotation `meta.helm.sh/release-name`.
///
/// An object with marks of two tools is reported as the first match: the order above is the
/// plan's own order, not a claim that the other mark is wrong.
pub fn managed_by(
    labels: &BTreeMap<String, String>,
    annotations: &BTreeMap<String, String>,
    argo_tracking: Option<&ArgoTracking>,
) -> ManagedBy {
    if let Some(app) = non_empty(annotations, ARGO_TRACKING_ID).and_then(app_of_tracking_id) {
        return ManagedBy::ArgoCd {
            app: app.to_owned(),
        };
    }
    if let Some(ArgoTracking::Label { instance_label_key }) = argo_tracking
        && let Some(app) = non_empty(labels, instance_label_key)
    {
        return ManagedBy::ArgoCd {
            app: app.to_owned(),
        };
    }
    if let Some(name) = non_empty(labels, FLUX_KUSTOMIZE_NAME) {
        return ManagedBy::Flux {
            kind: FluxKind::Kustomization,
            name: name.to_owned(),
        };
    }
    if let Some(name) = non_empty(labels, FLUX_HELM_NAME) {
        return ManagedBy::Flux {
            kind: FluxKind::HelmRelease,
            name: name.to_owned(),
        };
    }
    if let Some(release) = non_empty(annotations, HELM_RELEASE_NAME) {
        return ManagedBy::Helm {
            release: release.to_owned(),
        };
    }
    ManagedBy::None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    // provenance: derived from docs/plans/wave-10.md "Done when" ("Managed by"): Argo CD tracking
    // annotation, else the instance label only when the tracking method says label; Flux
    // `kustomize.toolkit.fluxcd.io/name` and `helm.toolkit.fluxcd.io/name` labels; Helm. The
    // tracking-id format is from argo-cd.readthedocs.io/en/stable/user-guide/resource_tracking/
    // (read 2026-11-30): `my-app:apps/Deployment:default/my-deployment`. The Helm mark
    // `meta.helm.sh/release-name` is the annotation Helm 3 writes on objects it manages; the plan
    // says only "Helm (existing)", so this choice is recorded in wave-10.md "As built: step 0".

    #[test]
    fn tracking_annotation_names_the_application() {
        let got = managed_by(
            &map(&[]),
            &map(&[(
                "argocd.argoproj.io/tracking-id",
                "checkout:apps/Deployment:shop/checkout-api",
            )]),
            Some(&ArgoTracking::Annotation),
        );
        assert_eq!(
            got,
            ManagedBy::ArgoCd {
                app: "checkout".into()
            }
        );
        // The annotation wins whatever the method says, and without a method.
        let got = managed_by(
            &map(&[]),
            &map(&[("argocd.argoproj.io/tracking-id", "a:apps/Deployment:n/x")]),
            None,
        );
        assert_eq!(got, ManagedBy::ArgoCd { app: "a".into() });
    }

    #[test]
    fn a_malformed_tracking_id_claims_nothing() {
        for bad in [
            "",
            "checkout",
            ":apps/Deployment:n/x",
            "checkout:only-one-colon",
        ] {
            assert_eq!(
                managed_by(
                    &map(&[]),
                    &map(&[("argocd.argoproj.io/tracking-id", bad)]),
                    None
                ),
                ManagedBy::None,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn the_instance_label_counts_only_under_label_tracking() {
        let labels = map(&[("app.kubernetes.io/instance", "checkout")]);
        let none = map(&[]);
        assert_eq!(
            managed_by(&labels, &none, Some(&ArgoTracking::label_default())),
            ManagedBy::ArgoCd {
                app: "checkout".into()
            }
        );
        for method in [
            Some(ArgoTracking::Annotation),
            Some(ArgoTracking::AnnotationAndLabel),
            None,
        ] {
            assert_eq!(managed_by(&labels, &none, method.as_ref()), ManagedBy::None);
        }
        // A custom label key is the one that counts.
        let custom = ArgoTracking::Label {
            instance_label_key: "example.com/app".into(),
        };
        assert_eq!(managed_by(&labels, &none, Some(&custom)), ManagedBy::None);
        assert_eq!(
            managed_by(&map(&[("example.com/app", "web")]), &none, Some(&custom)),
            ManagedBy::ArgoCd { app: "web".into() }
        );
    }

    #[test]
    fn flux_labels_name_the_kustomization_or_helm_release() {
        let none = map(&[]);
        assert_eq!(
            managed_by(
                &map(&[("kustomize.toolkit.fluxcd.io/name", "apps")]),
                &none,
                None
            ),
            ManagedBy::Flux {
                kind: FluxKind::Kustomization,
                name: "apps".into()
            }
        );
        assert_eq!(
            managed_by(
                &map(&[("helm.toolkit.fluxcd.io/name", "ingress")]),
                &none,
                None
            ),
            ManagedBy::Flux {
                kind: FluxKind::HelmRelease,
                name: "ingress".into()
            }
        );
        // An empty name says nothing.
        assert_eq!(
            managed_by(&map(&[("helm.toolkit.fluxcd.io/name", "")]), &none, None),
            ManagedBy::None
        );
    }

    #[test]
    fn helm_comes_from_the_release_name_annotation() {
        assert_eq!(
            managed_by(
                &map(&[("app.kubernetes.io/managed-by", "Helm")]),
                &map(&[("meta.helm.sh/release-name", "cache")]),
                None
            ),
            ManagedBy::Helm {
                release: "cache".into()
            }
        );
        // The label alone does not name a release, so it claims nothing.
        assert_eq!(
            managed_by(
                &map(&[("app.kubernetes.io/managed-by", "Helm")]),
                &map(&[]),
                None
            ),
            ManagedBy::None
        );
    }

    #[test]
    fn order_is_argo_then_flux_then_helm() {
        // derived: the order the plan lists the tools in (wave-10.md "Done when"); Flux's
        // helm-controller also writes Helm's annotation, so Flux must beat Helm.
        let labels = map(&[("helm.toolkit.fluxcd.io/name", "ingress")]);
        let ann = map(&[("meta.helm.sh/release-name", "ingress")]);
        assert_eq!(
            managed_by(&labels, &ann, None),
            ManagedBy::Flux {
                kind: FluxKind::HelmRelease,
                name: "ingress".into()
            }
        );
        let both = map(&[("kustomize.toolkit.fluxcd.io/name", "apps")]);
        let argo = map(&[("argocd.argoproj.io/tracking-id", "a:g/K:n/x")]);
        assert_eq!(
            managed_by(&both, &argo, None),
            ManagedBy::ArgoCd { app: "a".into() }
        );
        assert_eq!(managed_by(&map(&[]), &map(&[]), None), ManagedBy::None);
    }
}
