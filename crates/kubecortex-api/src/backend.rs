//! The one seam between `kubecortex-api` and a cluster (rule C3). The KubeCortex implementation talks to
//! real API servers; the fixture implementation replays recorded fictional data for tests.
//!
//! A backend only reports what happened. It never decides freshness: [`WatchSink`] stamps every
//! value with the injected clock, so live, stale and snapshot are worked out in one place
//! (rule A2).

use crate::apply::{ReplaceOutcome, ReplacePreview};
use crate::logs::{LogRequest, LogSink};
use crate::metrics::{ProbeVerdict, RangeReply, SourceCheck};
use crate::node_shell::NodeShellSpec;
use crate::reveal::RevealCheck;
use crate::terminal::{ExecRequest, TermIo};
use kubecortex_core::{
    Action, ActionOutcome, AdmissionDetail, AdmissionKind, AdmissionKindState, AdmissionRow,
    ApiGroupKinds, CertificateStatus, Clock, ContextId, ContextInfo, CrdKind, CustomList,
    CustomObject, DeploymentRow, DryRun, EventRow, Freshness, GatedPatchTarget, GatewayDetail,
    GatewayKind, GatewayKindState, GatewayRow, HelmBlock, HelmInfo, HelmOp, KindDetail, KindRow,
    LogLine, NamespaceRow, NodeRow, NodeShellPod, NodeUsage, ObjectRef, OperatorStatus,
    PlanChanges, PodController, PodDetail, PodRow, PodUsage, QueryError, QueryResult, ReadScope,
    ReleaseDetail, ReleaseDiff, ReleaseList, ReleaseRef, ReleaseRow, ResourceKind, ResultScope,
    SecretRow, SecretValue, ServiceRoute, Snapshot, TopologyInputs, WorkloadConfig,
};
use kubecortex_core::{
    MetricQuery, MetricRange, MetricTarget, PrometheusCandidate, PrometheusEndpoint,
};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// A boxed, sendable future. Watches and streams return the default `()`; one-shot requests
/// return their answer.
pub type BoxFuture<T = ()> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Wakes the UI when new data arrives (rule D2). The app passes egui's `request_repaint`; tests
/// pass a counter. `kubecortex-api` never depends on egui.
pub type Repaint = Arc<dyn Fn() + Send + Sync>;

/// A failure that is not about one cluster request: the kubeconfig itself.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackendError {
    /// No kubeconfig file was found where `KUBECONFIG` or the default path points.
    #[error(
        "no kubeconfig found; looked in {looked_in:?}. Set KUBECONFIG or create ~/.kube/config"
    )]
    NoKubeconfig {
        /// The paths that were checked.
        looked_in: Vec<PathBuf>,
    },
    /// A kubeconfig file could not be read or parsed.
    #[error("could not read kubeconfig {path}: {message}")]
    Kubeconfig {
        /// The file.
        path: PathBuf,
        /// What went wrong, with no secrets (rule D7).
        message: String,
    },
}

