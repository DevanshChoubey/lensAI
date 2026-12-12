//! [`ClusterBackend`] over KubeCortex's `kubecortex-kube` crate (rules C2, C3, G1).
//!
//! Creating the backend contacts no cluster (rule D6): [`ClientCache`] builds a client the first
//! time a watch asks for one. Dropping a watch future drops the KubeCortex watch with it, which
//! closes its connection (rule D4).
//!
//! Reporting rules (A1, A2):
//! - Every KubeCortex update is a full list, reported as [`ResultScope::Complete`].
//! - `WatchStatus::Reconnecting` becomes [`WatchSink::dropped`]. `Live` needs no call: the next
//!   update is reported through [`WatchSink::rows`], which marks the result live again.
//! - If a summary cannot be turned into a row exactly (an unreadable ready count, a negative
//!   restart count, a creation time that is not RFC 3339), the whole update is reported as a
//!   [`QueryErrorKind::Other`] failure naming the object. A row with a guessed value would be a
//!   wrong number on screen, and one missing row would pass for a pod that does not exist. The
//!   next good update replaces the failure.
//! - A watch that ends, with or without an error, never leaves the last value showing as live.

mod access_review;
#[macro_use]
mod scaling;
mod actions;
mod admission;
mod classify;
mod cluster_info;
mod contexts;
mod convert;
mod custom;
#[macro_use]
mod delivery;
mod check_reads;
mod cost_reads;
mod deployments;
pub(crate) mod details;
mod drain;
mod drain_plan;
mod esync;
mod events;
mod evict;
mod forwards;
mod gateway;
mod helm;
mod insights_reads;
mod kinds;
mod kube_error;
mod kubelets;
mod logs;
mod merge_patch;
mod net_json;
mod net_read;
mod node_shell;
mod nodes;
mod operators;
mod ops;
mod patch_actions;
mod path_parse;
mod path_reads;
mod pod_detail;
mod problem_reads;
mod prometheus;
mod prometheus_external;
mod raw_watch;
mod rbac_reads;
mod reads;
pub(crate) mod references;
mod replace;
mod secrets;
mod snapshots;
mod status_patch;
mod terminal_exec;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests_offline;
#[cfg(test)]
mod tests_prometheus;
#[cfg(test)]
mod tests_prometheus_external;
mod tls_reads;
mod topology;
mod watches;
mod workload_actions;
mod workload_owners;
mod write_error;

use crate::apply::{ReplaceOutcome, ReplacePreview};
use crate::backend::{BackendError, BoxFuture, ClusterBackend, WatchSink};
use crate::logs::{LogRequest, LogSink};
use crate::node_shell::NodeShellSpec;
use crate::reveal::{RevealCheck, RevealPermission};
use crate::terminal::{ExecRequest, TermIo};
use kubecortex_core::{
    Action, ActionOutcome, AdmissionDetail, AdmissionKind, AdmissionKindState, AdmissionRow,
    ApiGroupKinds, CertificateStatus, Clock, ContextId, ContextInfo, CrdKind, CustomList,
    DeploymentRow, DryRun, EventRow, GatewayDetail, GatewayKind, GatewayKindState, GatewayRow,
    HelmBlock, HelmInfo, HelmOp, KindDetail, KindRow, NamespaceRow, NodeRow, NodeShellPod,
    NodeUsage, ObjectRef, PlanChanges, PodController, PodDetail, PodRow, PodUsage, QueryError,
    QueryResult, ReadScope, ReleaseDetail, ReleaseDiff, ReleaseList, ReleaseRef, ReleaseRow,
    ResourceKind, SecretRow, SecretValue, ServiceRoute, SystemClock, TopologyInputs,
    WorkloadConfig,
};
use kubecortex_kube::client_cache::ClientCache;
use std::path::PathBuf;
use std::sync::Arc;

/// The kubecortex-backed [`ClusterBackend`].
pub struct KubeBackend {
    paths: Vec<PathBuf>,
    cache: Arc<ClientCache>,
    clock: Arc<dyn Clock>,
    created_shells: node_shell::CreatedPods,
    /// The pod each port-forwarded Prometheus Service last went to (Wave 16).
    prom_forwards: prometheus::ForwardMemory,
    /// What an External URL needs: sender (with the Offline gate), keychain, AWS files (Wave 36).
    external: Arc<crate::external::ExternalEnv>,
}

