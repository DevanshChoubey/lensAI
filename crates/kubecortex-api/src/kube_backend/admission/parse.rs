//! Admission objects (as JSON) to typed rows and details (Wave 13, task 13a). Pure.
//!
//! Defaults applied. Confirmed against the kubernetes.io reference (read 2026-11-30): webhook
//! `failurePolicy` `Fail`, `matchPolicy` `Equivalent`, `timeoutSeconds` 10, mutating
//! `reinvocationPolicy` `Never`; a policy's `failurePolicy` `Fail`. `pending` (the part of the
//! reference holding them was not read): a rule's `scope` `*`, a service port 443. A value the app does not know is `Known::Unsupported`.

use crate::kube_backend::net_json::{int, items, meta, obj, strings, text, text_or_empty};
use kubecortex_core::{
    AdmissionBody, AdmissionDetail, AdmissionFacts, AdmissionKind, AdmissionRow, AdmissionRule,
    ClientTarget, FailurePolicy, Known, MatchPolicy, MatchView, MutationView, NamedExpression,
    Operation, ParamKind, ParamNotFound, ParamRefView, PatchType, ReinvocationPolicy, RuleScope,
    SelectorOp, SelectorRequirement, SelectorView, SideEffects, ValidationAction, ValidationView,
    WebhookView,
};
use kubecortex_kube::k8s_openapi::serde_json::Value;

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn selector(v: &Value) -> SelectorView {
    SelectorView {
        match_labels: obj(v, "matchLabels")
            .as_object()
            .map_or_else(Default::default, |m| {
                m.iter()
                    .filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_owned())))
                    .collect()
            }),
        match_expressions: items(v, "matchExpressions")
            .iter()
            .map(|e| SelectorRequirement {
                key: text_or_empty(e, "key"),
                op: SelectorOp::parse("selector operator", text(e, "operator").unwrap_or("")),
                values: strings(e, "values"),
            })
            .collect(),
    }
}

fn rule(v: &Value) -> AdmissionRule {
    AdmissionRule {
        operations: strings(v, "operations")
            .iter()
            .map(|o| Operation::parse("operation", o))
            .collect(),
        api_groups: strings(v, "apiGroups"),
        api_versions: strings(v, "apiVersions"),
        resources: strings(v, "resources"),
        scope: RuleScope::parse("scope", text(v, "scope").unwrap_or("*")),
    }
}

fn rules(v: &Value, key: &str) -> Vec<AdmissionRule> {
    items(v, key).iter().map(rule).collect()
}

fn named(v: &Value, key: &str, expr_key: &str) -> Vec<NamedExpression> {
    items(v, key)
        .iter()
        .map(|c| NamedExpression {
            name: text_or_empty(c, "name"),
            expression: text_or_empty(c, expr_key),
        })
        .collect()
}

fn failure_policy(v: &Value) -> Known<FailurePolicy> {
    FailurePolicy::parse("failurePolicy", text(v, "failurePolicy").unwrap_or("Fail"))
}

fn client_target(config: &Value) -> ClientTarget {
    let service = obj(config, "service");
    if service.is_object() {
        return ClientTarget::Service {
            namespace: text_or_empty(service, "namespace"),
            name: text_or_empty(service, "name"),
            path: text(service, "path").map(str::to_owned),
            port: int(service, "port").unwrap_or(443),
        };
    }
    match text(config, "url") {
        Some(url) => ClientTarget::Url(url.to_owned()),
        None => ClientTarget::Neither,
    }
}

fn webhook(v: &Value, mutating: bool) -> WebhookView {
    let config = obj(v, "clientConfig");
    WebhookView {
        name: text_or_empty(v, "name"),
        target: client_target(config),
        has_ca_bundle: text(config, "caBundle").is_some_and(|b| !b.is_empty()),
        rules: rules(v, "rules"),
        failure_policy: failure_policy(v),
        side_effects: text(v, "sideEffects").map(|s| SideEffects::parse("sideEffects", s)),
        match_policy: MatchPolicy::parse(
            "matchPolicy",
            text(v, "matchPolicy").unwrap_or("Equivalent"),
        ),
        reinvocation: mutating.then(|| {
            ReinvocationPolicy::parse(
                "reinvocationPolicy",
                text(v, "reinvocationPolicy").unwrap_or("Never"),
            )
        }),
        namespace_selector: selector(obj(v, "namespaceSelector")),
        object_selector: selector(obj(v, "objectSelector")),
        timeout_seconds: int(v, "timeoutSeconds").unwrap_or(10),
        review_versions: strings(v, "admissionReviewVersions"),
        match_conditions: named(v, "matchConditions", "expression"),
    }
}

fn match_view(v: &Value) -> MatchView {
    MatchView {
        resource_rules: rules(v, "resourceRules"),
        exclude_rules: rules(v, "excludeResourceRules"),
        match_policy: text(v, "matchPolicy").map(|p| MatchPolicy::parse("matchPolicy", p)),
        namespace_selector: selector(obj(v, "namespaceSelector")),
        object_selector: selector(obj(v, "objectSelector")),
    }
}

fn param_kind(spec: &Value) -> Option<ParamKind> {
    let p = spec.get("paramKind").filter(|p| p.is_object())?;
    Some(ParamKind {
        api_version: text_or_empty(p, "apiVersion"),
        kind: text_or_empty(p, "kind"),
    })
}

