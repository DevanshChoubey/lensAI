//! Admission view types (Wave 13, task 13a): webhook configurations, `ValidatingAdmissionPolicy`
//! with its bindings and `MutatingAdmissionPolicy` where served. Shapes follow the Kubernetes
//! `admissionregistration.k8s.io` API reference (read 2026-11-30). CEL expressions are text: the
//! app never evaluates them. Built in `kubecortex-api` (rule C5).

use crate::known::{KindServed, Known, closed_enum, pick_version};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// The API group of every admission kind.
pub const ADMISSION_GROUP: &str = "admissionregistration.k8s.io";

/// A kind of the admission API this app shows. All are cluster-scoped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AdmissionKind {
    /// `ValidatingWebhookConfiguration`.
    ValidatingWebhook,
    /// `MutatingWebhookConfiguration`.
    MutatingWebhook,
    /// `ValidatingAdmissionPolicy`.
    ValidatingPolicy,
    /// `ValidatingAdmissionPolicyBinding`.
    ValidatingPolicyBinding,
    /// `MutatingAdmissionPolicy` (alpha or beta; absent on Kubernetes 1.30).
    MutatingPolicy,
    /// `MutatingAdmissionPolicyBinding`.
    MutatingPolicyBinding,
}

impl AdmissionKind {
    /// Every kind, in screen order.
    pub const ALL: [Self; 6] = [
        Self::ValidatingWebhook,
        Self::MutatingWebhook,
        Self::ValidatingPolicy,
        Self::ValidatingPolicyBinding,
        Self::MutatingPolicy,
        Self::MutatingPolicyBinding,
    ];

    /// The `kind` field.
    pub const fn kind_name(self) -> &'static str {
        match self {
            Self::ValidatingWebhook => "ValidatingWebhookConfiguration",
            Self::MutatingWebhook => "MutatingWebhookConfiguration",
            Self::ValidatingPolicy => "ValidatingAdmissionPolicy",
            Self::ValidatingPolicyBinding => "ValidatingAdmissionPolicyBinding",
            Self::MutatingPolicy => "MutatingAdmissionPolicy",
            Self::MutatingPolicyBinding => "MutatingAdmissionPolicyBinding",
        }
    }

    /// The plural resource name.
    pub const fn plural(self) -> &'static str {
        match self {
            Self::ValidatingWebhook => "validatingwebhookconfigurations",
            Self::MutatingWebhook => "mutatingwebhookconfigurations",
            Self::ValidatingPolicy => "validatingadmissionpolicies",
            Self::ValidatingPolicyBinding => "validatingadmissionpolicybindings",
            Self::MutatingPolicy => "mutatingadmissionpolicies",
            Self::MutatingPolicyBinding => "mutatingadmissionpolicybindings",
        }
    }

    /// The versions this app parses, in preference order. Webhook configurations are `v1`
    /// (`v1beta1` was removed in 1.22); the validating policy is `v1` from 1.30, `v1beta1`
    /// before; the mutating policy is `v1beta1` or `v1alpha1`, `v1` where a newer server
    /// serves it.
    pub const fn known_versions(self) -> &'static [&'static str] {
        match self {
            Self::ValidatingWebhook | Self::MutatingWebhook => &["v1"],
            Self::ValidatingPolicy | Self::ValidatingPolicyBinding => &["v1", "v1beta1"],
            Self::MutatingPolicy | Self::MutatingPolicyBinding => &["v1", "v1beta1", "v1alpha1"],
        }
    }

    /// Resolves discovery's served versions of this kind.
    pub fn served(self, served_versions: &[String]) -> KindServed {
        pick_version(
            ADMISSION_GROUP,
            self.kind_name(),
            self.known_versions(),
            served_versions,
        )
    }
}

/// One admission kind and whether the cluster serves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionKindState {
    /// The kind.
    pub kind: AdmissionKind,
    /// Served, not installed, or at no version this app parses.
    pub served: KindServed,
}

closed_enum! {
    /// What happens when a webhook or policy cannot be evaluated (`failurePolicy`).
    FailurePolicy {
        /// The request is rejected (the v1 default).
        Fail = "Fail",
        /// The error is ignored and the request admitted.
        Ignore = "Ignore",
    }
}

closed_enum! {
    /// Whether a webhook has side effects (`sideEffects`; `v1` allows only these two).
    SideEffects {
        /// No side effects.
        None = "None",
        /// No side effects on a dry run.
        NoneOnDryRun = "NoneOnDryRun",
    }
}

closed_enum! {
    /// How `rules` match equivalent resources (`matchPolicy`).
    MatchPolicy {
        /// Only the exact version and group.
        Exact = "Exact",
        /// Equivalent versions too (the v1 default).
        Equivalent = "Equivalent",
    }
}

