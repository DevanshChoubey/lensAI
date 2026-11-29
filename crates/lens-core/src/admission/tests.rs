// Provenance: `derived` from the Kubernetes `admissionregistration.k8s.io` API reference
// fetched 2026-11-30 from kubernetes.io/docs/reference/kubernetes-api (read, in part):
// ValidatingWebhookConfiguration (failurePolicy Fail, matchPolicy Equivalent, timeoutSeconds 10,
// sideEffects None|NoneOnDryRun in v1, selectors, matchConditions), MutatingWebhookConfiguration
// (reinvocationPolicy Never|IfNeeded, default Never), ValidatingAdmissionPolicy (spec fields,
// failurePolicy Fail, Validation fields and reason values), ValidatingAdmissionPolicyBinding
// (policyName, validationActions Deny|Warn|Audit). NOT read: WebhookClientConfig (service port
// default 443), RuleWithOperations (operations, scope values and default), MatchResources
// sub-fields, ParamRef (and parameterNotFoundAction values), and MutatingAdmissionPolicy (its
// page returned 404). Tests relying on those say `pending:` inside.

use super::*;

#[test]
fn kind_identities_follow_the_reference() {
    // pending: the MutatingAdmissionPolicy and binding names and group version were not read from the reference (its page returned 404).
    // derived: group admissionregistration.k8s.io; resources validatingwebhookconfigurations,
    // mutatingwebhookconfigurations, validatingadmissionpolicies, validatingadmissionpolicybindings,
    // mutatingadmissionpolicies, mutatingadmissionpolicybindings.
    assert_eq!(ADMISSION_GROUP, "admissionregistration.k8s.io");
    assert_eq!(
        AdmissionKind::ValidatingWebhook.kind_name(),
        "ValidatingWebhookConfiguration"
    );
    assert_eq!(
        AdmissionKind::ValidatingPolicy.plural(),
        "validatingadmissionpolicies"
    );
    assert_eq!(
        AdmissionKind::MutatingPolicyBinding.plural(),
        "mutatingadmissionpolicybindings"
    );
}

#[test]
fn mutating_policy_absent_on_kind_1_30_is_not_installed_naming_it() {
    // derived: the plan says MutatingAdmissionPolicy is absent on kind 1.30 (discovery lists no
    // such resource), while ValidatingAdmissionPolicy is served at v1 (GA in 1.30).
    let absent = AdmissionKind::MutatingPolicy.served(&[]);
    assert_eq!(
        absent,
        KindServed::NotInstalled {
            group: "admissionregistration.k8s.io".to_owned(),
            kind: "MutatingAdmissionPolicy".to_owned(),
        }
    );
    assert_eq!(
        AdmissionKind::ValidatingPolicy
            .served(&["v1".to_owned(), "v1beta1".to_owned()])
            .version(),
        Some("v1")
    );
    // Before 1.30 only v1beta1 exists.
    assert_eq!(
        AdmissionKind::ValidatingPolicy
            .served(&["v1beta1".to_owned()])
            .version(),
        Some("v1beta1")
    );
    assert_eq!(
        AdmissionKind::MutatingPolicy
            .served(&["v1beta1".to_owned()])
            .version(),
        Some("v1beta1")
    );
}

#[test]
fn closed_enums_parse_the_documented_strings_and_refuse_others() {
    // pending: the Operation, RuleScope, ParamNotFound and PatchType value lists were not read from the reference (FailurePolicy, SideEffects, ReinvocationPolicy and ValidationAction were).
    // derived: failurePolicy Fail|Ignore; sideEffects None|NoneOnDryRun (v1 allows only these);
    // matchPolicy Exact|Equivalent; operations CREATE|UPDATE|DELETE|CONNECT|*; scope
    // Cluster|Namespaced|*; validationActions Deny|Warn|Audit; selector operators
    // In|NotIn|Exists|DoesNotExist. A string outside the list is Unsupported, not mapped.
    assert_eq!(
        FailurePolicy::parse("failurePolicy", "Ignore"),
        Known::Value(FailurePolicy::Ignore)
    );
    assert_eq!(
        SideEffects::parse("sideEffects", "NoneOnDryRun"),
        Known::Value(SideEffects::NoneOnDryRun)
    );
    assert_eq!(
        Operation::parse("operation", "*"),
        Known::Value(Operation::All)
    );
    assert_eq!(RuleScope::parse("scope", "*"), Known::Value(RuleScope::All));
    assert_eq!(
        ValidationAction::parse("validationActions", "Warn"),
        Known::Value(ValidationAction::Warn)
    );
    assert_eq!(
        FailurePolicy::parse("failurePolicy", "Maybe"),
        Known::Unsupported {
            reason: "unknown failurePolicy 'Maybe'".to_owned()
        }
    );
    // v1beta1-only values are not accepted by v1.
    assert!(matches!(
        SideEffects::parse("sideEffects", "Some"),
        Known::Unsupported { .. }
    ));
    // Case matters on the wire.
    assert!(matches!(
        Operation::parse("operation", "create"),
        Known::Unsupported { .. }
    ));
}

#[test]
fn an_empty_selector_matches_everything() {
    // derived: the reference says an empty label selector matches all objects.
    assert!(SelectorView::default().matches_all());
    let mut s = SelectorView::default();
    s.match_labels.insert("a".to_owned(), "b".to_owned());
    assert!(!s.matches_all());
}
