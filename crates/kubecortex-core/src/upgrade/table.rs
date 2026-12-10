//! The removed-API table (Wave 39, feature 7). Every row is one entry of the Kubernetes
//! "Deprecated API Migration Guide", "Removed APIs by release", read as raw HTML on 2026-12-09
//! (UTC): <https://kubernetes.io/docs/reference/using-api/deprecation-guide/>. The page has a
//! section for v1.16, v1.22, v1.25, v1.26, v1.27, v1.29 and v1.32 and none after v1.32. It does
//! not say that nothing was removed later, so releases after [`GUIDE_COVERS_THROUGH`] are
//! unknown, never "no removals".

/// The newest release the guide has a section for.
pub const GUIDE_COVERS_THROUGH: u32 = 32;

/// Where the table comes from, and when it was read.
pub const GUIDE_SOURCE: &str =
    "https://kubernetes.io/docs/reference/using-api/deprecation-guide/ (read 2026-12-09)";

/// One API version of one kind that a release stopped serving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removal {
    /// `apiVersion` as written in a manifest, for example `batch/v1beta1`.
    pub group_version: &'static str,
    /// The kind.
    pub kind: &'static str,
    /// The minor release (of Kubernetes 1) that stopped serving it.
    pub removed_in: u32,
    /// What the guide says to migrate to.
    pub replacement: &'static str,
}

const fn r(
    group_version: &'static str,
    kind: &'static str,
    removed_in: u32,
    replacement: &'static str,
) -> Removal {
    Removal {
        group_version,
        kind,
        removed_in,
        replacement,
    }
}