impl KubeBackend {
    /// Creates a backend over the kubeconfig files `paths`, reading the system clock. Reads
    /// nothing and contacts no cluster (rule D6). The app uses [`Self::new_with_clock`] so that
    /// the backend and the UI share one clock; this is [`Self::new_with_clock`] with
    /// [`SystemClock`], kept for callers with no clock of their own.
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self::new_with_clock(paths, Arc::new(SystemClock))
    }

    /// Creates a backend over the kubeconfig files `paths` that reads `clock` wherever it needs
    /// the time (today: the stamp a deployment restart writes, rule A7). Reads nothing and
    /// contacts no cluster (rule D6).
    pub fn new_with_clock(paths: Vec<PathBuf>, clock: Arc<dyn Clock>) -> Self {
        let cache = ClientCache::new_many(paths.clone());
        let clock_for_external = Arc::clone(&clock);
        helm::sweep_once();
        Self {
            paths,
            cache,
            clock,
            created_shells: node_shell::CreatedPods::default(),
            prom_forwards: prometheus::ForwardMemory::default(),
            external: Arc::new(crate::external::ExternalEnv::new(
                crate::OfflineGate::new(),
                Arc::clone(&clock_for_external),
            )),
        }
    }

    /// A backend whose External URL environment is `env` (tests: a map keychain, temp AWS files).
    #[cfg(test)]
    pub(crate) fn with_external_env(mut self, env: crate::external::ExternalEnv) -> Self {
        self.external = Arc::new(env);
        self
    }

    /// The Offline switch for External URLs: while `gate` is on, nothing is sent to a typed
    /// address (rule D6). The app has no Offline switch yet; the one built later passes its gate
    /// here.
    #[must_use]
    pub fn with_offline_gate(mut self, gate: crate::OfflineGate) -> Self {
        self.external = Arc::new(crate::external::ExternalEnv::new(
            gate,
            Arc::clone(&self.clock),
        ));
        self
    }
}

