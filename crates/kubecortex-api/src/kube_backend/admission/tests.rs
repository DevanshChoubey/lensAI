// Provenance: `derived` from the Kubernetes `admissionregistration.k8s.io/v1` API reference
// fetched 2026-11-30 from kubernetes.io/docs/reference/kubernetes-api (read, in part):
// ValidatingWebhookConfiguration (failurePolicy Fail, matchPolicy Equivalent, timeoutSeconds 10,
// sideEffects None|NoneOnDryRun in v1, selectors, matchConditions), MutatingWebhookConfiguration
// (reinvocationPolicy Never|IfNeeded, default Never), ValidatingAdmissionPolicy (spec fields,
// failurePolicy Fail, Validation fields and reason values), ValidatingAdmissionPolicyBinding
// (policyName, validationActions Deny|Warn|Audit). NOT read: WebhookClientConfig (service port
// default 443), RuleWithOperations (operations, scope values and default), MatchResources
// sub-fields, ParamRef (and parameterNotFoundAction values), and MutatingAdmissionPolicy (its
// page returned 404). Tests relying on those say `pending:` inside.
// JSON is written by hand in the documented shape; fictional names (rule E7).

use super::parse_object;
use kubecortex_core::{
    AdmissionBody, AdmissionFacts, AdmissionKind, ClientTarget, FailurePolicy, Known, MatchPolicy,
    Operation, PatchType, ReinvocationPolicy, RuleScope, SelectorOp, SideEffects, ValidationAction,
};
use kubecortex_kube::k8s_openapi::serde_json::json;

#[test]
fn a_validating_webhook_reads_every_listed_field() {
    // pending: the clientConfig.service and rules[] sub-fields and the operation and scope strings were not read from the reference.
    // derived: ValidatingWebhookConfiguration.webhooks[] has name, clientConfig (service
    // {namespace, name, path, port} or url, caBundle), rules[] {operations, apiGroups,
    // apiVersions, resources, scope}, failurePolicy, sideEffects, matchPolicy,
    // namespaceSelector, objectSelector, timeoutSeconds and admissionReviewVersions.
    let v = json!({
        "metadata": {"name": "images.policy.example.com", "creationTimestamp": "2026-10-01T00:00:00Z"},
        "webhooks": [{
            "name": "images.policy.example.com",
            "clientConfig": {"service": {"namespace": "policy", "name": "image-policy", "path": "/validate", "port": 8443}, "caBundle": "Zm9v"},
            "rules": [{"operations": ["CREATE", "UPDATE"], "apiGroups": [""], "apiVersions": ["v1"], "resources": ["pods"], "scope": "Namespaced"}],
            "failurePolicy": "Fail", "sideEffects": "None", "matchPolicy": "Exact",
            "namespaceSelector": {"matchExpressions": [{"key": "env", "operator": "NotIn", "values": ["dev"]}]},
            "objectSelector": {"matchLabels": {"app": "web"}},
            "timeoutSeconds": 5, "admissionReviewVersions": ["v1"],
            "matchConditions": [{"name": "not-system", "expression": "!request.userInfo.username.startsWith('system:')"}]
        }]
    });
    let d = parse_object(AdmissionKind::ValidatingWebhook, &v).expect("parses");
    assert_eq!(
        d.row.facts,
        AdmissionFacts::Webhooks {
            webhooks: 1,
            fail_closed: 1
        }
    );
    let AdmissionBody::Webhooks(hooks) = &d.body else {
        panic!("not webhooks")
    };
    let h = &hooks[0];
    assert_eq!(
        h.target,
        ClientTarget::Service {
            namespace: "policy".to_owned(),
            name: "image-policy".to_owned(),
            path: Some("/validate".to_owned()),
            port: 8443
        }
    );
    assert!(h.has_ca_bundle);
    assert_eq!(
        h.rules[0].operations,
        vec![
            Known::Value(Operation::Create),
            Known::Value(Operation::Update)
        ]
    );
    assert_eq!(h.rules[0].scope, Known::Value(RuleScope::Namespaced));
    assert_eq!(h.failure_policy, Known::Value(FailurePolicy::Fail));
    assert_eq!(h.side_effects, Some(Known::Value(SideEffects::None)));
    assert_eq!(h.match_policy, Known::Value(MatchPolicy::Exact));
    assert_eq!(h.reinvocation, None);
    assert_eq!(
        h.namespace_selector.match_expressions[0].op,
        Known::Value(SelectorOp::NotIn)
    );
    assert_eq!(
        h.object_selector
            .match_labels
            .get("app")
            .map(String::as_str),
        Some("web")
    );
    assert_eq!(h.timeout_seconds, 5);
    assert_eq!(
        h.match_conditions[0].expression,
        "!request.userInfo.username.startsWith('system:')"
    );
}

