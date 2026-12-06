//! The fixture's answers to the delivery reads and the status-subresource patch (Wave 10):
//! one custom object fresh, Argo CD's tracking method and Secrets, the marks of an object, and
//! per-kind presence. All are scripted per context in [`super::DeliveryScenario`]; a context
//! with no script is `Unsupported`, never empty (rule A1).

use super::delivery::{self, DeliveryState};
use super::io::snapshot;
use super::{Scenario, Step, target, unknown_context_error};
use kubecortex_core::{
    Access, ArgoSecrets, ContextId, CrdKind, CrdSeen, CustomObject, GatedPatchTarget, KindPresence,
    KindProbe, ObjectMarks, ObjectRef, OperatorFamily, OperatorPresence, QueryError,
    QueryErrorKind, QueryResult, TrackingKnowledge,
};

fn unknown(context: &ContextId, kind: &str) -> QueryError {
    unknown_context_error(target(context, None, kind))
}

/// One object of the script, at the version the fixture holds for it now.
pub(super) fn custom_object(
    scenario: Option<&Scenario>,
    state: &DeliveryState,
    context: &ContextId,
    crd: &CrdKind,
    namespace: Option<&str>,
    name: &str,
) -> QueryResult<CustomObject> {
    let Some(scenario) = scenario else {
        return QueryResult::Error(unknown(context, &crd.kind));
    };
    let Some(steps) = scenario
        .delivery
        .objects
        .get(&(crd.group.clone(), crd.plural.clone()))
    else {
        return QueryResult::Unsupported {
            reason: format!("the fixture has no script for {}", crd.kind),
        };
    };
    let rows = steps.iter().rev().find_map(|s| match s {
        Step::Rows(rows, _) => Some(rows),
        Step::Dropped
        | Step::Failed(..)
        | Step::Unsupported(_)
        | Step::Wait(_)
        | Step::Until(_)
        | Step::Hang => None,
    });
    let found = rows
        .into_iter()
        .flatten()
        .find(|r| r.name == name && r.namespace.as_deref() == namespace);
    let Some(row) = found else {
        return QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: target(context, namespace.map(str::to_owned), &crd.kind),
            message: format!("no {} {name} in the fixture", crd.kind),
        });
    };
    let mut row = row.clone();
    let at = GatedPatchTarget {
        context: context.clone(),
        group: crd.group.clone(),
        version: crd.version.clone(),
        kind: crd.kind.clone(),
        plural: crd.plural.clone(),
        namespace: namespace.map(str::to_owned),
        name: name.to_owned(),
    };
    if let Some(now) = state.current(&at) {
        row.resource_version = now;
    }
    snapshot(row)
}

/// `argo_tracking`.
pub(super) fn tracking(
    scenario: Option<&Scenario>,
    context: &ContextId,
) -> QueryResult<TrackingKnowledge> {
    match scenario {
        None => QueryResult::Error(unknown(context, "ConfigMap")),
        Some(s) => match &s.delivery.tracking {
            Some(known) => snapshot(known.clone()),
            None => QueryResult::Unsupported {
                reason: "the fixture has no script for Argo CD's tracking method".to_owned(),
            },
        },
    }
}

/// `argo_secrets`.
pub(super) fn secrets(
    scenario: Option<&Scenario>,
    context: &ContextId,
) -> QueryResult<ArgoSecrets> {
    match scenario {
        None => QueryResult::Error(unknown(context, "Secret")),
        Some(s) => match &s.delivery.secrets {
            Some(raw) => snapshot(ArgoSecrets::from_raw(raw.clone())),
            None => QueryResult::Unsupported {
                reason: "the fixture has no script for Argo CD Secrets".to_owned(),
            },
        },
    }
}

/// `object_marks`.
pub(super) fn marks(scenario: Option<&Scenario>, object: &ObjectRef) -> QueryResult<ObjectMarks> {
    let Some(s) = scenario else {
        return QueryResult::Error(unknown(&object.context, object.kind.as_str()));
    };
    match s
        .delivery
        .marks
        .get(&(object.kind, object.namespace.clone(), object.name.clone()))
    {
        Some(found) => snapshot(found.clone()),
        None => snapshot(ObjectMarks::default()),
    }
}

fn seen_of(presence: &OperatorPresence) -> CrdSeen {
    match presence {
        OperatorPresence::Installed { served_versions } => CrdSeen::Present {
            served: served_versions.clone(),
            access: Access::Listable,
        },
        OperatorPresence::NotInstalled { .. } => CrdSeen::Absent,
        OperatorPresence::NotReadable { reason } => CrdSeen::Unreadable {
            reason: reason.clone(),
        },
        OperatorPresence::UnsupportedVersion { served, .. } => CrdSeen::Present {
            served: served.clone(),
            access: Access::Listable,
        },
    }
}