impl ClusterBackend for KubeBackend {
    // Wave 6 task H1: the Helm methods. Task H3: `watch_topology_inputs`.
    fn list_releases(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<ReleaseList>> {
        helm::list_releases(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn get_release(&self, release: &ReleaseRef) -> BoxFuture<QueryResult<ReleaseDetail>> {
        helm::get_release(Arc::clone(&self.cache), release)
    }

    fn get_release_diff(
        &self,
        release: &ReleaseRef,
        from: i64,
        to: i64,
    ) -> BoxFuture<QueryResult<ReleaseDiff>> {
        helm::get_release_diff(Arc::clone(&self.cache), release, from, to)
    }

    fn release_now(
        &self,
        release: &ReleaseRef,
    ) -> BoxFuture<Result<Option<ReleaseRow>, QueryError>> {
        helm::release_now(Arc::clone(&self.cache), release)
    }

    fn release_plan_changes(
        &self,
        release: &ReleaseRef,
        op: HelmOp,
    ) -> BoxFuture<Result<PlanChanges, QueryError>> {
        helm::release_plan_changes(Arc::clone(&self.cache), release, op)
    }

    fn values_permission(
        &self,
        release: &ReleaseRef,
    ) -> BoxFuture<Result<RevealPermission, QueryError>> {
        helm::values_permission(Arc::clone(&self.cache), release)
    }

    fn read_values(
        &self,
        release: &ReleaseRef,
        revision: i64,
    ) -> BoxFuture<Result<SecretValue, QueryError>> {
        helm::read_values(Arc::clone(&self.cache), release, revision)
    }

    fn helm_info(&self) -> BoxFuture<Result<HelmInfo, HelmBlock>> {
        helm::helm_info()
    }

    fn helm_dry_run(
        &self,
        release: &ReleaseRef,
        op: HelmOp,
    ) -> BoxFuture<Result<String, QueryError>> {
        helm::helm_dry_run(Arc::clone(&self.cache), release, op)
    }

    fn helm_run(&self, release: &ReleaseRef, op: HelmOp) -> BoxFuture<Result<String, QueryError>> {
        helm::helm_run(Arc::clone(&self.cache), release, op)
    }

    fn watch_topology_inputs(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<TopologyInputs>,
    ) -> BoxFuture {
        topology::watch_topology_inputs(
            Arc::clone(&self.cache),
            Arc::clone(&self.clock),
            context,
            scope,
            sink,
        )
    }

    fn list_contexts(&self) -> Result<Vec<ContextInfo>, BackendError> {
        contexts::list_contexts(&self.paths)
    }

    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        watches::watch_namespaces(Arc::clone(&self.cache), context, sink)
    }

    fn watch_pods(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture {
        watches::watch_pods(Arc::clone(&self.cache), context, scope, sink)
    }

    fn watch_deployments(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<DeploymentRow>,
    ) -> BoxFuture {
        deployments::watch_deployments(Arc::clone(&self.cache), context, &scope, sink)
    }

    fn watch_nodes(&self, context: ContextId, sink: WatchSink<NodeRow>) -> BoxFuture {
        nodes::watch_nodes(Arc::clone(&self.cache), context, sink)
    }

    fn prepare(
        &self,
        action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        actions::prepare(
            Arc::clone(&self.cache),
            Arc::clone(&self.clock),
            *action,
            target,
        )
    }

    fn execute(
        &self,
        action: &Action,
        target: &ObjectRef,
        resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        actions::execute(
            Arc::clone(&self.cache),
            Arc::clone(&self.clock),
            *action,
            target,
            resource_version,
        )
    }

    fn get_pod(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>> {
        reads::get_pod(Arc::clone(&self.cache), context, namespace, name)
    }

    fn get_yaml(&self, target: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        reads::get_yaml(Arc::clone(&self.cache), target)
    }

    fn watch_events(
        &self,
        context: ContextId,
        scope: ReadScope,
        involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        events::watch_events(Arc::clone(&self.cache), context, scope, involved, sink)
    }

    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        logs::stream_logs(Arc::clone(&self.cache), request, sink)
    }

    fn log_tail(
        &self,
        target: &ObjectRef,
        container: Option<String>,
        lines: u32,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::LogLine>>> {
        logs::log_tail(Arc::clone(&self.cache), target, container, lines)
    }

    fn watch_kind(
        &self,
        context: ContextId,
        kind: ResourceKind,
        scope: ReadScope,
        sink: WatchSink<KindRow>,
    ) -> BoxFuture {
        kinds::watch_kind(Arc::clone(&self.cache), context, kind, scope, sink)
    }

    fn get_kind_detail(&self, target: &ObjectRef) -> BoxFuture<QueryResult<KindDetail>> {
        kinds::get_kind_detail(Arc::clone(&self.cache), target)
    }

    fn object_details(
        &self,
        of: &kubecortex_core::DetailsTarget,
    ) -> BoxFuture<QueryResult<kubecortex_core::ObjectDetails>> {
        details::object_details(Arc::clone(&self.cache), of)
    }

    fn watch_secrets(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<SecretRow>,
    ) -> BoxFuture {
        secrets::watch_secrets(Arc::clone(&self.cache), context, scope, sink)
    }

    fn get_secret(&self, target: &ObjectRef) -> BoxFuture<QueryResult<SecretRow>> {
        secrets::get_secret(Arc::clone(&self.cache), target)
    }

    fn secret_rows(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<SecretRow>>> {
        secrets::secret_rows(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn compare_secrets(
        &self,
        a: &ObjectRef,
        b: &ObjectRef,
    ) -> BoxFuture<QueryResult<kubecortex_core::compare::SecretComparison>> {
        secrets::compare_secrets(Arc::clone(&self.cache), a, b)
    }

    fn prepare_reveal(
        &self,
        target: &ObjectRef,
        key: &str,
    ) -> BoxFuture<Result<RevealCheck, QueryError>> {
        secrets::prepare_reveal(Arc::clone(&self.cache), target, key)
    }

    fn reveal_secret_key(
        &self,
        target: &ObjectRef,
        key: &str,
        resource_version: &str,
    ) -> BoxFuture<Result<SecretValue, QueryError>> {
        secrets::reveal_secret_key(Arc::clone(&self.cache), target, key, resource_version)
    }

    fn discover(&self, context: &ContextId) -> BoxFuture<QueryResult<Vec<ApiGroupKinds>>> {
        custom::discover(Arc::clone(&self.cache), context)
    }

    fn watch_custom(
        &self,
        context: ContextId,
        crd: CrdKind,
        scope: ReadScope,
        sink: WatchSink<CustomList>,
    ) -> BoxFuture {
        custom::watch_custom(Arc::clone(&self.cache), context, crd, scope, sink)
    }

    kube_delivery_methods!();

    fn operator_presence(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::OperatorStatus>>> {
        operators::operator_presence(Arc::clone(&self.cache), context)
    }

    scaling_kube_methods!();

    ops::op_kube_methods!();

    workload_actions::workload_kube_methods!();

    fn watch_objects(
        &self,
        context: ContextId,
        crd: CrdKind,
        scope: ReadScope,
        sink: WatchSink<kubecortex_core::CustomObject>,
    ) -> BoxFuture {
        custom::watch_objects(Arc::clone(&self.cache), context, crd, scope, sink)
    }

    fn prepare_merge_patch(
        &self,
        target: &kubecortex_core::GatedPatchTarget,
        resource_version: &str,
        patch: &serde_json::Value,
    ) -> BoxFuture<Result<DryRun, QueryError>> {
        merge_patch::prepare_merge_patch(Arc::clone(&self.cache), target, resource_version, patch)
    }

    fn gated_merge_patch(
        &self,
        target: &kubecortex_core::GatedPatchTarget,
        resource_version: &str,
        patch: &serde_json::Value,
    ) -> BoxFuture<ActionOutcome> {
        merge_patch::gated_merge_patch(Arc::clone(&self.cache), target, resource_version, patch)
    }

    fn node_metrics(&self, context: &ContextId) -> BoxFuture<QueryResult<Vec<NodeUsage>>> {
        cluster_info::node_metrics(Arc::clone(&self.cache), context)
    }

    fn server_version(&self, context: &ContextId) -> BoxFuture<QueryResult<String>> {
        cluster_info::server_version(Arc::clone(&self.cache), context)
    }

    esync_kube_methods!();

    // Wave 13 (13a): Gateway API and admission reads.
    fn gateway_kinds(&self, context: &ContextId) -> BoxFuture<QueryResult<Vec<GatewayKindState>>> {
        gateway::presence(Arc::clone(&self.cache), context)
    }

    fn list_gateway(
        &self,
        context: &ContextId,
        kind: GatewayKind,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<GatewayRow>>> {
        gateway::list(Arc::clone(&self.cache), context, kind, scope)
    }

    fn get_gateway(
        &self,
        context: &ContextId,
        kind: GatewayKind,
        namespace: Option<&str>,
        name: &str,
    ) -> BoxFuture<QueryResult<GatewayDetail>> {
        gateway::detail(Arc::clone(&self.cache), context, kind, namespace, name)
    }

    fn service_routes(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> BoxFuture<QueryResult<Vec<ServiceRoute>>> {
        gateway::routes_of_service(Arc::clone(&self.cache), context, namespace, name)
    }

    fn admission_kinds(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<AdmissionKindState>>> {
        admission::presence(Arc::clone(&self.cache), context)
    }

    fn list_admission(
        &self,
        context: &ContextId,
        kind: AdmissionKind,
    ) -> BoxFuture<QueryResult<Vec<AdmissionRow>>> {
        admission::list(Arc::clone(&self.cache), context, kind)
    }

    fn get_admission(
        &self,
        context: &ContextId,
        kind: AdmissionKind,
        name: &str,
    ) -> BoxFuture<QueryResult<AdmissionDetail>> {
        admission::detail(Arc::clone(&self.cache), context, kind, name)
    }

    // IR-1 to IR-3 (Wave 8): not wired to KubeCortex yet. Explicit, so a later wiring replaces them.
    fn workload_config(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<WorkloadConfig>>> {
        crate::backend::not_wired()
    }

    fn certificates(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<CertificateStatus>>> {
        crate::backend::not_wired()
    }

    fn pod_metrics(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<PodUsage>>> {
        crate::backend::not_wired()
    }

    fn prometheus_discover(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::PrometheusCandidate>>> {
        prometheus::discover(Arc::clone(&self.cache), context)
    }

    fn prometheus_check(
        &self,
        context: &ContextId,
        endpoint: kubecortex_core::PrometheusEndpoint,
    ) -> BoxFuture<QueryResult<crate::metrics::SourceCheck>> {
        if endpoint.transport == kubecortex_core::MetricsTransport::External {
            return prometheus_external::check(Arc::clone(&self.external), context, &endpoint);
        }
        prometheus::check(
            Arc::clone(&self.cache),
            Arc::clone(&self.clock),
            Arc::clone(&self.prom_forwards),
            context,
            endpoint,
        )
    }

    fn prometheus_probe(
        &self,
        context: &ContextId,
        endpoint: kubecortex_core::PrometheusEndpoint,
        queries: Vec<kubecortex_core::MetricQuery>,
    ) -> BoxFuture<QueryResult<crate::metrics::ProbeVerdict>> {
        if endpoint.transport == kubecortex_core::MetricsTransport::External {
            return prometheus_external::probe(
                Arc::clone(&self.external),
                context,
                &endpoint,
                queries,
            );
        }
        prometheus::probe(
            Arc::clone(&self.cache),
            Arc::clone(&self.clock),
            Arc::clone(&self.prom_forwards),
            context,
            endpoint,
            queries,
        )
    }

    fn prometheus_query_range(
        &self,
        context: &ContextId,
        endpoint: kubecortex_core::PrometheusEndpoint,
        query: kubecortex_core::MetricQuery,
        target: kubecortex_core::MetricTarget,
        range: kubecortex_core::MetricRange,
    ) -> BoxFuture<QueryResult<crate::metrics::RangeReply>> {
        if endpoint.transport == kubecortex_core::MetricsTransport::External {
            return prometheus_external::query_range(
                Arc::clone(&self.external),
                Arc::clone(&self.clock),
                context,
                &endpoint,
                prometheus::RangeAsk {
                    query,
                    target,
                    range,
                },
            );
        }
        prometheus::query_range(
            Arc::clone(&self.cache),
            Arc::clone(&self.clock),
            Arc::clone(&self.prom_forwards),
            context,
            endpoint,
            prometheus::RangeAsk {
                query,
                target,
                range,
            },
        )
    }

    fn prometheus_test_external(
        &self,
        context: &ContextId,
        external: kubecortex_core::ExternalPrometheus,
        typed: Option<crate::ExternalSecret>,
    ) -> BoxFuture<QueryResult<kubecortex_core::ExternalTest>> {
        let test = prometheus_external::test(
            Arc::clone(&self.external),
            context,
            external,
            typed,
            crate::TAB_QUERIES.to_vec(),
        );
        Box::pin(async move { reads::read_value(test.await) })
    }

    fn pod_usage_now(&self, pod: &ObjectRef) -> BoxFuture<QueryResult<PodUsage>> {
        prometheus::pod_usage_now(Arc::clone(&self.cache), pod)
    }

    fn workload_pods(
        &self,
        workload: &ObjectRef,
    ) -> BoxFuture<QueryResult<kubecortex_core::WorkloadResolution>> {
        workload_owners::workload_pods(Arc::clone(&self.cache), workload)
    }

    fn pvc_facts(&self, claim: &ObjectRef) -> BoxFuture<QueryResult<kubecortex_core::PvcFacts>> {
        workload_owners::pvc_facts(Arc::clone(&self.cache), claim)
    }

    fn pod_controllers(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<PodController>>> {
        problem_reads::pod_controllers(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn references(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ReferenceCheck>>> {
        references::cluster_references(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn service_proxy(
        &self,
        service: &ObjectRef,
        port: String,
    ) -> BoxFuture<QueryResult<crate::live::ProxyAnswer>> {
        path_reads::service_proxy(Arc::clone(&self.cache), service.clone(), port)
    }

    fn path_inputs(
        &self,
        subject: &ObjectRef,
        source: Option<String>,
    ) -> BoxFuture<QueryResult<crate::path::PathInputs>> {
        path_reads::path_inputs(
            Arc::clone(&self.cache),
            subject.context.clone(),
            subject.clone(),
            source,
        )
    }

    fn object_snapshots(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<(ObjectRef, serde_json::Value)>>> {
        snapshots::object_snapshots(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn deleting(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::DeletingObject>>> {
        problem_reads::deleting(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn load_balancers(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ServiceLoadBalancer>>> {
        problem_reads::load_balancers(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn volumes(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::VolumeState>>> {
        problem_reads::volumes(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn budgets(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::BudgetState>>> {
        problem_reads::budgets(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn check_inputs(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<kubecortex_core::CheckInputs>> {
        check_reads::check_inputs(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn vulnerability_reads(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<kubecortex_core::VulnRead>> {
        insights_reads::vulnerability_reads(Arc::clone(&self.cache), context)
    }

    fn vulnerability_report(
        &self,
        context: &ContextId,
        report: kubecortex_core::ReportKey,
    ) -> BoxFuture<QueryResult<kubecortex_core::ReportDetail>> {
        insights_reads::vulnerability_report(Arc::clone(&self.cache), context, report)
    }

    fn cost_allocations(
        &self,
        context: &ContextId,
        window: kubecortex_core::CostWindow,
        group: kubecortex_core::CostGroup,
    ) -> BoxFuture<QueryResult<kubecortex_core::CostReply>> {
        cost_reads::cost_allocations(Arc::clone(&self.cache), context, window, group)
    }

    fn tls_certificates(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<kubecortex_core::TlsSecrets>> {
        tls_reads::tls_certificates(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn rbac_objects(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<kubecortex_core::RbacObjects>> {
        rbac_reads::rbac_objects(Arc::clone(&self.cache), context.clone())
    }

    fn rules_review(
        &self,
        context: &ContextId,
        namespace: String,
    ) -> BoxFuture<QueryResult<kubecortex_core::RulesReview>> {
        rbac_reads::rules_review(Arc::clone(&self.cache), context.clone(), namespace)
    }

    fn self_identity(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<kubecortex_core::Identity>> {
        rbac_reads::identity(Arc::clone(&self.cache), context.clone())
    }

    fn release_hooks(
        &self,
        release: &kubecortex_core::ReleaseRef,
        revision: i64,
    ) -> BoxFuture<QueryResult<kubecortex_core::ReleaseHooks>> {
        helm::release_hooks(Arc::clone(&self.cache), release, revision)
    }

    fn helm_manifests(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::ReleaseObjects>>> {
        helm::helm_manifests(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn kubelet_versions(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::NodeKubelet>>> {
        kubelets::kubelet_versions(Arc::clone(&self.cache), context.clone())
    }

    fn api_services(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ApiServiceState>>> {
        problem_reads::api_services(Arc::clone(&self.cache), context.clone())
    }

    fn operator_conditions(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::OperatorCondition>>> {
        problem_reads::operator_conditions(Arc::clone(&self.cache), context.clone(), scope)
    }

    fn replace_dry_run(
        &self,
        target: &ObjectRef,
        yaml: &str,
        resource_version: &str,
    ) -> BoxFuture<Result<ReplacePreview, QueryError>> {
        replace::replace_dry_run(Arc::clone(&self.cache), target, yaml, resource_version)
    }

    fn replace(
        &self,
        target: &ObjectRef,
        yaml: &str,
        resource_version: &str,
    ) -> BoxFuture<ReplaceOutcome> {
        replace::replace(Arc::clone(&self.cache), target, yaml, resource_version)
    }

    fn exec(&self, request: ExecRequest, io: TermIo) -> BoxFuture<Result<(), QueryError>> {
        terminal_exec::exec(Arc::clone(&self.cache), request, io)
    }

    fn create_node_shell_pod(
        &self,
        spec: &NodeShellSpec,
        dry_run: bool,
    ) -> BoxFuture<Result<DryRun, QueryError>> {
        node_shell::create_node_shell_pod(
            Arc::clone(&self.cache),
            &self.created_shells,
            spec,
            dry_run,
        )
    }

    fn delete_node_shell_pod(&self, pod: &ObjectRef) -> BoxFuture<Result<(), QueryError>> {
        node_shell::delete_node_shell_pod(Arc::clone(&self.cache), &self.created_shells, pod)
    }

    fn list_node_shell_pods(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<NodeShellPod>>> {
        node_shell::list_node_shell_pods(Arc::clone(&self.cache), context)
    }

    fn forward_pods(
        &self,
        target: &ObjectRef,
        remote_port: u16,
    ) -> BoxFuture<Result<Vec<crate::ForwardPod>, QueryError>> {
        forwards::forward_pods(Arc::clone(&self.cache), target, remote_port)
    }

    fn port_forward(
        &self,
        pod: &ObjectRef,
        remote_port: u16,
        stream: crate::ForwardStream,
    ) -> BoxFuture<Result<(), QueryError>> {
        forwards::port_forward(Arc::clone(&self.cache), pod, remote_port, stream)
    }
}