closed_enum! {
    /// Whether a mutating webhook may be called again (`reinvocationPolicy`).
    ReinvocationPolicy {
        /// Called at most once (the default).
        Never = "Never",
        /// Called again if other mutations changed the object.
        IfNeeded = "IfNeeded",
    }
}

closed_enum! {
    /// An operation a rule matches.
    Operation {
        /// `CREATE`.
        Create = "CREATE",
        /// `UPDATE`.
        Update = "UPDATE",
        /// `DELETE`.
        Delete = "DELETE",
        /// `CONNECT`.
        Connect = "CONNECT",
        /// `*`.
        All = "*",
    }
}

closed_enum! {
    /// The scope a rule matches (`scope`).
    RuleScope {
        /// Cluster-scoped resources only.
        Cluster = "Cluster",
        /// Namespaced resources only.
        Namespaced = "Namespaced",
        /// Both (`*`, the default).
        All = "*",
    }
}

closed_enum! {
    /// A label selector requirement's operator.
    SelectorOp {
        /// `In`.
        In = "In",
        /// `NotIn`.
        NotIn = "NotIn",
        /// `Exists`.
        Exists = "Exists",
        /// `DoesNotExist`.
        DoesNotExist = "DoesNotExist",
    }
}

closed_enum! {
    /// What a binding does with a failed validation (`validationActions`).
    ValidationAction {
        /// Reject the request.
        Deny = "Deny",
        /// Return a warning.
        Warn = "Warn",
        /// Record an audit annotation.
        Audit = "Audit",
    }
}

closed_enum! {
    /// What a binding does when its parameter is not found (`parameterNotFoundAction`).
    ParamNotFound {
        /// Treat as no parameter.
        Allow = "Allow",
        /// Reject.
        Deny = "Deny",
    }
}

closed_enum! {
    /// How a mutation is expressed (`patchType`).
    PatchType {
        /// A CEL apply configuration.
        ApplyConfiguration = "ApplyConfiguration",
        /// A CEL JSON patch.
        JsonPatch = "JSONPatch",
    }
}

/// One selector requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectorRequirement {
    /// The label key.
    pub key: String,
    /// The operator.
    pub op: Known<SelectorOp>,
    /// The values.
    pub values: Vec<String>,
}

/// A label selector. Empty (no labels, no requirements) matches everything.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SelectorView {
    /// `matchLabels`.
    pub match_labels: BTreeMap<String, String>,
    /// `matchExpressions`.
    pub match_expressions: Vec<SelectorRequirement>,
}

impl SelectorView {
    /// Whether it selects every object.
    pub fn matches_all(&self) -> bool {
        self.match_labels.is_empty() && self.match_expressions.is_empty()
    }
}

/// One rule: what a webhook or policy applies to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionRule {
    /// The operations.
    pub operations: Vec<Known<Operation>>,
    /// The API groups (`""` core, `*` all).
    pub api_groups: Vec<String>,
    /// The API versions.
    pub api_versions: Vec<String>,
    /// The resources, for example `pods`, `deployments/scale`.
    pub resources: Vec<String>,
    /// The scope.
    pub scope: Known<RuleScope>,
}

/// A named CEL expression (a match condition or a variable).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedExpression {
    /// The name.
    pub name: String,
    /// The CEL expression, as text.
    pub expression: String,
}

/// Where a webhook is called.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientTarget {
    /// A Service in the cluster.
    Service {
        /// Its namespace.
        namespace: String,
        /// Its name.
        name: String,
        /// The URL path, when set.
        path: Option<String>,
        /// The port (default 443).
        port: i64,
    },
    /// A URL.
    Url(String),
    /// `clientConfig` names neither.
    Neither,
}

/// One webhook of a configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookView {
    /// The webhook's name.
    pub name: String,
    /// Where it is called.
    pub target: ClientTarget,
    /// Whether `clientConfig.caBundle` is set.
    pub has_ca_bundle: bool,
    /// The rules.
    pub rules: Vec<AdmissionRule>,
    /// `failurePolicy` (default `Fail`).
    pub failure_policy: Known<FailurePolicy>,
    /// `sideEffects`; `None` when absent.
    pub side_effects: Option<Known<SideEffects>>,
    /// `matchPolicy` (default `Equivalent`).
    pub match_policy: Known<MatchPolicy>,
    /// `reinvocationPolicy` (mutating only; default `Never`).
    pub reinvocation: Option<Known<ReinvocationPolicy>>,
    /// `namespaceSelector`.
    pub namespace_selector: SelectorView,
    /// `objectSelector`.
    pub object_selector: SelectorView,
    /// `timeoutSeconds` (default 10).
    pub timeout_seconds: i64,
    /// `admissionReviewVersions`.
    pub review_versions: Vec<String>,
    /// `matchConditions`, as text.
    pub match_conditions: Vec<NamedExpression>,
}