/// A cluster backend (rule C3).
///
/// Watches run until the returned future ends or is dropped. Dropping it must stop the watch
/// promptly and leave nothing running (rule D4).
pub trait ClusterBackend: Send + Sync + 'static {
    /// Lists contexts from the kubeconfig files. Reads files and contacts no cluster (rule D6).
    /// Blocking: `kubecortex-api` calls it on a background thread, never the UI thread (rule D1).
    ///
    /// # Errors
    ///
    /// [`BackendError`] when no kubeconfig is found or one cannot be parsed.
    fn list_contexts(&self) -> Result<Vec<ContextInfo>, BackendError>;

    /// Watches the namespaces of `context`, reporting through `sink`.
    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture;

    /// Watches the pods of `context` in `scope`, reporting through `sink`.
    fn watch_pods(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture;

    /// Watches the deployments of `context` in `scope`, reporting through `sink`. Each row
    /// carries its conditions and a rollout state worked out with
    /// `RolloutState::from_conditions`.
    fn watch_deployments(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<DeploymentRow>,
    ) -> BoxFuture;

    /// Watches the nodes of `context` (cluster-scoped), reporting through `sink`. Each row's
    /// readiness and pressures are worked out with `NodeReady::from_conditions` and
    /// `NodePressure::active`.
    fn watch_nodes(&self, context: ContextId, sink: WatchSink<NodeRow>) -> BoxFuture;

    /// Reads `target`, then asks the server for a dry run of `action` on it, and returns the
    /// object's resource version together with the dry run's result (rules A4, A5). The version
    /// is the one the dry run saw, so a later [`ClusterBackend::execute`] can bind to it.
    ///
    /// A failure to read the object or to reach the server is the `Err`; a server that refuses
    /// the dry run is `Ok` with [`DryRun::Rejected`]. A dry run the server does not offer is
    /// [`DryRun::NotOffered`], and the gate then refuses an action that must be dry-run.
    ///
    /// For [`Action::DrainNode`] the dry run is the whole drain previewed: the cordon patch and
    /// one eviction per evictable pod, each sent with `dryRun`. An `Accepted` summary says how
    /// many pods would be evicted, how many a budget would block and how many are skipped.
    fn prepare(
        &self,
        action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>>;

    /// Sends the real call with a `resourceVersion` precondition, so an object that changed
    /// since `prepare` ends as [`ActionOutcome::Conflict`], never as a silent retry (rule A5).
    /// `Api::confirm` is the only caller, and only after its gate passed.
    ///
    /// For [`Action::DrainNode`] the version binds the cordon only; the evictions that follow
    /// act on the pods on the node at that moment. Anything not evicted is reported as
    /// [`ActionOutcome::Partial`], never as `Done`.
    fn execute(
        &self,
        action: &Action,
        target: &ObjectRef,
        resource_version: &str,
    ) -> BoxFuture<ActionOutcome>;

    /// Reads one pod with its detail. `Api` stamps the result as a snapshot taken when the read
    /// finished (rule A2); a backend does not decide freshness, so whatever freshness it sets
    /// here is replaced.
    fn get_pod(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>>;

    /// Reads one object as YAML with `managedFields` removed and every other field kept
    /// (rule A9). Stamped by `Api` like [`ClusterBackend::get_pod`].
    fn get_yaml(&self, target: &ObjectRef) -> BoxFuture<QueryResult<String>>;

    /// Watches events in `scope`. With `involved`, only events about that object.
    fn watch_events(
        &self,
        context: ContextId,
        scope: ReadScope,
        involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture;

    /// Streams a pod's log lines into `sink` until the stream ends or the future is dropped.
    /// Dropping must close the server connection (rule D4).
    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture;

    /// Reads the last `lines` lines of one pod's logs, once, without following. `target` must be
    /// a pod; any other kind is `Unsupported`. The text has control characters removed (rule
    /// D5). The assistant is the only caller (Wave 7), and it masks credentials itself before
    /// anything is sent (rule D7); a backend returns the lines as the cluster gave them. As with
    /// `get_pod`, `Api` decides freshness: the value says snapshot.
    ///
    /// The default is `Unsupported`, so a backend that cannot read a tail says so (rule A1)
    /// rather than returning no lines.
    fn log_tail(
        &self,
        _target: &ObjectRef,
        _container: Option<String>,
        _lines: u32,
    ) -> BoxFuture<QueryResult<Vec<LogLine>>> {
        Box::pin(async {
            QueryResult::Unsupported {
                reason: "this backend cannot read a log tail".to_owned(),
            }
        })
    }

    /// Watches the objects of one `kind` in `scope`, reporting rows through `sink`, cells in
    /// `KindList::columns` order with every tone set (rule C5). `kind` is one of the kinds of a
    /// `KindList`; any other kind is reported through `sink.unsupported`. Cluster-scoped kinds
    /// ignore `scope`.
    ///
    /// The frozen spec passed a `KindList` here, but Roles is two watches (`RoleBinding` and
    /// `ClusterRoleBinding`) and one sink cannot carry both, so `Api::watch_kind` opens one
    /// watch per kind and merges them (see `docs/plans/wave-4.md`, "Step 0 as built").
    fn watch_kind(
        &self,
        context: ContextId,
        kind: ResourceKind,
        scope: ReadScope,
        sink: WatchSink<KindRow>,
    ) -> BoxFuture;

    /// Reads one object of a `KindList` kind with its detail panel. Stamped as a snapshot by
    /// `Api`, like [`ClusterBackend::get_pod`].
    fn get_kind_detail(&self, target: &ObjectRef) -> BoxFuture<QueryResult<KindDetail>>;

    /// Reads one object in full, as a pane's folding sections (Wave 25). No Secret value (D7).
    fn object_details(
        &self,
        _target: &kubecortex_core::DetailsTarget,
    ) -> BoxFuture<QueryResult<kubecortex_core::ObjectDetails>> {
        not_wired()
    }

    /// Watches secrets in `scope`. Rows hold key names and sizes, never values (rule D7).
    fn watch_secrets(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<SecretRow>,
    ) -> BoxFuture;

    /// Reads one secret's metadata: names, sizes and type, never values (rule D7).
    fn get_secret(&self, target: &ObjectRef) -> BoxFuture<QueryResult<SecretRow>>;

    /// Wave 40, the saved history: every secret's key names and sizes in `scope`, never values
    /// (rule D7). The default is `Unsupported`.
    fn secret_rows(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<SecretRow>>> {
        not_wired()
    }

    /// Wave 40, Compare: two secrets key by key. The values are compared where they are read and
    /// only names, sizes and a verdict per key come back (rule D7). The default is `Unsupported`.
    fn compare_secrets(
        &self,
        _a: &ObjectRef,
        _b: &ObjectRef,
    ) -> BoxFuture<QueryResult<kubecortex_core::compare::SecretComparison>> {
        not_wired()
    }

    /// Reads a secret's resource version, whether `key` exists and its size, and asks the server
    /// (a `SelfSubjectAccessReview` for `get secrets` in the namespace) whether the user may
    /// read it. Reads no value. A missing key or secret is the `Err`.
    fn prepare_reveal(
        &self,
        target: &ObjectRef,
        key: &str,
    ) -> BoxFuture<Result<RevealCheck, QueryError>>;

    /// Reads the value of one key. The secret must still be at `resource_version`; if not, the
    /// error is [`kubecortex_core::QueryErrorKind::Conflict`] and the newer value is not returned
    /// (rule A5). `Api::reveal` is the only caller, and only after its gate passed. The value
    /// never appears in an error or a tracing field (rule D7).
    fn reveal_secret_key(
        &self,
        target: &ObjectRef,
        key: &str,
        resource_version: &str,
    ) -> BoxFuture<Result<SecretValue, QueryError>>;

    /// Discovers the custom resource kinds `context` serves, grouped by API group, each marked
    /// listable or forbidden. Runs once per context open.
    fn discover(&self, context: &ContextId) -> BoxFuture<QueryResult<Vec<ApiGroupKinds>>>;

    /// Watches the instances of one custom kind in `scope`. Each report is a one-element list:
    /// the [`CustomList`] with its columns and rows.
    fn watch_custom(
        &self,
        context: ContextId,
        crd: CrdKind,
        scope: ReadScope,
        sink: WatchSink<CustomList>,
    ) -> BoxFuture;

    /// Reads node usage from `metrics.k8s.io`, quantities parsed exactly. A cluster without a
    /// metrics server answers `Unsupported { reason: "no metrics server" }`, never zero usage.
    fn node_metrics(&self, context: &ContextId) -> BoxFuture<QueryResult<Vec<NodeUsage>>>;

    /// Wave 37, the History recorder: the full objects of the recorded kinds (`spec`, `status`,
    /// `managedFields`; never Secrets) and the context's Warning events, as one list. Partial
    /// when a kind could not be listed, naming it. The default is `Unsupported`.
    fn object_snapshots(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<(ObjectRef, serde_json::Value)>>> {
        not_wired()
    }

    /// Reads the API server's version, for example `v1.34.2`.
    fn server_version(&self, context: &ContextId) -> BoxFuture<QueryResult<String>>;

    /// IR-1 (Wave 8): workload specs the rows lack (replicas, whether a `PodDisruptionBudget`
    /// selects the pods, containers without a limit). For the risky-config routine. The default
    /// is `Unsupported`, never an empty list (rule A1).
    fn workload_config(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<WorkloadConfig>>> {
        not_wired()
    }

    /// IR-1 (Wave 8): cert-manager `Certificate.status.notAfter`. A cluster without cert-manager
    /// answers `Unsupported { reason: "cert-manager not installed" }`. Default: `Unsupported`.
    fn certificates(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<CertificateStatus>>> {
        not_wired()
    }

    /// IR-2 (Wave 8): pod usage from `metrics.k8s.io`, for memory baselines and the OOM
    /// incident's peak. A cluster without a metrics server answers `Unsupported`, never zero.
    /// Default: `Unsupported`.
    fn pod_metrics(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<PodUsage>>> {
        not_wired()
    }

    /// IR-5 (Wave 37): each Deployment's, `StatefulSet`'s, `DaemonSet`'s, bare pod's and Ingress's
    /// `ConfigMap`, Secret (by name only), `ServiceAccount` and Service references, and whether
    /// the target exists. A refused read is `Unknown`, never `Missing`. Default: `Unsupported`.
    fn references(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ReferenceCheck>>> {
        not_wired()
    }

    /// IR-9 (Wave 38): the facts the Path tab works a path out from for a Service or an Ingress:
    /// the Service, its `EndpointSlices` and pods, the namespace's `NetworkPolicies`, the policy kinds
    /// served that the app does not read, the Ingress, and the pods of the chosen `source` (a key
    /// from the sources the last read offered). Each fact is a value or the reason it was not read.
    /// Sends nothing to any pod or host. Default: `Unsupported`.
    fn path_inputs(
        &self,
        _subject: &ObjectRef,
        _source: Option<String>,
    ) -> BoxFuture<QueryResult<crate::path::PathInputs>> {
        not_wired()
    }

    /// IR-10 (Wave 38): one GET of `/` through the API server's service proxy to `service` and
    /// `port` (a number or a port name), for the Path tab's live check, run only when the user
    /// presses its button. A `Status` object from the API server is an error (403 is `Forbidden`);
    /// what the Service answers, any status, is a value. No pod is created. Default: `Unsupported`.
    fn service_proxy(
        &self,
        _service: &ObjectRef,
        _port: String,
    ) -> BoxFuture<QueryResult<crate::live::ProxyAnswer>> {
        not_wired()
    }

    /// IR-6 (Wave 37): every object with `metadata.deletionTimestamp` set and its finalizer names,
    /// for the stuck-deleting detector. Default: `Unsupported`.
    fn deleting(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::DeletingObject>>> {
        not_wired()
    }

    /// IR-7 (Wave 37): `LoadBalancer` Services and whether `status.loadBalancer.ingress` holds an
    /// address. Default: `Unsupported`.
    fn load_balancers(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ServiceLoadBalancer>>> {
        not_wired()
    }

    /// IR-7 (Wave 37): `PersistentVolume` and `PersistentVolumeClaim` phases. Default:
    /// `Unsupported`.
    fn volumes(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::VolumeState>>> {
        not_wired()
    }

    /// IR-8 (Wave 37): `PodDisruptionBudget` `disruptionsAllowed` and when it became zero.
    /// Default: `Unsupported`.
    fn budgets(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::BudgetState>>> {
        not_wired()
    }

    /// IR-8 (Wave 37): false `Ready`-style conditions on operator custom resources. Default:
    /// `Unsupported`.
    fn operator_conditions(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::OperatorCondition>>> {
        not_wired()
    }

    /// Wave 37: `APIService`s whose `Available` condition is False. Default: `Unsupported`.
    fn api_services(
        &self,
        _context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ApiServiceState>>> {
        not_wired()
    }

    /// IR-11 (Wave 39): the `apiVersion`, kind and name of every object in the stored manifest of
    /// each Helm release's newest revision, for the Upgrade check. Nothing else of a manifest is
    /// returned. A release whose manifest cannot be read is named in the result's `Partial`
    /// scope, never skipped. Default: `Unsupported`.
    fn helm_manifests(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::ReleaseObjects>>> {
        not_wired()
    }

    /// IR-13 (Wave 39): the facts the Best practice checks run on: each Deployment's,
    /// `StatefulSet`'s and `DaemonSet`'s pod template (only the fields the checks name) and the
    /// disruption budgets' selectors. A kind that cannot be listed is named in a `Partial` scope;
    /// an unreadable budget list is carried in the value and makes only that check unsupported.
    /// Default: `Unsupported`.
    fn check_inputs(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<kubecortex_core::CheckInputs>> {
        not_wired()
    }

    /// IR-14 (Wave 39): the hooks Helm stored with revision `revision` of `release` (name, kind,
    /// events, weight, delete policies, last run). Only those fields leave the stored document: no
    /// hook manifest, values or notes. A revision that is not stored or cannot be read is an error
    /// naming it. Default: `Unsupported`.
    fn release_hooks(
        &self,
        _release: &ReleaseRef,
        _revision: i64,
    ) -> BoxFuture<QueryResult<kubecortex_core::ReleaseHooks>> {
        not_wired()
    }

    /// IR-15 (Wave 39b): the decoded `tls.crt` of every Secret of type `kubernetes.io/tls` in
    /// `scope`, for the Certificates view. The list asks the server for that type only, and the
    /// answer is reduced to `tls.crt` as it is decoded: `tls.key` (which the API server sends in
    /// the same object) and every other key are skipped, never held, logged or returned. A list
    /// the user may not read is an error naming it (rule A1), never an empty list. Default:
    /// `Unsupported`.
    fn tls_certificates(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<kubecortex_core::TlsSecrets>> {
        not_wired()
    }

    /// IR-W40-INS-1 (Wave 40, Vulnerabilities): Trivy Operator's `VulnerabilityReport` summaries
    /// joined to the containers running now. Looks for the CRD `vulnerabilityreports.
    /// aquasecurity.github.io` first (absent is [`kubecortex_core::VulnRead::NotInstalled`], a
    /// refused list is `NotReadable`), then lists the reports reading only their summaries (the
    /// findings array is skipped unparsed) and the pods' running containers reduced to workload,
    /// image and digest (no environment, command or volume). Default: `Unsupported`.
    fn vulnerability_reads(
        &self,
        _context: &ContextId,
    ) -> BoxFuture<QueryResult<kubecortex_core::VulnRead>> {
        not_wired()
    }

    /// IR-W40-INS-2 (Wave 40): one full `VulnerabilityReport`, read when its pane is opened: the
    /// Critical and High findings with installed and fixed versions. Default: `Unsupported`.
    fn vulnerability_report(
        &self,
        _context: &ContextId,
        _report: kubecortex_core::ReportKey,
    ) -> BoxFuture<QueryResult<kubecortex_core::ReportDetail>> {
        not_wired()
    }

    /// IR-W40-INS-3 (Wave 40, Cost): `OpenCost`'s allocation for `window` grouped by `group`,
    /// through the API server's service proxy (the Service labelled
    /// `app.kubernetes.io/name=opencost`, port 9003). The answer says how the source answered
    /// (not installed, forbidden with a `SelfSubjectAccessReview`, no data, reachable,
    /// unreachable); money is parsed into integer cents at the boundary. Default: `Unsupported`.
    fn cost_allocations(
        &self,
        _context: &ContextId,
        _window: kubecortex_core::CostWindow,
        _group: kubecortex_core::CostGroup,
    ) -> BoxFuture<QueryResult<kubecortex_core::CostReply>> {
        not_wired()
    }

    /// IR-16 (Wave 40, Permissions): the Roles, `ClusterRoles`, `RoleBindings`,
    /// `ClusterRoleBindings` and `ServiceAccounts` of the cluster, once. A list that cannot be read
    /// is named in `unread` and in a `Partial` scope; when neither binding list can be read the
    /// answer is an error that keeps its kind (403 is `Forbidden`), never an empty list (rule A1).
    /// Default: `Unsupported`.
    fn rbac_objects(
        &self,
        _context: &ContextId,
    ) -> BoxFuture<QueryResult<kubecortex_core::RbacObjects>> {
        not_wired()
    }

    /// IR-16: `SelfSubjectRulesReview` for the current user in `namespace`, with the server's
    /// `incomplete` and `evaluationError`. Default: `Unsupported`.
    fn rules_review(
        &self,
        _context: &ContextId,
        _namespace: String,
    ) -> BoxFuture<QueryResult<kubecortex_core::RulesReview>> {
        not_wired()
    }

    /// IR-16: `SelfSubjectReview`, who the API server says the current user is (name and groups;
    /// a server before Kubernetes 1.28 answers `NotServed`). Default: `Unsupported`.
    fn self_identity(
        &self,
        _context: &ContextId,
    ) -> BoxFuture<QueryResult<kubecortex_core::Identity>> {
        not_wired()
    }

    /// IR-12 (Wave 39): each node's reported kubelet version, for the Upgrade check's skew.
    /// Default: `Unsupported`.
    fn kubelet_versions(
        &self,
        _context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::NodeKubelet>>> {
        not_wired()
    }

    /// IR-3 (Wave 8): each pod's controlling workload, resolved through its `ReplicaSet`, for
    /// grouping findings. An unresolved chain is `workload: None`, never guessed from names.
    /// Default: `Unsupported`.
    fn pod_controllers(
        &self,
        _context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<PodController>>> {
        not_wired()
    }

    /// Wave 16 (interface request 2026-12-01): one named metric over a range from the context's
    /// in-cluster Prometheus, reached as `endpoint.transport` says. Takes a [`MetricQuery`], never
    /// a `PromQL` string (the query comes from `metrics::promql`). Partial answers carry one
    /// `missing` line per gap (non-finite or unreadable samples, series beyond eight, warnings).
    /// Default: `Unsupported` (rule A1).
    fn prometheus_query_range(
        &self,
        _context: &ContextId,
        _endpoint: PrometheusEndpoint,
        _query: MetricQuery,
        _target: MetricTarget,
        _range: MetricRange,
    ) -> BoxFuture<QueryResult<RangeReply>> {
        not_wired()
    }

    /// Wave 16 (interface request 2026-12-01): the capability probe (`metrics::probe_promql`) for
    /// `queries`, run once per source and cached by the caller: which required series are
    /// missing. Default: `Unsupported` (rule A1).
    fn prometheus_probe(
        &self,
        _context: &ContextId,
        _endpoint: PrometheusEndpoint,
        _queries: Vec<MetricQuery>,
    ) -> BoxFuture<QueryResult<ProbeVerdict>> {
        not_wired()
    }

    /// Wave 16 phase 1 (interface request 2026-12-01): every Service in the context that looks
    /// like a Prometheus query API. Listing Services forbidden or failed is an error, never an
    /// empty list (rule A1). Default: `Unsupported`.
    fn prometheus_discover(
        &self,
        _context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<PrometheusCandidate>>> {
        not_wired()
    }

    /// Wave 16 phase 1 (interface request 2026-12-01): asks `endpoint` for its build
    /// information the way `endpoint.transport` says. A proxy that is forbidden or cannot reach
    /// the pod also asks a `SelfSubjectAccessReview` for `pods/portforward`, so the state says
    /// whether port-forward may be offered. Refused API server credentials are
    /// `QueryErrorKind::AuthExpired`. Default: `Unsupported`.
    fn prometheus_check(
        &self,
        _context: &ContextId,
        _endpoint: PrometheusEndpoint,
    ) -> BoxFuture<QueryResult<SourceCheck>> {
        not_wired()
    }

    /// Wave 36: the External URL Test button. Asks `external` for its build information (or, when
    /// that is not served, a trivial query) and probes the exporters' series, with `typed` as the
    /// secret when the user just entered one and the keychain's item when not. Writes nothing.
    /// While Offline is on nothing is sent. Default: `Unsupported`.
    fn prometheus_test_external(
        &self,
        _context: &ContextId,
        _external: kubecortex_core::ExternalPrometheus,
        _typed: Option<crate::ExternalSecret>,
    ) -> BoxFuture<QueryResult<kubecortex_core::ExternalTest>> {
        not_wired()
    }

    /// Wave 16 phase 1 (interface request 2026-12-01): one pod's usage from `metrics.k8s.io`,
    /// for the Metrics tab's "Now". No metrics server is `Unsupported { reason: "no metrics
    /// server" }`, never zero. Default: `Unsupported`.
    fn pod_usage_now(&self, _pod: &ObjectRef) -> BoxFuture<QueryResult<PodUsage>> {
        not_wired()
    }

    /// Wave 17 (interface request 2026-12-01): a `Deployment`'s, `StatefulSet`'s or `DaemonSet`'s
    /// owners and current pods, resolved through owner references by controller uid (a
    /// `Deployment`'s `ReplicaSet`s, including ones scaled to zero), never by name. Default:
    /// `Unsupported`.
    fn workload_pods(
        &self,
        _workload: &ObjectRef,
    ) -> BoxFuture<QueryResult<kubecortex_core::WorkloadResolution>> {
        not_wired()
    }

    /// Wave 17 (interface request 2026-12-01): a `PersistentVolumeClaim`'s phase, requested
    /// size and bound volume, for its Metrics tab. Default: `Unsupported`.
    fn pvc_facts(&self, _claim: &ObjectRef) -> BoxFuture<QueryResult<kubecortex_core::PvcFacts>> {
        not_wired()
    }

    delivery_trait_methods!();

    /// Wave 10: whether each operator family (Argo CD, Flux, Argo Rollouts) is installed and
    /// readable, one entry per [`kubecortex_core::OperatorFamily`], in `OperatorFamily::ALL` order.
    /// Default: `Unsupported` (rule A1).
    fn operator_presence(
        &self,
        _context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<OperatorStatus>>> {
        not_wired()
    }

    scaling_trait_methods!();

    crate::ops::op_trait_methods!();

    /// Wave 10: watches the instances of one custom kind as raw objects (metadata, spec,
    /// status), through one generic watch. Each report is the full list. Default: the sink is
    /// told `Unsupported { "not wired yet" }`.
    fn watch_objects(
        &self,
        _context: ContextId,
        _crd: CrdKind,
        _scope: ReadScope,
        sink: WatchSink<CustomObject>,
    ) -> BoxFuture {
        Box::pin(async move { sink.unsupported("not wired yet") })
    }

    /// Wave 10: asks the server for a dry run (`dryRun=All`) of the JSON merge `patch` on
    /// `target`, with `resource_version` as the precondition (the version the user was shown).
    /// A server that refuses it, a stale version included, is `Ok` with [`DryRun::Rejected`];
    /// failing to reach the server is the `Err`. Changes nothing. Default: `NotOffered`, so the
    /// gate refuses.
    fn prepare_merge_patch(
        &self,
        _target: &GatedPatchTarget,
        _resource_version: &str,
        _patch: &serde_json::Value,
    ) -> BoxFuture<Result<DryRun, QueryError>> {
        Box::pin(async {
            Ok(DryRun::NotOffered {
                reason: "not wired yet".to_owned(),
            })
        })
    }

    /// Wave 10: sends the JSON merge `patch` on `target` for real, bound to `resource_version`
    /// (written into `metadata.resourceVersion` of the patch), as field manager `kubecortex`. A
    /// moved object is [`ActionOutcome::Conflict`], never retried (rule A5). `Api` calls it
    /// only after the gate passed. Default: `Cancelled`, nothing sent.
    fn gated_merge_patch(
        &self,
        _target: &GatedPatchTarget,
        _resource_version: &str,
        _patch: &serde_json::Value,
    ) -> BoxFuture<ActionOutcome> {
        Box::pin(async {
            ActionOutcome::Cancelled {
                reason: "not wired yet".to_owned(),
            }
        })
    }

    /// Wave 40: reads `target` and asks the server for a dry run (`dryRun=All`) of a workload
    /// action: a create of the Job for a trigger, a patch for the others. The preview carries the
    /// version the dry run saw, which the real call is bound to (rule A5). A server that refuses
    /// it is `Ok` with [`DryRun::Rejected`]; failing to reach it is the `Err`. Changes nothing.
    /// Default: not wired, an error.
    fn prepare_workload_action(
        &self,
        _action: &kubecortex_core::WorkloadAction,
        target: &GatedPatchTarget,
    ) -> BoxFuture<Result<crate::workload::WorkloadPreview, QueryError>> {
        let error = crate::workload::not_wired(target);
        Box::pin(async move { Err(error) })
    }

    /// Wave 40: runs a workload action for real, as field manager `kubecortex`, bound to
    /// `resource_version`. A moved object is [`ActionOutcome::Conflict`], never retried (rule
    /// A5). `Api` calls it only after the gate passed. Default: `Cancelled`, nothing sent.
    fn execute_workload_action(
        &self,
        _action: &kubecortex_core::WorkloadAction,
        _target: &GatedPatchTarget,
        _resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        Box::pin(async {
            ActionOutcome::Cancelled {
                reason: "not wired yet".to_owned(),
            }
        })
    }

    /// Reads `target` and asks the server for a strict dry run of replacing it with `yaml`, sent
    /// with `resource_version` as the precondition (the version the editor opened). Changes
    /// nothing. A server that refuses the dry run, including with a conflict, is `Ok` with
    /// [`DryRun::Rejected`] in the preview; a failure to read or reach the server is the `Err`.
    fn replace_dry_run(
        &self,
        target: &ObjectRef,
        yaml: &str,
        resource_version: &str,
    ) -> BoxFuture<Result<ReplacePreview, QueryError>>;

    /// Replaces `target` with `yaml`, as field manager `kubecortex`, with `resource_version` as the
    /// precondition. An object that moved is [`ReplaceOutcome::Conflict`] carrying the newer
    /// copy, never a retry (rule A5). `Api::apply` is the only caller, after its gate passed.
    /// The text never appears in an error or a tracing field (rule D7).
    fn replace(
        &self,
        target: &ObjectRef,
        yaml: &str,
        resource_version: &str,
    ) -> BoxFuture<ReplaceOutcome>;

    /// Runs a command in a container with a terminal until it ends or the future is dropped.
    /// Dropping must close the server connection (rule D4). Output and state go to `io.output`;
    /// input comes from `io.input`. An `Err` before any byte is a failure to start.
    fn exec(&self, request: ExecRequest, io: TermIo) -> BoxFuture<Result<(), QueryError>>;

    /// Creates the node-shell debug pod, or with `dry_run` only asks the server whether it would
    /// accept it. `Api::open_node_shell` is the only caller of the real create, after its gate
    /// passed.
    fn create_node_shell_pod(
        &self,
        spec: &NodeShellSpec,
        dry_run: bool,
    ) -> BoxFuture<Result<DryRun, QueryError>>;

    /// Deletes a node-shell debug pod.
    fn delete_node_shell_pod(&self, pod: &ObjectRef) -> BoxFuture<Result<(), QueryError>>;

    /// Lists the node-shell debug pods in `context` that this app created (by label).
    fn list_node_shell_pods(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<NodeShellPod>>>;

    /// Names the ready pods behind a pod or a service, so a forward can pick one and move to
    /// another when it goes away, with the port of each pod to connect to.
    ///
    /// `remote_port` is what the user asked for: for a pod it is the pod's port; for a service it
    /// is the service's `port`, resolved per pod to the pod's port through the service's
    /// `targetPort` (a number, a named container port, or the same number when absent). A service
    /// without that port is an error naming the ports it has, and a pod that lacks a named target
    /// port is left out (an error when that leaves no pod at all).
    fn forward_pods(
        &self,
        target: &ObjectRef,
        remote_port: u16,
    ) -> BoxFuture<Result<Vec<ForwardPod>, QueryError>>;

    /// Carries one local connection to `remote_port` of the pod `pod` until either side closes
    /// or the future is dropped. `remote_port` is the pod's port, as [`ForwardPod::port`] gives it.
    fn port_forward(
        &self,
        pod: &ObjectRef,
        remote_port: u16,
        stream: tokio::net::TcpStream,
    ) -> BoxFuture<Result<(), QueryError>>;

    /// Lists the Helm releases of `scope` from the storage Secrets labelled `owner=helm` of type
    /// `helm.sh/release.v1`, the highest revision of each (namespace, name), without a `helm`
    /// binary. A Secret that does not decode is listed from its name in
    /// [`ReleaseList::unreadable`], never dropped. When the cluster-wide list is forbidden the
    /// backend lists per namespace and answers `Partial { missing }` naming the forbidden ones;
    /// nothing readable is `Forbidden`. Helm storage has no watch, so `Api` stamps the answer as
    /// a snapshot (rule A2).
    fn list_releases(
        &self,
        context: &ContextId,
        scope: ReadScope,
    ) -> BoxFuture<QueryResult<ReleaseList>>;

    /// Reads one release's history and notes (newest revision first). Holds no values and no
    /// manifest (rule D7). A revision whose Secret does not decode is an entry with
    /// `readable: false`.
    fn get_release(&self, release: &ReleaseRef) -> BoxFuture<QueryResult<ReleaseDetail>>;

    /// Compares the rendered manifests of revisions `from` and `to`. A Secret object carries key
    /// names only and sensitive-looking values are redacted before they leave the backend
    /// (rule D7).
    fn get_release_diff(
        &self,
        release: &ReleaseRef,
        from: i64,
        to: i64,
    ) -> BoxFuture<QueryResult<ReleaseDiff>>;

    /// Reads the newest revision of one release again: `Ok(None)` when it has no revision Secret
    /// (gone). This is the re-read the run uses before and after Helm (rule A5). The plan did
    /// not name this method; `Api` needs "release is gone" without a `NotFound` error kind.
    fn release_now(
        &self,
        release: &ReleaseRef,
    ) -> BoxFuture<Result<Option<ReleaseRow>, QueryError>>;

    /// Works out, from the stored manifests, what `op` would change (the Helm dry run prints no
    /// diff). The plan did not name this method; raw manifests must not cross into `Api`.
    fn release_plan_changes(
        &self,
        release: &ReleaseRef,
        op: HelmOp,
    ) -> BoxFuture<Result<PlanChanges, QueryError>>;

    /// Asks the server (a `SelfSubjectAccessReview` for `get secrets` in the release's namespace)
    /// whether the user may read the release's values. Reads no value.
    fn values_permission(
        &self,
        release: &ReleaseRef,
    ) -> BoxFuture<Result<crate::reveal::RevealPermission, QueryError>>;

    /// Re-decodes one revision and returns the values the user supplied, as YAML. A missing or
    /// unreadable revision is [`kubecortex_core::QueryErrorKind::Conflict`]. `Api::reveal_values` is
    /// the only caller, after its gate passed. The value never appears in an error or a tracing
    /// field (rule D7).
    fn read_values(
        &self,
        release: &ReleaseRef,
        revision: i64,
    ) -> BoxFuture<Result<SecretValue, QueryError>>;

    /// Finds `helm` on PATH (looked up on every call) and reads `helm version --short`. Majors 3
    /// and 4 are supported; anything else is [`HelmBlock::NoHelm`] naming what was found.
    fn helm_info(&self) -> BoxFuture<Result<HelmInfo, HelmBlock>>;

    /// Runs `helm rollback` or `helm uninstall` with the dry-run flag for the installed major
    /// and returns what Helm said as the accepted summary (which names the mode used). Helm's
    /// stderr is the error's message, cut to 2 KiB, shown once and never logged (rule D7).
    fn helm_dry_run(
        &self,
        release: &ReleaseRef,
        op: HelmOp,
    ) -> BoxFuture<Result<String, QueryError>>;

    /// Runs the real `helm rollback` or `helm uninstall`. `Api::run_helm_op` is the only
    /// caller, after its gate and its re-read passed. Not cancelled when the ticket is dropped.
    fn helm_run(&self, release: &ReleaseRef, op: HelmOp) -> BoxFuture<Result<String, QueryError>>;

    /// Watches the Services, Ingresses, Deployments, `StatefulSets`, `DaemonSets` and `EndpointSlices`
    /// of `scope` and reports them merged as one [`TopologyInputs`] (a one-element list). The
    /// freshness is the least fresh of the six and the scope is `Partial { missing }` naming each
    /// kind that is forbidden, failing or still connecting. While any of the six has not
    /// answered, the value is one `TopologyInputs` holding only `pending` (the kinds not yet
    /// answered) and the scope names each as still connecting; `topology_view` turns that into
    /// `TopologyOutcome::Connecting`. Environment values are reduced to
    /// host and port and `valueFrom` is never resolved (rule D7).
    fn watch_topology_inputs(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<TopologyInputs>,
    ) -> BoxFuture;

    /// Wave 13 (13a): which Gateway API kinds (`gateway.networking.k8s.io`) the cluster serves, one
    /// entry per kind: served at a version, not installed (naming the group and kind looked for),
    /// or served at no version this app parses. Default: `Unsupported`.
    fn gateway_kinds(&self, _context: &ContextId) -> BoxFuture<QueryResult<Vec<GatewayKindState>>> {
        not_wired()
    }

    /// Wave 13 (13a): lists one Gateway API kind in `scope` (a cluster-scoped kind ignores it).
    /// A kind that is not served is `Unsupported` naming the group and kind. Default:
    /// `Unsupported`.
    fn list_gateway(
        &self,
        _context: &ContextId,
        _kind: GatewayKind,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<GatewayRow>>> {
        not_wired()
    }

    /// Wave 13 (13a): reads one Gateway API object with its detail (listeners, parents,
    /// backends, conditions). Default: `Unsupported`.
    fn get_gateway(
        &self,
        _context: &ContextId,
        _kind: GatewayKind,
        _namespace: Option<&str>,
        _name: &str,
    ) -> BoxFuture<QueryResult<GatewayDetail>> {
        not_wired()
    }

    /// Wave 13 (13a): the routes whose `backendRefs` name the Service `namespace/name`, worked out
    /// with `kubecortex_core::service_routes`. `Partial` when a route kind could not be listed.
    /// Default: `Unsupported`.
    fn service_routes(
        &self,
        _context: &ContextId,
        _namespace: &str,
        _name: &str,
    ) -> BoxFuture<QueryResult<Vec<ServiceRoute>>> {
        not_wired()
    }

    esync_trait_methods!();

    /// Wave 13 (13a): which admission kinds (`admissionregistration.k8s.io`) the cluster serves,
    /// including whether `MutatingAdmissionPolicy` is. Default: `Unsupported`.
    fn admission_kinds(
        &self,
        _context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<AdmissionKindState>>> {
        not_wired()
    }

    /// Wave 13 (13a): lists one admission kind (all are cluster-scoped). Default: `Unsupported`.
    fn list_admission(
        &self,
        _context: &ContextId,
        _kind: AdmissionKind,
    ) -> BoxFuture<QueryResult<Vec<AdmissionRow>>> {
        not_wired()
    }

    /// Wave 13 (13a): reads one admission object with its rules, selectors, targets and CEL text.
    /// Default: `Unsupported`.
    fn get_admission(
        &self,
        _context: &ContextId,
        _kind: AdmissionKind,
        _name: &str,
    ) -> BoxFuture<QueryResult<AdmissionDetail>> {
        not_wired()
    }
}

/// A ready pod a forward can carry connections to, with the pod's port to connect to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardPod {
    /// The pod's name.
    pub name: String,
    /// The port in this pod: what a service's `targetPort` resolves to for this pod.
    pub port: u16,
}

/// The latest result of one watch, shared between the backend task and the screen.
pub(crate) struct Slot<T> {
    latest: Mutex<Option<Arc<QueryResult<Vec<T>>>>>,
    generation: AtomicU64,
}

impl<T> Slot<T> {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            latest: Mutex::new(None),
            generation: AtomicU64::new(0),
        })
    }

    pub(crate) fn latest(&self) -> Option<Arc<QueryResult<Vec<T>>>> {
        self.latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Replaces or edits the latest result; bumps the generation when `edit` changed it.
    /// Replaces the latest result and bumps the generation.
    pub(crate) fn replace(&self, result: QueryResult<Vec<T>>) {
        self.update(|latest| {
            *latest = Some(Arc::new(result));
            true
        });
    }

    fn update(&self, edit: impl FnOnce(&mut Option<Arc<QueryResult<Vec<T>>>>) -> bool) -> bool {
        let mut guard = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = edit(&mut guard);
        if changed {
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
        changed
    }
}

/// Where a backend reports a watch's progress. Cheap to clone.
///
/// The slot holds only the latest full result, so a backend that outruns the UI replaces what
/// the screen has not drawn yet instead of queueing it: memory stays bounded (rule D2) and no
/// row is lost, because every report is a complete list.
pub struct WatchSink<T> {
    slot: Arc<Slot<T>>,
    clock: Arc<dyn Clock>,
    repaint: Repaint,
}

impl<T> Clone for WatchSink<T> {
    fn clone(&self) -> Self {
        Self {
            slot: Arc::clone(&self.slot),
            clock: Arc::clone(&self.clock),
            repaint: Arc::clone(&self.repaint),
        }
    }
}

impl<T> WatchSink<T> {
    pub(crate) fn new(slot: Arc<Slot<T>>, clock: Arc<dyn Clock>, repaint: Repaint) -> Self {
        Self {
            slot,
            clock,
            repaint,
        }
    }

    fn set(&self, result: QueryResult<Vec<T>>) {
        self.slot.update(|latest| {
            *latest = Some(Arc::new(result));
            true
        });
        (self.repaint)();
    }

    /// The watch delivered the full current list. It is live.
    pub fn rows(&self, rows: Vec<T>, scope: ResultScope) {
        self.set(QueryResult::Value(Snapshot {
            value: rows,
            freshness: Freshness::Live,
            scope,
        }));
    }

    /// The watch lost its connection and is retrying. A live value turns stale from now
    /// (rule A2); a value that was already stale keeps its first drop time.
    pub fn dropped(&self)
    where
        T: Clone,
    {
        let since = self.clock.now();
        let changed = self.slot.update(|latest| {
            let Some(current) = latest.as_ref() else {
                return false;
            };
            let QueryResult::Value(snapshot) = current.as_ref() else {
                return false;
            };
            match snapshot.freshness {
                Freshness::Live => {}
                Freshness::Stale { .. } | Freshness::Snapshot { .. } => return false,
            }
            let mut stale = snapshot.clone();
            stale.freshness = Freshness::Stale { since };
            *latest = Some(Arc::new(QueryResult::Value(stale)));
            true
        });
        if changed {
            (self.repaint)();
        }
    }

    /// The watch failed and will not recover by itself (for example, RBAC forbids it).
    pub fn failed(&self, error: QueryError) {
        self.set(QueryResult::Error(error));
    }

    /// The backend does not handle this request.
    pub fn unsupported(&self, reason: impl Into<String>) {
        self.set(QueryResult::Unsupported {
            reason: reason.into(),
        });
    }
}

/// The answer of an interface request (IR-1 to IR-3) nobody has built yet.
pub(crate) fn not_wired<T: Send + 'static>() -> BoxFuture<QueryResult<T>> {
    Box::pin(async {
        QueryResult::Unsupported {
            reason: "not wired yet".to_owned(),
        }
    })
}