/// Every removal the guide lists, one row per API version and kind.
pub const REMOVALS: &[Removal] = &[
    // v1.16
    r(
        "extensions/v1beta1",
        "NetworkPolicy",
        16,
        "networking.k8s.io/v1",
    ),
    r("extensions/v1beta1", "DaemonSet", 16, "apps/v1"),
    r("apps/v1beta2", "DaemonSet", 16, "apps/v1"),
    r("extensions/v1beta1", "Deployment", 16, "apps/v1"),
    r("apps/v1beta1", "Deployment", 16, "apps/v1"),
    r("apps/v1beta2", "Deployment", 16, "apps/v1"),
    r("apps/v1beta1", "StatefulSet", 16, "apps/v1"),
    r("apps/v1beta2", "StatefulSet", 16, "apps/v1"),
    r("extensions/v1beta1", "ReplicaSet", 16, "apps/v1"),
    r("apps/v1beta1", "ReplicaSet", 16, "apps/v1"),
    r("apps/v1beta2", "ReplicaSet", 16, "apps/v1"),
    r(
        "extensions/v1beta1",
        "PodSecurityPolicy",
        16,
        "policy/v1beta1",
    ),
    // v1.22
    r(
        "admissionregistration.k8s.io/v1beta1",
        "MutatingWebhookConfiguration",
        22,
        "admissionregistration.k8s.io/v1",
    ),
    r(
        "admissionregistration.k8s.io/v1beta1",
        "ValidatingWebhookConfiguration",
        22,
        "admissionregistration.k8s.io/v1",
    ),
    r(
        "apiextensions.k8s.io/v1beta1",
        "CustomResourceDefinition",
        22,
        "apiextensions.k8s.io/v1",
    ),
    r(
        "apiregistration.k8s.io/v1beta1",
        "APIService",
        22,
        "apiregistration.k8s.io/v1",
    ),
    r(
        "authentication.k8s.io/v1beta1",
        "TokenReview",
        22,
        "authentication.k8s.io/v1",
    ),
    r(
        "authorization.k8s.io/v1beta1",
        "LocalSubjectAccessReview",
        22,
        "authorization.k8s.io/v1",
    ),
    r(
        "authorization.k8s.io/v1beta1",
        "SelfSubjectAccessReview",
        22,
        "authorization.k8s.io/v1",
    ),
    r(
        "authorization.k8s.io/v1beta1",
        "SubjectAccessReview",
        22,
        "authorization.k8s.io/v1",
    ),
    r(
        "authorization.k8s.io/v1beta1",
        "SelfSubjectRulesReview",
        22,
        "authorization.k8s.io/v1",
    ),
    r(
        "certificates.k8s.io/v1beta1",
        "CertificateSigningRequest",
        22,
        "certificates.k8s.io/v1",
    ),
    r(
        "coordination.k8s.io/v1beta1",
        "Lease",
        22,
        "coordination.k8s.io/v1",
    ),
    r("extensions/v1beta1", "Ingress", 22, "networking.k8s.io/v1"),
    r(
        "networking.k8s.io/v1beta1",
        "Ingress",
        22,
        "networking.k8s.io/v1",
    ),
    r(
        "networking.k8s.io/v1beta1",
        "IngressClass",
        22,
        "networking.k8s.io/v1",
    ),
    r(
        "rbac.authorization.k8s.io/v1beta1",
        "ClusterRole",
        22,
        "rbac.authorization.k8s.io/v1",
    ),
    r(
        "rbac.authorization.k8s.io/v1beta1",
        "ClusterRoleBinding",
        22,
        "rbac.authorization.k8s.io/v1",
    ),
    r(
        "rbac.authorization.k8s.io/v1beta1",
        "Role",
        22,
        "rbac.authorization.k8s.io/v1",
    ),
    r(
        "rbac.authorization.k8s.io/v1beta1",
        "RoleBinding",
        22,
        "rbac.authorization.k8s.io/v1",
    ),
    r(
        "scheduling.k8s.io/v1beta1",
        "PriorityClass",
        22,
        "scheduling.k8s.io/v1",
    ),
    r(
        "storage.k8s.io/v1beta1",
        "CSIDriver",
        22,
        "storage.k8s.io/v1",
    ),
    r("storage.k8s.io/v1beta1", "CSINode", 22, "storage.k8s.io/v1"),
    r(
        "storage.k8s.io/v1beta1",
        "StorageClass",
        22,
        "storage.k8s.io/v1",
    ),
    r(
        "storage.k8s.io/v1beta1",
        "VolumeAttachment",
        22,
        "storage.k8s.io/v1",
    ),
    // v1.25
    r("batch/v1beta1", "CronJob", 25, "batch/v1"),
    r(
        "discovery.k8s.io/v1beta1",
        "EndpointSlice",
        25,
        "discovery.k8s.io/v1",
    ),
    r("events.k8s.io/v1beta1", "Event", 25, "events.k8s.io/v1"),
    r(
        "autoscaling/v2beta1",
        "HorizontalPodAutoscaler",
        25,
        "autoscaling/v2",
    ),
    r("policy/v1beta1", "PodDisruptionBudget", 25, "policy/v1"),
    r(
        "policy/v1beta1",
        "PodSecurityPolicy",
        25,
        "Pod Security Admission or a third-party admission webhook",
    ),
    r("node.k8s.io/v1beta1", "RuntimeClass", 25, "node.k8s.io/v1"),
    // v1.26
    r(
        "flowcontrol.apiserver.k8s.io/v1beta1",
        "FlowSchema",
        26,
        "flowcontrol.apiserver.k8s.io/v1beta2",
    ),
    r(
        "flowcontrol.apiserver.k8s.io/v1beta1",
        "PriorityLevelConfiguration",
        26,
        "flowcontrol.apiserver.k8s.io/v1beta2",
    ),
    r(
        "autoscaling/v2beta2",
        "HorizontalPodAutoscaler",
        26,
        "autoscaling/v2",
    ),
    // v1.27
    r(
        "storage.k8s.io/v1beta1",
        "CSIStorageCapacity",
        27,
        "storage.k8s.io/v1",
    ),
    // v1.29
    r(
        "flowcontrol.apiserver.k8s.io/v1beta2",
        "FlowSchema",
        29,
        "flowcontrol.apiserver.k8s.io/v1",
    ),
    r(
        "flowcontrol.apiserver.k8s.io/v1beta2",
        "PriorityLevelConfiguration",
        29,
        "flowcontrol.apiserver.k8s.io/v1",
    ),
    // v1.32
    r(
        "flowcontrol.apiserver.k8s.io/v1beta3",
        "FlowSchema",
        32,
        "flowcontrol.apiserver.k8s.io/v1",
    ),
    r(
        "flowcontrol.apiserver.k8s.io/v1beta3",
        "PriorityLevelConfiguration",
        32,
        "flowcontrol.apiserver.k8s.io/v1",
    ),
];