#[test]
fn webhook_defaults_and_url_targets() {
    // pending: the service port default 443 and the rule scope default were not read from the reference; failurePolicy, matchPolicy, timeoutSeconds and reinvocationPolicy defaults were.
    // derived: the reference gives failurePolicy default Fail, matchPolicy default Equivalent,
    // timeoutSeconds default 10, reinvocationPolicy default Never (mutating only), scope
    // default "*", service port default 443; clientConfig.url is an alternative to service.
    let v = json!({
        "metadata": {"name": "sidecar.example.com"},
        "webhooks": [{"name": "w", "clientConfig": {"url": "https://inject.example.com/mutate"},
                      "rules": [{"operations": ["*"], "apiGroups": ["*"], "apiVersions": ["*"], "resources": ["*"]}]},
                     {"name": "x", "clientConfig": {"service": {"namespace": "n", "name": "s"}}, "failurePolicy": "Ignore"}]
    });
    let d = parse_object(AdmissionKind::MutatingWebhook, &v).expect("parses");
    assert_eq!(
        d.row.facts,
        AdmissionFacts::Webhooks {
            webhooks: 2,
            fail_closed: 1
        }
    );
    let AdmissionBody::Webhooks(hooks) = &d.body else {
        panic!("not webhooks")
    };
    assert_eq!(
        hooks[0].target,
        ClientTarget::Url("https://inject.example.com/mutate".to_owned())
    );
    assert_eq!(hooks[0].failure_policy, Known::Value(FailurePolicy::Fail));
    assert_eq!(hooks[0].match_policy, Known::Value(MatchPolicy::Equivalent));
    assert_eq!(hooks[0].timeout_seconds, 10);
    assert_eq!(
        hooks[0].reinvocation,
        Some(Known::Value(ReinvocationPolicy::Never))
    );
    assert_eq!(hooks[0].rules[0].scope, Known::Value(RuleScope::All));
    assert!(!hooks[0].has_ca_bundle);
    assert!(hooks[0].namespace_selector.matches_all());
    assert!(matches!(
        hooks[1].target,
        ClientTarget::Service { port: 443, .. }
    ));
    assert_eq!(hooks[1].failure_policy, Known::Value(FailurePolicy::Ignore));
}

#[test]
fn unknown_closed_values_are_unsupported_not_the_nearest() {
    // derived: failurePolicy is Fail or Ignore; sideEffects None or NoneOnDryRun in v1. A string
    // outside the documented list stays Unsupported with the field named (rule A3).
    let v = json!({
        "metadata": {"name": "w"},
        "webhooks": [{"name": "w", "clientConfig": {}, "failurePolicy": "Maybe", "sideEffects": "Some"}]
    });
    let d = parse_object(AdmissionKind::ValidatingWebhook, &v).expect("parses");
    let AdmissionBody::Webhooks(hooks) = &d.body else {
        panic!("not webhooks")
    };
    assert_eq!(
        hooks[0].failure_policy,
        Known::Unsupported {
            reason: "unknown failurePolicy 'Maybe'".to_owned()
        }
    );
    assert!(matches!(
        hooks[0].side_effects,
        Some(Known::Unsupported { .. })
    ));
    assert_eq!(hooks[0].target, ClientTarget::Neither);
    // An unknown failure policy is not counted as fail-closed.
    assert_eq!(
        d.row.facts,
        AdmissionFacts::Webhooks {
            webhooks: 1,
            fail_closed: 0
        }
    );
}

#[test]
fn validating_policy_keeps_cel_as_text_with_messages() {
    // pending: matchConstraints and paramKind sub-fields were not read from the reference; the validations fields, messages and failurePolicy default were.
    // derived: ValidatingAdmissionPolicy.spec has paramKind {apiVersion, kind}, matchConstraints
    // {resourceRules, excludeResourceRules, matchPolicy, namespaceSelector, objectSelector},
    // validations[] {expression, message, messageExpression, reason}, failurePolicy (default
    // Fail), matchConditions[] {name, expression}, variables[] {name, expression}.
    let v = json!({
        "metadata": {"name": "require-owner-label"},
        "spec": {
            "paramKind": {"apiVersion": "example.com/v1", "kind": "OwnerPolicy"},
            "matchConstraints": {"resourceRules": [{"operations": ["CREATE"], "apiGroups": ["apps"], "apiVersions": ["v1"], "resources": ["deployments"]}]},
            "validations": [
                {"expression": "'owner' in object.metadata.labels", "message": "needs owner", "reason": "Invalid"},
                {"expression": "object.spec.replicas <= params.max", "messageExpression": "'too many: ' + string(object.spec.replicas)"}],
            "variables": [{"name": "labels", "expression": "object.metadata.labels"}],
            "matchConditions": [{"name": "c", "expression": "true"}]
        }
    });
    let d = parse_object(AdmissionKind::ValidatingPolicy, &v).expect("parses");
    assert_eq!(
        d.row.facts,
        AdmissionFacts::Policy {
            expressions: 2,
            parameterised: true
        }
    );
    let AdmissionBody::ValidatingPolicy {
        param_kind,
        validations,
        failure_policy,
        variables,
        constraints,
        ..
    } = &d.body
    else {
        panic!("not a policy")
    };
    assert_eq!(
        param_kind.as_ref().map(|p| p.kind.as_str()),
        Some("OwnerPolicy")
    );
    assert_eq!(
        validations[0].expression,
        "'owner' in object.metadata.labels"
    );
    assert_eq!(validations[0].message.as_deref(), Some("needs owner"));
    assert_eq!(validations[0].reason.as_deref(), Some("Invalid"));
    assert_eq!(
        validations[1].message_expression.as_deref(),
        Some("'too many: ' + string(object.spec.replicas)")
    );
    assert_eq!(*failure_policy, Known::Value(FailurePolicy::Fail));
    assert_eq!(variables[0].name, "labels");
    assert_eq!(constraints.resource_rules[0].resources, vec!["deployments"]);
}