/// One validation of a policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationView {
    /// The CEL expression, as text.
    pub expression: String,
    /// `message`.
    pub message: Option<String>,
    /// `messageExpression`, as text.
    pub message_expression: Option<String>,
    /// `reason`, as written.
    pub reason: Option<String>,
}

/// One mutation of a `MutatingAdmissionPolicy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutationView {
    /// The patch type.
    pub patch_type: Known<PatchType>,
    /// The CEL expression, as text.
    pub expression: String,
}

/// `matchConstraints` of a policy or `matchResources` of a binding.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MatchView {
    /// `resourceRules`.
    pub resource_rules: Vec<AdmissionRule>,
    /// `excludeResourceRules`.
    pub exclude_rules: Vec<AdmissionRule>,
    /// `matchPolicy` when set.
    pub match_policy: Option<Known<MatchPolicy>>,
    /// `namespaceSelector`.
    pub namespace_selector: SelectorView,
    /// `objectSelector`.
    pub object_selector: SelectorView,
}

/// A policy's parameter kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParamKind {
    /// `apiVersion`.
    pub api_version: String,
    /// `kind`.
    pub kind: String,
}

/// A binding's parameter reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParamRefView {
    /// `name`, when set.
    pub name: Option<String>,
    /// `namespace`, when set.
    pub namespace: Option<String>,
    /// `selector`.
    pub selector: SelectorView,
    /// `parameterNotFoundAction`, when set.
    pub not_found: Option<Known<ParamNotFound>>,
}

/// The body of an admission detail, by kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdmissionBody {
    /// A webhook configuration (validating or mutating).
    Webhooks(Vec<WebhookView>),
    /// A `ValidatingAdmissionPolicy`.
    ValidatingPolicy {
        /// `paramKind`.
        param_kind: Option<ParamKind>,
        /// `matchConstraints`.
        constraints: MatchView,
        /// `failurePolicy` (default `Fail`).
        failure_policy: Known<FailurePolicy>,
        /// `validations`.
        validations: Vec<ValidationView>,
        /// `matchConditions`.
        match_conditions: Vec<NamedExpression>,
        /// `variables`.
        variables: Vec<NamedExpression>,
    },
    /// A `ValidatingAdmissionPolicyBinding`.
    ValidatingBinding {
        /// `policyName`.
        policy: String,
        /// `paramRef`.
        param_ref: Option<ParamRefView>,
        /// `matchResources`.
        match_resources: MatchView,
        /// `validationActions`.
        actions: Vec<Known<ValidationAction>>,
    },
    /// A `MutatingAdmissionPolicy`.
    MutatingPolicy {
        /// `paramKind`.
        param_kind: Option<ParamKind>,
        /// `matchConstraints`.
        constraints: MatchView,
        /// `failurePolicy` (default `Fail`).
        failure_policy: Known<FailurePolicy>,
        /// `reinvocationPolicy` (default `Never`).
        reinvocation: Known<ReinvocationPolicy>,
        /// `mutations`.
        mutations: Vec<MutationView>,
        /// `matchConditions`.
        match_conditions: Vec<NamedExpression>,
        /// `variables`.
        variables: Vec<NamedExpression>,
    },
    /// A `MutatingAdmissionPolicyBinding`.
    MutatingBinding {
        /// `policyName`.
        policy: String,
        /// `paramRef`.
        param_ref: Option<ParamRefView>,
        /// `matchResources`.
        match_resources: MatchView,
    },
}

/// The few facts a list row carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdmissionFacts {
    /// A webhook configuration.
    Webhooks {
        /// How many webhooks.
        webhooks: u32,
        /// How many of them have `failurePolicy: Fail` (they block requests when unreachable).
        fail_closed: u32,
    },
    /// A policy.
    Policy {
        /// Validations or mutations.
        expressions: u32,
        /// Whether it takes a parameter.
        parameterised: bool,
    },
    /// A binding.
    Binding {
        /// `policyName`.
        policy: String,
    },
}

/// One row of an admission list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionRow {
    /// The kind.
    pub kind: AdmissionKind,
    /// The name.
    pub name: String,
    /// `metadata.creationTimestamp`.
    pub created: Option<SystemTime>,
    /// The per-kind facts.
    pub facts: AdmissionFacts,
}

/// The detail of one admission object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionDetail {
    /// The row as it is now.
    pub row: AdmissionRow,
    /// The kind's body.
    pub body: AdmissionBody,
}

#[cfg(test)]
mod tests;
