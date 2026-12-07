//! Reads and watches of the delivery tools (Wave 10): Argo CD, Flux, Argo Rollouts. Rows are
//! parsed in `kubecortex_core::delivery`; this file only starts the one raw watch per list, hands its
//! objects to the parsers and stamps the answer (rules C5, A1, A2).

use super::delivery_watch::{MappedWatch, map_result};
use super::{Api, Ticket, Watch};
use kubecortex_core::{
    Access, ArgoAppDetail, ArgoAppRow, ArgoAppSetRow, ArgoProjectRow, ArgoSecrets,
    AttentionTracker, ContextId, CrdKind, CustomObject, FluxDetail, FluxResourceKind, FluxRow,
    KindPresence, KindProbe, ManagedByReading, NamespaceScope, ObjectMarks, ObjectRef,
    OperatorFamily, OwnedKind, OwnedObject, QueryResult, RolloutDetail, RolloutRow,
    TrackingKnowledge,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How long an application may be not Healthy or not Synced before it needs attention. Argo CD
/// publishes no time for a sync-status change, so the clock starts when this app first sees the
/// state (rule in `kubecortex_core::AttentionTracker`).
pub const ATTENTION_AFTER: Duration = Duration::from_secs(300);

const ARGO_VERSION: &str = "v1alpha1";

pub(super) fn argo_crd(kind: &str, plural: &str) -> CrdKind {
    CrdKind {
        group: OperatorFamily::ArgoCd.group().to_owned(),
        version: ARGO_VERSION.to_owned(),
        kind: kind.to_owned(),
        plural: plural.to_owned(),
        namespaced: true,
        access: Access::Listable,
    }
}

pub(super) fn application_crd() -> CrdKind {
    argo_crd("Application", "applications")
}

pub(super) fn rollout_crd() -> CrdKind {
    CrdKind {
        group: OperatorFamily::ArgoRollouts.group().to_owned(),
        version: ARGO_VERSION.to_owned(),
        kind: "Rollout".to_owned(),
        plural: "rollouts".to_owned(),
        namespaced: true,
        access: Access::Listable,
    }
}

fn analysis_run_crd() -> CrdKind {
    CrdKind {
        kind: "AnalysisRun".to_owned(),
        plural: "analysisruns".to_owned(),
        ..rollout_crd()
    }
}

pub(super) fn flux_crd(kind: FluxResourceKind) -> CrdKind {
    CrdKind {
        group: kind.group().to_owned(),
        version: kind
            .known_versions()
            .first()
            .map_or_else(String::new, |v| (*v).to_owned()),
        kind: kind.kind_name().to_owned(),
        plural: kind.plural().to_owned(),
        namespaced: true,
        access: Access::Listable,
    }
}

impl Api {
    fn mapped<U: Send + Sync + 'static>(
        &self,
        context: &ContextId,
        crd: CrdKind,
        scope: NamespaceScope,
        parse: impl Fn(&CustomObject) -> U + Send + Sync + 'static,
    ) -> MappedWatch<CustomObject, U> {
        let raw: Watch<CustomObject> = self.watch_objects(context, crd, scope);
        MappedWatch::new(
            raw,
            Box::new(move |rows, _| rows.iter().map(&parse).collect()),
            Box::new(|_| None),
        )
    }

    /// Watches the Argo CD applications. An application that stays not Healthy or not Synced
    /// longer than [`ATTENTION_AFTER`] is marked as needing attention; the watch repaints at
    /// that moment (`next_change_in`).
    pub fn watch_argo_apps(
        &self,
        context: &ContextId,
        scope: NamespaceScope,
    ) -> MappedWatch<CustomObject, ArgoAppRow> {
        let tracker = Arc::new(Mutex::new(AttentionTracker::new(ATTENTION_AFTER)));
        let observing = Arc::clone(&tracker);
        let raw = self.watch_objects(context, application_crd(), scope);
        MappedWatch::new(
            raw,
            Box::new(move |rows, now| {
                let mut parsed: Vec<ArgoAppRow> =
                    rows.iter().map(ArgoAppRow::from_object).collect();
                observing
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .observe(now, &mut parsed);
                parsed
            }),
            Box::new(move |now| {
                tracker
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .next_due(now)
            }),
        )
    }

    /// Watches the Argo CD `ApplicationSets`.
    pub fn watch_argo_appsets(
        &self,
        context: &ContextId,
        scope: NamespaceScope,
    ) -> MappedWatch<CustomObject, ArgoAppSetRow> {
        self.mapped(
            context,
            argo_crd("ApplicationSet", "applicationsets"),
            scope,
            ArgoAppSetRow::from_object,
        )
    }

    /// Watches the Argo CD `AppProjects`.
    pub fn watch_argo_projects(
        &self,
        context: &ContextId,
        scope: NamespaceScope,
    ) -> MappedWatch<CustomObject, ArgoProjectRow> {
        self.mapped(
            context,
            argo_crd("AppProject", "appprojects"),
            scope,
            ArgoProjectRow::from_object,
        )
    }

    /// Watches one Flux kind.
    pub fn watch_flux(
        &self,
        context: &ContextId,
        kind: FluxResourceKind,
        scope: NamespaceScope,
    ) -> MappedWatch<CustomObject, FluxRow> {
        self.mapped(context, flux_crd(kind), scope, move |o| {
            FluxRow::from_object(kind, o)
        })
    }

    /// Wave 30: watches one kind the Tree walks under an Application's declared resources
    /// (`ReplicaSets`, Jobs, Pods), in the Application's destination `namespace` only, as slim rows
    /// (owners and a Pod's phase; never the spec).
    pub fn watch_owned(
        &self,
        context: &ContextId,
        kind: OwnedKind,
        namespace: &str,
    ) -> MappedWatch<CustomObject, OwnedObject> {
        self.mapped(
            context,
            kind.crd(),
            NamespaceScope::One(namespace.to_owned()),
            move |o| OwnedObject::from_object(kind, o),
        )
    }

    /// Watches the Argo Rollouts.
    pub fn watch_rollouts(
        &self,
        context: &ContextId,
        scope: NamespaceScope,
    ) -> MappedWatch<CustomObject, RolloutRow> {
        self.mapped(context, rollout_crd(), scope, RolloutRow::from_object)
    }

    fn read_parsed<T: Send + 'static>(
        &self,
        context: &ContextId,
        crd: &CrdKind,
        namespace: Option<&str>,
        name: &str,
        parse: impl FnOnce(&CustomObject) -> T + Send + 'static,
    ) -> Ticket<QueryResult<T>> {
        let span = tracing::info_span!("get_custom_object", context = %context, kind = %crd.kind, name = %name);
        let read = self
            .backend
            .get_custom_object(context, crd, namespace, name);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            super::reads::stamp_snapshot(map_result(&read.await, parse), clock.as_ref())
        })
    }

    /// One Argo CD application with its resources, history and operation.
    pub fn get_argo_app(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> Ticket<QueryResult<ArgoAppDetail>> {
        self.read_parsed(
            context,
            &application_crd(),
            Some(namespace),
            name,
            ArgoAppDetail::from_object,
        )
    }

    /// One Flux object with its conditions.
    pub fn get_flux(
        &self,
        context: &ContextId,
        kind: FluxResourceKind,
        namespace: &str,
        name: &str,
    ) -> Ticket<QueryResult<FluxDetail>> {
        self.read_parsed(context, &flux_crd(kind), Some(namespace), name, move |o| {
            FluxDetail::from_object(kind, o)
        })
    }

    /// One Rollout with its steps and the analysis runs its status names (matched by exact name
    /// in its namespace; a run that cannot be read is left out, not guessed).
    pub fn get_rollout(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> Ticket<QueryResult<RolloutDetail>> {
        let span = tracing::info_span!("get_rollout", context = %context, name = %name);
        let backend = Arc::clone(&self.backend);
        let clock = Arc::clone(&self.clock);
        let (context, namespace, name) = (context.clone(), namespace.to_owned(), name.to_owned());
        self.spawn_ticket(span, async move {
            let read = backend
                .get_custom_object(&context, &rollout_crd(), Some(&namespace), &name)
                .await;
            let QueryResult::Value(snapshot) = &read else {
                return super::reads::stamp_snapshot(
                    map_result(&read, |o| RolloutDetail::from_object(o, &[])),
                    clock.as_ref(),
                );
            };
            let wanted = RolloutDetail::from_object(&snapshot.value, &[]).analysis_refs;
            let mut runs = Vec::new();
            for r in wanted {
                let got = backend
                    .get_custom_object(&context, &analysis_run_crd(), Some(&namespace), &r.name)
                    .await;
                if let QueryResult::Value(run) = got {
                    runs.push(run.value);
                }
            }
            super::reads::stamp_snapshot(
                map_result(&read, |o| RolloutDetail::from_object(o, &runs)),
                clock.as_ref(),
            )
        })
    }

    /// Argo CD's repositories, credential templates and clusters (metadata only).
    pub fn argo_secrets(&self, context: &ContextId) -> Ticket<QueryResult<ArgoSecrets>> {
        let span = tracing::info_span!("argo_secrets", context = %context);
        let read = self.backend.argo_secrets(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            super::reads::stamp_snapshot(read.await, clock.as_ref())
        })
    }

    /// Argo CD's tracking method on `context`, `Unknown` with a reason when it cannot be read.
    pub fn argo_tracking(&self, context: &ContextId) -> Ticket<QueryResult<TrackingKnowledge>> {
        let span = tracing::info_span!("argo_tracking", context = %context);
        let read = self.backend.argo_tracking(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            super::reads::stamp_snapshot(read.await, clock.as_ref())
        })
    }

    /// Who manages `object`, from its labels and annotations and Argo CD's tracking method.
    /// "Not managed" is only said when the tracking method was readable or no Argo CD mark was
    /// there to need it (rule A1).
    pub fn workload_managed_by(&self, object: &ObjectRef) -> Ticket<QueryResult<ManagedByReading>> {
        let span = tracing::info_span!("workload_managed_by", context = %object.context, name = %object.name);
        let marks = self.backend.object_marks(object);
        let tracking = self.backend.argo_tracking(&object.context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            let marks = marks.await;
            let tracking = match tracking.await {
                QueryResult::Value(s) => s.value,
                QueryResult::Unsupported { reason } => TrackingKnowledge::Unknown { reason },
                QueryResult::Error(e) => TrackingKnowledge::Unknown { reason: e.message },
            };
            super::reads::stamp_snapshot(
                map_result(&marks, |m: &ObjectMarks| {
                    ManagedByReading::read(m, &tracking)
                }),
                clock.as_ref(),
            )
        })
    }

    /// Whether each of `probes` is installed on `context`, in the order given.
    pub fn delivery_kinds(
        &self,
        context: &ContextId,
        probes: Vec<KindProbe>,
    ) -> Ticket<QueryResult<Vec<KindPresence>>> {
        let span = tracing::info_span!("delivery_kinds", context = %context);
        let read = self.backend.delivery_kinds(context, probes);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            super::reads::stamp_snapshot(read.await, clock.as_ref())
        })
    }
}