/// The family a kind belongs to: Flux by its group suffix, Argo Rollouts by its two plurals,
/// the rest of `argoproj.io` is Argo CD.
fn family_of(probe: &KindProbe) -> Option<OperatorFamily> {
    if probe.group.ends_with(".toolkit.fluxcd.io") {
        Some(OperatorFamily::Flux)
    } else if probe.group == OperatorFamily::ArgoCd.group() {
        match probe.plural.as_str() {
            "rollouts" | "analysisruns" | "analysistemplates" | "experiments" => {
                Some(OperatorFamily::ArgoRollouts)
            }
            _ => Some(OperatorFamily::ArgoCd),
        }
    } else {
        None
    }
}

/// `delivery_kinds`: a kind is as present as its family is in the context's script.
pub(super) fn kinds(
    scenario: Option<&Scenario>,
    context: &ContextId,
    probes: &[KindProbe],
) -> QueryResult<Vec<KindPresence>> {
    let Some(s) = scenario else {
        return QueryResult::Error(unknown(context, "CustomResourceDefinition"));
    };
    let Some(statuses) = &s.delivery.presence else {
        return QueryResult::Unsupported {
            reason: "the fixture has no script for operator presence".to_owned(),
        };
    };
    let out = probes
        .iter()
        .map(|probe| {
            let family = family_of(probe);
            let seen = family
                .and_then(|f| statuses.iter().find(|st| st.family == f))
                .map_or(
                    CrdSeen::Unreadable {
                        reason: "the fixture has no script for this kind".to_owned(),
                    },
                    |st| seen_of(&st.presence),
                );
            KindPresence::judge(probe, seen)
        })
        .collect();
    snapshot(out)
}

/// The status patches the fixture accepted.
pub(super) fn applied_status(state: &DeliveryState) -> Vec<delivery::AppliedPatch> {
    state.applied_status()
}

/// The delivery reads of `ClusterBackend`, for `FixtureBackend`'s impl.
macro_rules! fixture_delivery_methods {
    () => {
        fn operator_presence(
            &self,
            context: &ContextId,
        ) -> BoxFuture<QueryResult<Vec<kubecortex_core::OperatorStatus>>> {
            let result = match self.scenario(context) {
                Some(scenario) => delivery::presence(scenario),
                None => QueryResult::Error(unknown_context_error(target(
                    context,
                    None,
                    "CustomResourceDefinition",
                ))),
            };
            Box::pin(async move { result })
        }

        fn get_custom_object(
            &self,
            context: &ContextId,
            crd: &CrdKind,
            namespace: Option<&str>,
            name: &str,
        ) -> BoxFuture<QueryResult<kubecortex_core::CustomObject>> {
            let result = delivery_reads::custom_object(
                self.scenario(context),
                &self.delivery,
                context,
                crd,
                namespace,
                name,
            );
            Box::pin(async move { result })
        }

        fn prepare_status_patch(
            &self,
            target: &kubecortex_core::GatedPatchTarget,
            resource_version: &str,
            _patch: &serde_json::Value,
        ) -> BoxFuture<Result<DryRun, QueryError>> {
            let known = self.scenario(&target.context).is_some();
            let result = delivery::prepare(&self.delivery, known, target, resource_version);
            Box::pin(async move { result })
        }

        fn gated_status_patch(
            &self,
            target: &kubecortex_core::GatedPatchTarget,
            resource_version: &str,
            patch: &serde_json::Value,
        ) -> BoxFuture<ActionOutcome> {
            let known = self.scenario(&target.context).is_some();
            let outcome =
                delivery::execute_status(&self.delivery, known, target, resource_version, patch);
            Box::pin(async move { outcome })
        }

        fn argo_tracking(
            &self,
            context: &ContextId,
        ) -> BoxFuture<QueryResult<kubecortex_core::TrackingKnowledge>> {
            let result = delivery_reads::tracking(self.scenario(context), context);
            Box::pin(async move { result })
        }

        fn argo_secrets(
            &self,
            context: &ContextId,
        ) -> BoxFuture<QueryResult<kubecortex_core::ArgoSecrets>> {
            let result = delivery_reads::secrets(self.scenario(context), context);
            Box::pin(async move { result })
        }

        fn object_marks(
            &self,
            target: &ObjectRef,
        ) -> BoxFuture<QueryResult<kubecortex_core::ObjectMarks>> {
            let result = delivery_reads::marks(self.scenario(&target.context), target);
            Box::pin(async move { result })
        }

        fn delivery_kinds(
            &self,
            context: &ContextId,
            probes: Vec<kubecortex_core::KindProbe>,
        ) -> BoxFuture<QueryResult<Vec<kubecortex_core::KindPresence>>> {
            let result = delivery_reads::kinds(self.scenario(context), context, &probes);
            Box::pin(async move { result })
        }
    };
}