fn param_ref(spec: &Value) -> Option<ParamRefView> {
    let p = spec.get("paramRef").filter(|p| p.is_object())?;
    Some(ParamRefView {
        name: text(p, "name").map(str::to_owned),
        namespace: text(p, "namespace").map(str::to_owned),
        selector: selector(obj(p, "selector")),
        not_found: text(p, "parameterNotFoundAction")
            .map(|a| ParamNotFound::parse("parameterNotFoundAction", a)),
    })
}

fn validation(v: &Value) -> ValidationView {
    ValidationView {
        expression: text_or_empty(v, "expression"),
        message: text(v, "message").map(str::to_owned),
        message_expression: text(v, "messageExpression").map(str::to_owned),
        reason: text(v, "reason").map(str::to_owned),
    }
}

fn mutation(v: &Value) -> MutationView {
    let patch_type = PatchType::parse("patchType", text(v, "patchType").unwrap_or(""));
    let expression = match patch_type.value() {
        Some(PatchType::ApplyConfiguration) => {
            text_or_empty(obj(v, "applyConfiguration"), "expression")
        }
        Some(PatchType::JsonPatch) => text_or_empty(obj(v, "jsonPatch"), "expression"),
        None => String::new(),
    };
    MutationView {
        patch_type,
        expression,
    }
}

fn webhook_body(v: &Value, mutating: bool) -> (AdmissionFacts, AdmissionBody) {
    let hooks: Vec<WebhookView> = items(v, "webhooks")
        .iter()
        .map(|w| webhook(w, mutating))
        .collect();
    let fail_closed = hooks
        .iter()
        .filter(|h| h.failure_policy == Known::Value(FailurePolicy::Fail))
        .count();
    (
        AdmissionFacts::Webhooks {
            webhooks: to_u32(hooks.len()),
            fail_closed: to_u32(fail_closed),
        },
        AdmissionBody::Webhooks(hooks),
    )
}

fn policy_body(kind: AdmissionKind, spec: &Value) -> (AdmissionFacts, AdmissionBody) {
    let constraints = match_view(obj(spec, "matchConstraints"));
    let match_conditions = named(spec, "matchConditions", "expression");
    let variables = named(spec, "variables", "expression");
    let parameterised = param_kind(spec).is_some();
    match kind {
        AdmissionKind::MutatingPolicy => {
            let mutations: Vec<MutationView> =
                items(spec, "mutations").iter().map(mutation).collect();
            (
                AdmissionFacts::Policy {
                    expressions: to_u32(mutations.len()),
                    parameterised,
                },
                AdmissionBody::MutatingPolicy {
                    param_kind: param_kind(spec),
                    constraints,
                    failure_policy: failure_policy(spec),
                    reinvocation: ReinvocationPolicy::parse(
                        "reinvocationPolicy",
                        text(spec, "reinvocationPolicy").unwrap_or("Never"),
                    ),
                    mutations,
                    match_conditions,
                    variables,
                },
            )
        }
        AdmissionKind::ValidatingPolicy
        | AdmissionKind::ValidatingWebhook
        | AdmissionKind::MutatingWebhook
        | AdmissionKind::ValidatingPolicyBinding
        | AdmissionKind::MutatingPolicyBinding => {
            let validations: Vec<ValidationView> =
                items(spec, "validations").iter().map(validation).collect();
            (
                AdmissionFacts::Policy {
                    expressions: to_u32(validations.len()),
                    parameterised,
                },
                AdmissionBody::ValidatingPolicy {
                    param_kind: param_kind(spec),
                    constraints,
                    failure_policy: failure_policy(spec),
                    validations,
                    match_conditions,
                    variables,
                },
            )
        }
    }
}

fn binding_body(kind: AdmissionKind, spec: &Value) -> (AdmissionFacts, AdmissionBody) {
    let policy = text_or_empty(spec, "policyName");
    let facts = AdmissionFacts::Binding {
        policy: policy.clone(),
    };
    let match_resources = match_view(obj(spec, "matchResources"));
    let body = match kind {
        AdmissionKind::MutatingPolicyBinding => AdmissionBody::MutatingBinding {
            policy,
            param_ref: param_ref(spec),
            match_resources,
        },
        AdmissionKind::ValidatingPolicyBinding
        | AdmissionKind::ValidatingWebhook
        | AdmissionKind::MutatingWebhook
        | AdmissionKind::ValidatingPolicy
        | AdmissionKind::MutatingPolicy => AdmissionBody::ValidatingBinding {
            policy,
            param_ref: param_ref(spec),
            match_resources,
            actions: strings(spec, "validationActions")
                .iter()
                .map(|a| ValidationAction::parse("validationActions", a))
                .collect(),
        },
    };
    (facts, body)
}

/// Parses one object of `kind`. An error names what could not be read.
pub(in crate::kube_backend) fn parse_object(
    kind: AdmissionKind,
    v: &Value,
) -> Result<AdmissionDetail, String> {
    let m = meta(v)?;
    let spec = obj(v, "spec");
    let (facts, body) = match kind {
        AdmissionKind::ValidatingWebhook => webhook_body(v, false),
        AdmissionKind::MutatingWebhook => webhook_body(v, true),
        AdmissionKind::ValidatingPolicy | AdmissionKind::MutatingPolicy => policy_body(kind, spec),
        AdmissionKind::ValidatingPolicyBinding | AdmissionKind::MutatingPolicyBinding => {
            binding_body(kind, spec)
        }
    };
    Ok(AdmissionDetail {
        row: AdmissionRow {
            kind,
            name: m.name,
            created: m.created,
            facts,
        },
        body,
    })
}