#[test]
fn binding_reads_policy_param_ref_and_actions() {
    // pending: the paramRef sub-fields and parameterNotFoundAction values were not read from the reference; policyName and validationActions were.
    // derived: ValidatingAdmissionPolicyBinding.spec has policyName, paramRef {name, namespace,
    // selector, parameterNotFoundAction Allow|Deny}, matchResources and validationActions
    // (Deny, Warn, Audit).
    let v = json!({
        "metadata": {"name": "b"},
        "spec": {"policyName": "require-owner-label",
                 "paramRef": {"name": "limits", "namespace": "payments", "parameterNotFoundAction": "Deny"},
                 "matchResources": {"namespaceSelector": {"matchLabels": {"team": "payments"}}},
                 "validationActions": ["Deny", "Audit", "Log"]}
    });
    let d = parse_object(AdmissionKind::ValidatingPolicyBinding, &v).expect("parses");
    assert_eq!(
        d.row.facts,
        AdmissionFacts::Binding {
            policy: "require-owner-label".to_owned()
        }
    );
    let AdmissionBody::ValidatingBinding {
        param_ref,
        actions,
        match_resources,
        ..
    } = &d.body
    else {
        panic!("not a binding")
    };
    let p = param_ref.as_ref().expect("paramRef");
    assert_eq!(p.name.as_deref(), Some("limits"));
    assert_eq!(
        p.not_found,
        Some(Known::Value(kubecortex_core::ParamNotFound::Deny))
    );
    assert_eq!(actions[0], Known::Value(ValidationAction::Deny));
    assert_eq!(actions[1], Known::Value(ValidationAction::Audit));
    assert!(matches!(actions[2], Known::Unsupported { .. }));
    assert!(!match_resources.namespace_selector.matches_all());
}

#[test]
fn mutating_policy_reads_mutations_as_text() {
    // pending: nothing about MutatingAdmissionPolicy was read from the reference (its page returned 404); field names here are from memory and unconfirmed.
    // derived: MutatingAdmissionPolicy.spec.mutations[] has patchType ApplyConfiguration or
    // JSONPatch with applyConfiguration.expression or jsonPatch.expression; reinvocationPolicy
    // Never or IfNeeded (default Never); failurePolicy default Fail.
    let v = json!({
        "metadata": {"name": "add-label"},
        "spec": {"mutations": [
            {"patchType": "ApplyConfiguration", "applyConfiguration": {"expression": "Object{metadata: Object.metadata{labels: {'a': 'b'}}}"}},
            {"patchType": "JSONPatch", "jsonPatch": {"expression": "[JSONPatch{op: 'add', path: '/x', value: 1}]"}},
            {"patchType": "Merge"}],
            "reinvocationPolicy": "IfNeeded"}
    });
    let d = parse_object(AdmissionKind::MutatingPolicy, &v).expect("parses");
    assert_eq!(
        d.row.facts,
        AdmissionFacts::Policy {
            expressions: 3,
            parameterised: false
        }
    );
    let AdmissionBody::MutatingPolicy {
        mutations,
        reinvocation,
        failure_policy,
        ..
    } = &d.body
    else {
        panic!("not a mutating policy")
    };
    assert_eq!(
        mutations[0].patch_type,
        Known::Value(PatchType::ApplyConfiguration)
    );
    assert_eq!(
        mutations[0].expression,
        "Object{metadata: Object.metadata{labels: {'a': 'b'}}}"
    );
    assert_eq!(mutations[1].patch_type, Known::Value(PatchType::JsonPatch));
    assert!(matches!(mutations[2].patch_type, Known::Unsupported { .. }));
    assert_eq!(*reinvocation, Known::Value(ReinvocationPolicy::IfNeeded));
    assert_eq!(*failure_policy, Known::Value(FailurePolicy::Fail));
}
