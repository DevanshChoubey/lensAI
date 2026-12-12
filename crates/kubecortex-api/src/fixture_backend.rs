//! A [`ClusterBackend`] that replays fictional scenarios, so the app's UI tests and its `--demo`
//! mode can show every state (live, stale, partial, forbidden, signed out) without a cluster
//! (rules C3, E1, E4).
//!
//! Everything here is invented (rule E7): `example.com` servers, made-up names. Nothing in a
//! scenario claims to be observed cluster behaviour. Row times are fixed offsets from
//! [`fixture_epoch`], so no wall clock is read (rule E4).

use crate::actions::target_of;
use crate::backend::{BackendError, BoxFuture, ClusterBackend, WatchSink};
use crate::logs::{LogRequest, LogSink};
use crate::reveal::RevealCheck;
use kubecortex_core::{
    Action, ActionOutcome, ApiGroupKinds, ContextId, ContextInfo, CrdKind, CustomList,
    DeploymentRow, DryRun, EventRow, KindDetail, KindRow, LogLine, NamespaceRow, NodeRow,
    NodeUsage, ObjectRef, PodDetail, PodRow, QueryError, QueryErrorKind, QueryResult, ReadScope,
    ResourceKind, ResultScope, SecretRow, SecretValue, StreamState, Target,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use gate::Gate;

mod delivery;
#[macro_use]
mod delivery_reads;
mod compare_demo;
mod delivery_data;
mod demo;
mod demo_detail;
mod demo_kinds;
mod demo_sections;
mod demo_wave5;
mod demo_workloads;
mod details;
mod details_custom;
mod esync;
mod esync_demo;
mod faults;
mod gate;
mod io;
mod wave30;
use io::scope_namespace;
mod io_wave4;
mod metrics;
mod metrics_demo;
mod metrics_demo_objects;
mod metrics_demo_traffic;
mod metrics_range;
mod metrics_scenarios;
#[cfg(test)]
mod test_hooks;
#[cfg(test)]
pub(crate) use test_hooks::payments_gateway_yaml_for_tests;
#[macro_use]
mod net;
#[macro_use]
mod ops;
mod certs;
mod checks;
mod insights;
pub use insights::{CostScenario, VulnScenario};
mod problems;
mod rbac;
mod timeline;
mod workload;
#[macro_use]
mod scaling;
mod helpers;
mod net_data;
mod path_counts;
mod row_helpers;
mod topology_fixtures;
mod wave5;
mod wave6;
mod wave6_data;

pub use delivery::{AppliedPatch, DeliveryScenario, crd_kind, demo_delivery};
pub use esync::{CreatedExternalSecret, CreatedLog, EsyncScenario};
pub use faults::NamespaceFault;
pub(crate) use helpers::context_info;
use helpers::{no_script, run, target, unknown_context, unknown_context_error};
pub use metrics::{FixtureSeries, PromAnswer, PromScenario};
pub use metrics_demo::{
    FORWARDED_POD as MOCK_FORWARDED_POD, kube_prom as mock_kube_prom,
    several as mock_prom_candidates,
};
pub use net::NetScenario;
pub use ops::{FileScript, OpScenario, Received};
use problems::ProblemsScenario;
pub(crate) use row_helpers::{namespace, pod};
pub use scaling::{ScalingScenario, mock_inputs as mock_scaling_inputs};
pub use wave5::{ApplyBehavior, ExecScript};
pub use wave6::{HelmAvailability, HelmRun, HelmScenario, StoredRelease, StoredRevision};
pub use wave6_data::{MOCK_HELM_WEBHOOK_ERROR, MOCK_UNREADABLE_REASON};
/// Hand-built topology inputs and views for every mock state.
pub mod topology_fixtures_pub {
    pub use super::topology_fixtures::*;
}

/// One scripted step of a watch. A watch runs its steps in order, then stays connected and silent
/// (it never ends by itself, so the last state stays as the script left it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step<T> {
    /// The watch delivers this full list; it is live.
    Rows(Vec<T>, ResultScope),
    /// The watch loses its connection; a live value turns stale.
    Dropped,
    /// The watch fails with this kind and message.
    Failed(QueryErrorKind, String),
    /// The backend does not handle the request; the string says why.
    Unsupported(String),
    /// Pause for this long (tokio time, on `kubecortex-api`'s runtime).
    Wait(Duration),
    /// Pause until a test opens this gate: a step that needs no guess about how long the rest of
    /// the test takes (a `Wait` races it under load).
    Until(Gate),
    /// Stop here; later steps never run.
    Hang,
}

/// One scripted step of a log stream. After the last step the stream stays open and silent,
/// unless a step ended it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogStep {
    /// One line of text. The sink strips control characters, as it does for a real backend.
    Line(String),
    /// This many generated lines (`burst line 1 of N` and so on), delivered without pausing, to
    /// overflow a small ring.
    Burst(u32),
    /// Pause for this long (tokio time, on `kubecortex-api`'s runtime).
    Wait(Duration),
    /// The server ends the stream, as when the container exits.
    End,
    /// The stream fails with this kind and message.
    Fail(QueryErrorKind, String),
}

/// How a context answers actions on its pods.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ActionBehavior {
    /// The dry run is accepted and the real call succeeds, provided it carries the resource
    /// version `prepare` returned ([`FIXTURE_RESOURCE_VERSION`]).
    #[default]
    Accept,
    /// The dry run is rejected with this kind and message, and so would the real call be.
    Reject(QueryErrorKind, String),
    /// The dry run is accepted, but the real call finds the object changed: a conflict.
    Conflict,
    /// There is no dry run, for this reason; the real call succeeds.
    NoDryRun(String),
}

/// How a context answers a secret reveal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RevealBehavior {
    /// The permission check passes and the value is returned for the version `prepare_reveal`
    /// reported.
    #[default]
    Allow,
    /// The permission check fails, for this reason; no value is ever returned.
    Deny(String),
    /// The permission check passes, but the secret changed before the read: a conflict.
    Changed,
}

/// The resource version every fixture pod has when `prepare` reads it.
pub const FIXTURE_RESOURCE_VERSION: &str = "4821";

/// What one context shows: a script per watch and per read. Keys of the maps are
/// `(namespace, pod name)`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scenario {
    /// The script for the Namespaces watch.
    pub namespaces: Vec<Step<NamespaceRow>>,
    /// The script for the Pods watch. `ReadScope::One` keeps only that namespace's rows.
    pub pods: Vec<Step<PodRow>>,
    /// What `get_pod` returns per pod. A pod without an entry is reported as unsupported.
    pub pod_details: BTreeMap<(String, String), PodDetail>,
    /// What `get_yaml` returns per pod. A pod without an entry is reported as unsupported.
    pub yaml: BTreeMap<(String, String), String>,
    /// The script for the Deployments watch. `ReadScope::One` keeps only that namespace's
    /// rows.
    pub deployments: Vec<Step<DeploymentRow>>,
    /// The script for the Nodes watch.
    pub nodes: Vec<Step<NodeRow>>,
    /// Pods a `PodDisruptionBudget` blocks from eviction, per node name, as `namespace/pod`. A
    /// drain of that node previews them as blocked and ends as `ActionOutcome::Partial`.
    pub drain_blocked: BTreeMap<String, Vec<String>>,
    /// The script for the Events watch. `scope` and `involved` filter the delivered rows.
    pub events: Vec<Step<EventRow>>,
    /// The log script per pod. The same script serves the previous container instance and
    /// ignores `tail_lines`: fixtures do not model them. A pod without a script fails.
    pub logs: BTreeMap<(String, String), Vec<LogStep>>,
    /// How actions on this context's pods end.
    pub actions: ActionBehavior,
    /// The script for each kind's generic list (`watch_kind`). A kind without a script is
    /// reported as unsupported.
    pub kinds: BTreeMap<ResourceKind, Vec<Step<KindRow>>>,
    /// The script for the Secrets watch. Rows hold key names and sizes only.
    pub secrets: Vec<Step<SecretRow>>,
    /// Revealable values, by `(namespace, secret, key)`; a key without one reveals a fixed
    /// fictional string. Fictional only (rule E7).
    pub secret_values: BTreeMap<(String, String, String), Vec<u8>>,
    /// How a reveal ends.
    pub reveal: RevealBehavior,
    /// What `discover` finds; `None` is unsupported.
    pub discovery: Option<Vec<ApiGroupKinds>>,
    /// The script for each custom list, by `(group, plural)`.
    pub custom: BTreeMap<(String, String), Vec<Step<CustomList>>>,
    /// Node use from the metrics server; `None` means there is no metrics server.
    pub metrics: Option<Vec<NodeUsage>>,
    /// The control plane version; `None` is unsupported.
    pub version: Option<String>,
    /// How an Edit YAML apply ends.
    pub apply: ApplyBehavior,
    /// What `get_yaml` returns for objects other than pods, and what `replace_dry_run` reads, by
    /// `(kind, namespace, name)`. Each has the `metadata.resourceVersion` the editor opens at.
    pub objects: BTreeMap<(ResourceKind, Option<String>, String), String>,
    /// The copy of an object the cluster has after it moved (used by the moved
    /// [`ApplyBehavior`]s); same keys as `objects`.
    pub objects_now: BTreeMap<(ResourceKind, Option<String>, String), String>,
    /// Scripted terminals per `(namespace, pod)`. A pod without one fails to open a terminal.
    pub exec: BTreeMap<(String, String), ExecScript>,
    /// Node-shell debug pods an earlier session left behind (the leftover offer).
    pub leftover_node_shell_pods: Vec<kubecortex_core::NodeShellPod>,
    /// When set, a node shell's attach fails with this message after the pod was created, to
    /// check that the pod is deleted at once.
    pub node_shell_attach_failure: Option<String>,
    /// The ready pods behind each service, by `(namespace, service)`. A pod forwards to itself.
    pub forward_pods: BTreeMap<(String, String), Vec<String>>,
    /// Each service's port map by `(namespace, service)`: service `port` to the pod's port its
    /// `targetPort` resolves to. A service port missing here is an error naming the ports the
    /// service has, as for a real service; a service with no entry has no ports at all.
    pub forward_service_ports: BTreeMap<(String, String), BTreeMap<u16, u16>>,
    /// Helm releases and the topology script for this context.
    pub helm: HelmScenario,
    /// Gateway API and admission data (Wave 13, 13a).
    pub net: NetScenario,
    /// Operator presence and custom objects of the delivery tools (Wave 10).
    pub delivery: DeliveryScenario,
    /// What the scaling tools show (Wave 11).
    pub scaling: ScalingScenario,
    /// Secret metadata, pod uses and creates of External Secrets (Wave 11).
    pub esync: EsyncScenario,
    /// The in-cluster Prometheus and metrics-server "now" (Wave 16); `None` is unscripted, so
    /// every Prometheus call answers `Unsupported`.
    pub prometheus: Option<PromScenario>,
    /// Deletes, workload logs, pod use, files and debug containers (Wave 24).
    pub ops: OpScenario,
    /// Namespaces whose watches are refused, drop or stay silent (Wave 23).
    pub namespace_faults: BTreeMap<String, NamespaceFault>,
    /// What the Problems reads answer (Wave 37).
    pub problems: ProblemsScenario,
}

/// The fixed instant row ages are measured back from. Far from zero so every age subtracts.
pub fn fixture_epoch() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

fn path_key(subject: &ObjectRef, source: Option<&str>) -> String {
    format!(
        "{}/{}/{}|{}",
        subject.namespace.as_deref().unwrap_or(""),
        subject.kind.as_str(),
        subject.name,
        source.unwrap_or("")
    )
}

fn proxy_key(service: &ObjectRef, port: &str) -> String {
    format!(
        "{}/{}:{port}",
        service.namespace.as_deref().unwrap_or(""),
        service.name
    )
}

/// A backend replaying fictional [`Scenario`]s, one per context.
#[derive(Debug, Clone)]
pub struct FixtureBackend {
    contexts: Vec<(ContextInfo, Scenario)>,
    shells: wave5::SharedShells,
    w6: wave6::Wave6,
    delivery: delivery::DeliveryState,
    ops: ops::OpState,
    workload_log: workload::WorkloadLog,
    /// What the External URL Test button answers (Wave 36): scripted, `None` is "not wired".
    external_test: std::sync::Arc<std::sync::Mutex<Option<kubecortex_core::ExternalTest>>>,
    /// How many times the History recorder read the objects (Wave 37): each read is the next
    /// scripted snapshot, the last one repeating.
    snapshot_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// How many times the saved history read the Secrets' key lists (Wave 40).
    secret_snapshot_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Scripted Path reads (Wave 38), by `ns/kind/name|source`.
    path_script: std::sync::Arc<
        std::sync::Mutex<std::collections::BTreeMap<String, crate::path::PathInputs>>,
    >,
    /// Scripted service-proxy answers (Wave 38), by `ns/name:port`.
    proxy_script: std::sync::Arc<
        std::sync::Mutex<std::collections::BTreeMap<String, QueryResult<crate::live::ProxyAnswer>>>,
    >,
    /// How many service-proxy calls were made: opening the tab must make none.
    proxy_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// The Vulnerabilities and Cost scenarios (Wave 40).
    insights: std::sync::Arc<insights::Scenarios>,
    /// Scripted answers of the Permissions reads (Wave 40), when set, and how many reads were made.
    rbac_script: std::sync::Arc<std::sync::Mutex<RbacScript>>,
    /// Counts `rbac_objects`, `rules_review` and `self_identity` calls.
    rbac_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// Scripted answer of the Certificates read (Wave 39b), when set.
    tls_script: std::sync::Arc<std::sync::Mutex<Option<QueryResult<kubecortex_core::TlsSecrets>>>>,
    /// Scripted release hooks (Wave 39), by release and revision. A release the demo holds and
    /// that is not scripted has no hooks.
    hook_script: std::sync::Arc<
        std::sync::Mutex<
            std::collections::BTreeMap<
                (kubecortex_core::ReleaseRef, i64),
                kubecortex_core::ReleaseHooks,
            >,
        >,
    >,
}

/// What the Permissions reads answer instead of the demo's (Wave 40).
#[derive(Debug, Default)]
pub struct RbacScript {
    /// The RBAC objects read.
    pub objects: Option<QueryResult<kubecortex_core::RbacObjects>>,
    /// Every rules review is marked incomplete, with the mock's evaluation error.
    pub review_incomplete: bool,
    /// The identity read.
    pub identity: Option<QueryResult<kubecortex_core::Identity>>,
}

impl FixtureBackend {
    /// Picks which Vulnerabilities state the fixture answers with (Wave 40). Fictional.
    pub fn script_vulnerabilities(&self, scenario: VulnScenario) {
        self.insights.set_vulns(scenario);
    }

    /// Picks which Cost state the fixture answers with (Wave 40). Fictional.
    pub fn script_cost(&self, scenario: CostScenario) {
        self.insights.set_cost(scenario);
    }

    /// Scripts the Permissions reads (Wave 40): a refused binding list, an incomplete review, an
    /// identity the server does not serve. Fictional.
    pub fn script_rbac(&self, change: impl FnOnce(&mut RbacScript)) {
        change(
            &mut self
                .rbac_script
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
    }

    /// The RBAC objects the demo's Permissions read answers with: for tests and renders that
    /// script a variation of them (an unreadable list).
    #[must_use]
    pub fn demo_rbac_objects() -> kubecortex_core::RbacObjects {
        rbac::objects()
    }

    /// How many Permissions reads were made (objects, rules reviews and identities).
    #[must_use]
    pub fn rbac_calls(&self) -> usize {
        self.rbac_calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Scripts what the Certificates read answers instead of the demo's three Secrets (Wave 39b):
    /// more Secrets, an unreadable one, a refused list. Fictional.
    pub fn script_tls_secrets(&self, answer: QueryResult<kubecortex_core::TlsSecrets>) {
        *self
            .tls_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(answer);
    }

    /// The Secrets the demo's Certificates read answers with, and the extra bundles tests and
    /// renders can add: an expired one, a SAN-only one and one that is not a certificate.
    pub fn demo_tls_secrets() -> kubecortex_core::TlsSecrets {
        let mut all = certs::staging_eu();
        all.secrets.extend(certs::extra());
        all.secrets
            .sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
        all
    }

    /// Scripts the hooks of one revision of a release (Wave 39). Fictional.
    pub fn script_release_hooks(&self, hooks: kubecortex_core::ReleaseHooks) {
        self.hook_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert((hooks.release.clone(), hooks.revision), hooks);
    }

    /// Scripts what the Path tab reads for `subject` and the sender `source` (Wave 38). Fictional:
    /// nothing is read from anywhere.
    pub fn script_path(
        &self,
        subject: &ObjectRef,
        source: Option<&str>,
        inputs: crate::path::PathInputs,
    ) {
        self.path_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(path_key(subject, source), inputs);
    }

    /// Scripts the answer of the service proxy for `service` and `port`.
    pub fn script_proxy(
        &self,
        service: &ObjectRef,
        port: &str,
        answer: QueryResult<crate::live::ProxyAnswer>,
    ) {
        self.proxy_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(proxy_key(service, port), answer);
    }

    /// How many times the service proxy was called.
    #[must_use]
    pub fn proxy_calls(&self) -> usize {
        self.proxy_calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Scripts the answer of the External URL Test button for this backend and its clones; `None`
    /// goes back to `Unsupported`. Fictional: nothing is sent anywhere.
    pub fn script_external_test(&self, result: Option<kubecortex_core::ExternalTest>) {
        *self
            .external_test
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = result;
    }

    /// Makes the snapshot reads (scaling inputs, Secret sync, Helm releases, an object's YAML
    /// and a generic row's detail) wait on `gate`
    /// until it is open, so a test can look at a screen that has not been answered yet. `None`
    /// lets them answer at once again. Clones of the backend share it.
    pub fn hold_snapshots(&self, gate: Option<Gate>) {
        self.w6.set_hold(gate);
    }

    /// The gate the snapshot reads wait on, if any.
    pub(super) fn held(&self) -> Option<Gate> {
        self.w6.held()
    }

    /// A backend serving exactly these contexts, in this order. Any other context fails with
    /// [`QueryErrorKind::BadKubeconfig`].
    pub fn new(contexts: Vec<(ContextInfo, Scenario)>) -> Self {
        let w6 = wave6::Wave6::new(
            contexts
                .iter()
                .map(|(info, scenario)| (info.id.clone(), scenario.helm.clone()))
                .collect(),
        );
        let delivery = delivery::DeliveryState::seed(&contexts);
        Self {
            contexts,
            shells: wave5::SharedShells::default(),
            w6,
            delivery,
            ops: ops::OpState::default(),
            workload_log: workload::WorkloadLog::default(),
            external_test: std::sync::Arc::default(),
            snapshot_calls: std::sync::Arc::default(),
            secret_snapshot_calls: std::sync::Arc::default(),
            path_script: std::sync::Arc::default(),
            proxy_script: std::sync::Arc::default(),
            proxy_calls: std::sync::Arc::default(),
            insights: std::sync::Arc::default(),
            tls_script: std::sync::Arc::default(),
            rbac_script: std::sync::Arc::default(),
            rbac_calls: std::sync::Arc::default(),
            hook_script: std::sync::Arc::default(),
        }
    }

    /// The four mock contexts: `kind-dev` live, `staging-eu` live with failing pods and then
    /// dropped after 20 seconds, `prod-payments` partial, `edge-lab` signed out.
    pub fn demo() -> Self {
        Self::demo_dropping_after(Duration::from_secs(20))
    }

    /// Like [`FixtureBackend::demo`], with `staging-eu` dropping after `drop_after` (tests pass a
    /// short pause).
    pub fn demo_dropping_after(drop_after: Duration) -> Self {
        Self::new(demo::contexts(drop_after))
    }

    /// Like [`FixtureBackend::demo_dropping_after`] with an hour's pause, with `staging-eu`'s
    /// Flux Kustomization watch dropped right after its list: the rows are the last state seen
    /// (Wave 29: the `GitOps` list must say so, rule A2).
    pub fn demo_with_flux_dropped() -> Self {
        let mut contexts = demo::contexts(Duration::from_secs(3600));
        for (info, scenario) in &mut contexts {
            if info.id.0 == "staging-eu"
                && let Some(steps) = scenario.delivery.objects.get_mut(&(
                    "kustomize.toolkit.fluxcd.io".to_owned(),
                    "kustomizations".to_owned(),
                ))
            {
                steps.push(Step::Dropped);
            }
        }
        Self::new(contexts)
    }

    /// Like [`FixtureBackend::demo`], with `staging-eu` answering Edit YAML applies as `apply`
    /// says: accepted, rejected by the mock's admission webhook, or moved (the mock's conflict).
    pub fn demo_with_apply(apply: &ApplyBehavior) -> Self {
        let mut contexts = demo::contexts(Duration::from_secs(20));
        for (info, scenario) in &mut contexts {
            if info.id.0 == "staging-eu" {
                scenario.apply = apply.clone();
            }
        }
        Self::new(contexts)
    }

    /// Like [`FixtureBackend::demo`], with `staging-eu`'s terminal for the pod `name` in
    /// `namespace` replaced by `script` (for example a container with no shell).
    pub fn demo_with_exec(namespace: &str, name: &str, script: &ExecScript) -> Self {
        let mut contexts = demo::contexts(Duration::from_secs(20));
        for (info, scenario) in &mut contexts {
            if info.id.0 == "staging-eu" {
                scenario
                    .exec
                    .insert((namespace.to_owned(), name.to_owned()), script.clone());
            }
        }
        Self::new(contexts)
    }

    /// Like [`FixtureBackend::demo`], with `staging-eu`'s Prometheus replaced by `prometheus`
    /// (`None`: unscripted) and, when `metrics_server` is false, no metrics server there.
    pub fn demo_with_prometheus(prometheus: Option<&PromScenario>, metrics_server: bool) -> Self {
        let mut contexts = demo::contexts(Duration::from_secs(20));
        for (info, scenario) in &mut contexts {
            if info.id.0 == "staging-eu" {
                scenario.prometheus = prometheus.cloned();
                if !metrics_server {
                    scenario.metrics = None;
                }
            }
        }
        Self::new(contexts)
    }

    /// The demo with the recorder unable to list Warning events (Wave 37, the History tab's
    /// "events forbidden" state).
    pub fn demo_with_history_events_denied() -> Self {
        let mut contexts = demo::contexts(Duration::from_secs(20));
        for (info, scenario) in &mut contexts {
            if info.id.0 == "staging-eu" {
                scenario.problems.snapshot_events_denied = true;
            }
        }
        Self::new(contexts)
    }

    /// The demo with two of the Problems checks unable to read their input (Wave 37, the mock's
    /// `gprob=partial` state): the operator conditions and the disruption budgets.
    pub fn demo_with_unread_problem_checks() -> Self {
        let mut contexts = demo::contexts(Duration::from_secs(20));
        for (info, scenario) in &mut contexts {
            if info.id.0 == "staging-eu" {
                scenario.problems.operator_conditions = None;
                scenario.problems.budgets = None;
            }
        }
        Self::new(contexts)
    }

    /// The patches this backend accepted through `gated_merge_patch`, in order.
    pub fn applied_patches(&self) -> Vec<AppliedPatch> {
        self.delivery.applied()
    }

    /// The patches this backend accepted on the `status` subresource, in order.
    pub fn applied_status_patches(&self) -> Vec<AppliedPatch> {
        delivery_reads::applied_status(&self.delivery)
    }

    /// Simulates another writer: the object behind `target` moves to `version`, so a patch bound
    /// to an older version is stale.
    pub fn move_object(&self, target: &kubecortex_core::GatedPatchTarget, version: &str) {
        self.delivery.move_object(target, version);
    }

    /// Makes `helm` found or missing for the whole backend, as the mock's "Check again" does.
    pub fn set_helm_availability(&self, availability: HelmAvailability) {
        self.w6.set_helm(availability);
    }

    /// Like [`FixtureBackend::demo`], with `staging-eu`'s Helm and topology scenario replaced.
    pub fn demo_with_helm(helm: &HelmScenario) -> Self {
        let mut contexts = demo::contexts(Duration::from_secs(20));
        for (info, scenario) in &mut contexts {
            if info.id.0 == "staging-eu" {
                scenario.helm = helm.clone();
            }
        }
        Self::new(contexts)
    }

    /// The webhook text the mock shows for a rejected apply.
    pub const MOCK_WEBHOOK_REJECTION: &'static str = "admission webhook images.policy.example.com denied it: images must come from registry.example.com/approved/";

    fn scenario_for(&self, target: &ObjectRef) -> Result<&Scenario, Box<QueryError>> {
        self.scenario(&target.context)
            .ok_or_else(|| Box::new(unknown_context_error(target_of(target))))
    }

    /// Answers a Wave 13 read from the context's net scenario; an unknown context is an error.
    fn net_of<T>(
        &self,
        context: &ContextId,
        kind: &str,
        read: impl FnOnce(&NetScenario) -> QueryResult<T>,
    ) -> QueryResult<T> {
        match self.scenario(context) {
            Some(scenario) => read(&scenario.net),
            None => QueryResult::Error(unknown_context_error(target(context, None, kind))),
        }
    }

    /// A complete snapshot of `value`, taken at the fixture epoch.
    fn snapshot_of<T>(value: T) -> QueryResult<T> {
        QueryResult::Value(kubecortex_core::Snapshot {
            value,
            freshness: kubecortex_core::Freshness::Snapshot {
                at: fixture_epoch(),
            },
            scope: kubecortex_core::ResultScope::Complete,
        })
    }

    fn scenario(&self, context: &ContextId) -> Option<&Scenario> {
        self.contexts
            .iter()
            .find(|(info, _)| &info.id == context)
            .map(|(_, scenario)| scenario)
    }
}

impl ClusterBackend for FixtureBackend {
    crate::delegate_wave6!(self, w6);
    fn prometheus_discover(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::PrometheusCandidate>>> {
        let result = match self.scenario(context) {
            Some(scenario) => metrics::discover(scenario, context),
            None => QueryResult::Error(unknown_context_error(target(context, None, "Service"))),
        };
        Box::pin(async move { result })
    }

    fn prometheus_check(
        &self,
        context: &ContextId,
        endpoint: kubecortex_core::PrometheusEndpoint,
    ) -> BoxFuture<QueryResult<crate::metrics::SourceCheck>> {
        let result = match self.scenario(context) {
            Some(scenario) => metrics::check(scenario, &endpoint),
            None => QueryResult::Error(unknown_context_error(target(context, None, "Prometheus"))),
        };
        Box::pin(async move { result })
    }

    fn prometheus_test_external(
        &self,
        _context: &ContextId,
        _external: kubecortex_core::ExternalPrometheus,
        _typed: Option<crate::ExternalSecret>,
    ) -> BoxFuture<QueryResult<kubecortex_core::ExternalTest>> {
        let scripted = self
            .external_test
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        Box::pin(async move {
            match scripted {
                Some(result) => io::snapshot(result),
                None => QueryResult::Unsupported {
                    reason: "the External URL test is not scripted in this fixture".to_owned(),
                },
            }
        })
    }

    fn prometheus_probe(
        &self,
        context: &ContextId,
        endpoint: kubecortex_core::PrometheusEndpoint,
        queries: Vec<kubecortex_core::MetricQuery>,
    ) -> BoxFuture<QueryResult<crate::metrics::ProbeVerdict>> {
        let result = match self.scenario(context) {
            Some(scenario) => metrics::probe(scenario, context, &endpoint, &queries),
            None => QueryResult::Error(unknown_context_error(target(context, None, "Prometheus"))),
        };
        Box::pin(async move { result })
    }

    fn prometheus_query_range(
        &self,
        context: &ContextId,
        endpoint: kubecortex_core::PrometheusEndpoint,
        query: kubecortex_core::MetricQuery,
        metric_target: kubecortex_core::MetricTarget,
        range: kubecortex_core::MetricRange,
    ) -> BoxFuture<QueryResult<crate::metrics::RangeReply>> {
        let result = match self.scenario(context) {
            Some(scenario) => metrics_range::query_range(
                scenario,
                context,
                &endpoint,
                query,
                &metric_target,
                range,
            ),
            None => QueryResult::Error(unknown_context_error(target(context, None, "Prometheus"))),
        };
        Box::pin(async move { result })
    }

    fn pod_usage_now(&self, pod: &ObjectRef) -> BoxFuture<QueryResult<kubecortex_core::PodUsage>> {
        let result = match self.scenario_for(pod) {
            Ok(scenario) => metrics::usage_now(scenario, pod),
            Err(error) => QueryResult::Error(*error),
        };
        Box::pin(async move { result })
    }

    fn workload_pods(
        &self,
        workload: &ObjectRef,
    ) -> BoxFuture<QueryResult<kubecortex_core::WorkloadResolution>> {
        let result = match self.scenario_for(workload) {
            Ok(scenario) => metrics_range::workload_pods(scenario, workload),
            Err(error) => QueryResult::Error(*error),
        };
        Box::pin(async move { result })
    }

    fn pvc_facts(&self, claim: &ObjectRef) -> BoxFuture<QueryResult<kubecortex_core::PvcFacts>> {
        let result = match self.scenario_for(claim) {
            Ok(scenario) => metrics_range::pvc_facts(scenario, claim),
            Err(error) => QueryResult::Error(*error),
        };
        Box::pin(async move { result })
    }

    fn list_contexts(&self) -> Result<Vec<ContextInfo>, BackendError> {
        Ok(self.contexts.iter().map(|(info, _)| info.clone()).collect())
    }

    fn watch_namespaces(&self, context: ContextId, sink: WatchSink<NamespaceRow>) -> BoxFuture {
        let target = target(&context, None, "Namespace");
        match self.scenario(&context) {
            Some(scenario) => run(scenario.namespaces.clone(), target, sink, |rows| rows),
            None => unknown_context(target, sink),
        }
    }

    fn watch_pods(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<PodRow>,
    ) -> BoxFuture {
        let namespace = match &scope {
            ReadScope::All => None,
            ReadScope::One(ns) => Some(ns.clone()),
        };
        let target = target(&context, namespace.clone(), "Pod");
        match self.scenario(&context) {
            Some(scenario) => run(
                scenario.script(&scenario.pods, namespace.as_ref()),
                target,
                sink,
                move |rows| match &namespace {
                    None => rows,
                    Some(ns) => rows.into_iter().filter(|p| &p.namespace == ns).collect(),
                },
            ),
            None => unknown_context(target, sink),
        }
    }

    fn watch_deployments(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<DeploymentRow>,
    ) -> BoxFuture {
        let namespace = match &scope {
            ReadScope::All => None,
            ReadScope::One(ns) => Some(ns.clone()),
        };
        let target = target(&context, namespace.clone(), "Deployment");
        match self.scenario(&context) {
            Some(scenario) => run(
                scenario.script(&scenario.deployments, namespace.as_ref()),
                target,
                sink,
                move |rows| match &namespace {
                    None => rows,
                    Some(ns) => rows.into_iter().filter(|d| &d.namespace == ns).collect(),
                },
            ),
            None => unknown_context(target, sink),
        }
    }

    fn watch_nodes(&self, context: ContextId, sink: WatchSink<NodeRow>) -> BoxFuture {
        let target = target(&context, None, "Node");
        match self.scenario(&context) {
            Some(scenario) => run(scenario.nodes.clone(), target, sink, |rows| rows),
            None => unknown_context(target, sink),
        }
    }

    fn prepare(
        &self,
        action: &Action,
        target: &ObjectRef,
    ) -> BoxFuture<Result<(String, DryRun), QueryError>> {
        let result = match self.scenario_for(target) {
            Ok(scenario) => io::prepare(scenario, *action, target),
            Err(error) => Err(error),
        }
        .map_err(|error| *error);
        Box::pin(async move { result })
    }

    fn execute(
        &self,
        action: &Action,
        target: &ObjectRef,
        resource_version: &str,
    ) -> BoxFuture<ActionOutcome> {
        let outcome = match self.scenario_for(target) {
            Ok(scenario) => io::execute(scenario, *action, target, resource_version),
            Err(error) => ActionOutcome::Failed(*error),
        };
        // A node-shell pod the cluster deleted is gone from the lists too; any other pod's
        // lists are scripted and not tracked here, so the "not found" answer is dropped.
        if matches!(outcome, ActionOutcome::Done { .. }) && *action == Action::DeletePod {
            let _not_a_shell_pod = self.w5_delete_shell(target);
        }
        Box::pin(async move { outcome })
    }

    fn get_pod(
        &self,
        context: &ContextId,
        namespace: &str,
        name: &str,
    ) -> BoxFuture<QueryResult<PodDetail>> {
        let result = match self.scenario(context) {
            Some(scenario) => io::get_pod(scenario, context, namespace, name),
            None => QueryResult::Error(unknown_context_error(target(
                context,
                Some(namespace.to_owned()),
                "Pod",
            ))),
        };
        Box::pin(async move { result })
    }

    fn get_yaml(&self, target: &ObjectRef) -> BoxFuture<QueryResult<String>> {
        let result = match self.scenario(&target.context) {
            Some(scenario) => io::get_yaml(scenario, target),
            None => QueryResult::Error(unknown_context_error(target_of(target))),
        };
        let hold = self.held();
        Box::pin(async move {
            if let Some(gate) = hold {
                gate.opened().await;
            }
            result
        })
    }

    fn watch_events(
        &self,
        context: ContextId,
        scope: ReadScope,
        involved: Option<ObjectRef>,
        sink: WatchSink<EventRow>,
    ) -> BoxFuture {
        let namespace = match &scope {
            ReadScope::All => None,
            ReadScope::One(ns) => Some(ns.clone()),
        };
        let target = target(&context, namespace.clone(), "Event");
        match self.scenario(&context) {
            Some(scenario) => run(
                scenario.script(&scenario.events, namespace.as_ref()),
                target,
                sink,
                move |rows| io::select_events(rows, &scope, involved.as_ref()),
            ),
            None => unknown_context(target, sink),
        }
    }

    fn watch_kind(
        &self,
        context: ContextId,
        kind: ResourceKind,
        scope: ReadScope,
        sink: WatchSink<KindRow>,
    ) -> BoxFuture {
        let namespace = scope_namespace(&scope);
        let target = target(&context, namespace.clone(), kind.as_str());
        let paths = self.path_script.clone();
        match self.scenario(&context) {
            Some(scenario) => match scenario.kinds.get(&kind) {
                Some(steps) => run(
                    scenario.script(steps, namespace.as_ref()),
                    target,
                    sink,
                    move |rows| {
                        let paths = paths
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        path_counts::with_path_counts(
                            kind,
                            &paths,
                            io_wave4::rows_of(rows, namespace.as_ref()),
                        )
                    },
                ),
                None => no_script(kind.as_str(), sink),
            },
            None => unknown_context(target, sink),
        }
    }

    fn get_kind_detail(&self, target: &ObjectRef) -> BoxFuture<QueryResult<KindDetail>> {
        let result = match self.scenario_for(target) {
            Ok(scenario) => io_wave4::kind_detail(scenario, target),
            Err(error) => QueryResult::Error(*error),
        };
        let hold = self.held();
        Box::pin(async move {
            if let Some(gate) = hold {
                gate.opened().await;
            }
            result
        })
    }

    fn object_details(
        &self,
        of: &kubecortex_core::DetailsTarget,
    ) -> BoxFuture<QueryResult<kubecortex_core::ObjectDetails>> {
        let result = match self.scenario(of.context()) {
            Some(scenario) => details::object_details(scenario, of),
            None => QueryResult::Error(unknown_context_error(details::target(of))),
        };
        let hold = self.held();
        Box::pin(async move {
            if let Some(gate) = hold {
                gate.opened().await;
            }
            result
        })
    }

    fn watch_secrets(
        &self,
        context: ContextId,
        scope: ReadScope,
        sink: WatchSink<SecretRow>,
    ) -> BoxFuture {
        let namespace = scope_namespace(&scope);
        let target = target(&context, namespace.clone(), "Secret");
        match self.scenario(&context) {
            Some(scenario) => run(
                scenario.script(&scenario.secrets, namespace.as_ref()),
                target,
                sink,
                move |rows| {
                    rows.into_iter()
                        .filter(|r| namespace.as_ref().is_none_or(|ns| ns == &r.namespace))
                        .collect()
                },
            ),
            None => unknown_context(target, sink),
        }
    }

    fn get_secret(&self, target: &ObjectRef) -> BoxFuture<QueryResult<SecretRow>> {
        let result = match self.scenario_for(target) {
            Ok(scenario) => io_wave4::secret(scenario, target),
            Err(error) => QueryResult::Error(*error),
        };
        Box::pin(async move { result })
    }

    fn secret_rows(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<SecretRow>>> {
        let step = self
            .secret_snapshot_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let result = match self.scenario(context) {
            Some(scenario) => timeline::secret_reads(scenario, step),
            None => QueryResult::Unsupported {
                reason: "the fixture has no script for this read".to_owned(),
            },
        };
        Box::pin(async move { result })
    }

    fn compare_secrets(
        &self,
        a: &ObjectRef,
        b: &ObjectRef,
    ) -> BoxFuture<QueryResult<kubecortex_core::compare::SecretComparison>> {
        let result = match self.scenario_for(a) {
            Ok(scenario) => timeline::compare_secrets(scenario, a, b),
            Err(error) => QueryResult::Error(*error),
        };
        Box::pin(async move { result })
    }

    fn prepare_reveal(
        &self,
        target: &ObjectRef,
        key: &str,
    ) -> BoxFuture<Result<RevealCheck, QueryError>> {
        let result = match self.scenario_for(target) {
            Ok(scenario) => io_wave4::prepare_reveal(scenario, target, key),
            Err(error) => Err(error),
        }
        .map_err(|error| *error);
        Box::pin(async move { result })
    }

    fn reveal_secret_key(
        &self,
        target: &ObjectRef,
        key: &str,
        resource_version: &str,
    ) -> BoxFuture<Result<SecretValue, QueryError>> {
        let result = match self.scenario_for(target) {
            Ok(scenario) => io_wave4::reveal_secret_key(scenario, target, key, resource_version),
            Err(error) => Err(error),
        }
        .map_err(|error| *error);
        Box::pin(async move { result })
    }

    fn discover(&self, context: &ContextId) -> BoxFuture<QueryResult<Vec<ApiGroupKinds>>> {
        let result = match self.scenario(context) {
            Some(scenario) => io_wave4::discover(scenario),
            None => QueryResult::Error(unknown_context_error(target(context, None, "discovery"))),
        };
        Box::pin(async move { result })
    }

    fn watch_custom(
        &self,
        context: ContextId,
        crd: CrdKind,
        scope: ReadScope,
        sink: WatchSink<CustomList>,
    ) -> BoxFuture {
        let namespace = scope_namespace(&scope);
        let target = target(&context, namespace.clone(), &crd.kind);
        match self.scenario(&context) {
            Some(scenario) => match scenario
                .custom
                .get(&(crd.group.clone(), crd.plural.clone()))
            {
                Some(steps) => run(
                    scenario.script(steps, namespace.as_ref()),
                    target,
                    sink,
                    move |mut lists| {
                        for list in &mut lists {
                            let rows = std::mem::take(&mut list.rows);
                            list.rows = io_wave4::rows_of(rows, namespace.as_ref());
                        }
                        lists
                    },
                ),
                None => no_script(&crd.kind, sink),
            },
            None => unknown_context(target, sink),
        }
    }

    net_backend_methods!();
    scaling_fixture_methods!();
    op_fixture_methods!();
    workload::workload_fixture_methods!();
    esync_fixture_methods!();
    fixture_delivery_methods!();
    fn watch_objects(
        &self,
        context: ContextId,
        crd: CrdKind,
        scope: ReadScope,
        sink: WatchSink<kubecortex_core::CustomObject>,
    ) -> BoxFuture {
        let scenario = self.scenario(&context);
        delivery::watch(scenario, &context, &crd, &scope, sink)
    }

    fn prepare_merge_patch(
        &self,
        target: &kubecortex_core::GatedPatchTarget,
        resource_version: &str,
        _patch: &serde_json::Value,
    ) -> BoxFuture<Result<DryRun, QueryError>> {
        let known = self.scenario(&target.context).is_some();
        let result = delivery::prepare(&self.delivery, known, target, resource_version);
        Box::pin(async move { result })
    }

    fn gated_merge_patch(
        &self,
        target: &kubecortex_core::GatedPatchTarget,
        resource_version: &str,
        patch: &serde_json::Value,
    ) -> BoxFuture<ActionOutcome> {
        let known = self.scenario(&target.context).is_some();
        let outcome = delivery::execute(&self.delivery, known, target, resource_version, patch);
        Box::pin(async move { outcome })
    }

    fn node_metrics(&self, context: &ContextId) -> BoxFuture<QueryResult<Vec<NodeUsage>>> {
        let result = match self.scenario(context) {
            Some(scenario) => io_wave4::node_metrics(scenario),
            None => QueryResult::Error(unknown_context_error(target(context, None, "NodeMetrics"))),
        };
        Box::pin(async move { result })
    }

    fn object_snapshots(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<(ObjectRef, serde_json::Value)>>> {
        let step = self
            .snapshot_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let result = match self
            .scenario(context)
            .map(|s| &s.problems.snapshots)
            .and_then(|all| all.get(step).or_else(|| all.last()))
        {
            Some(list) => QueryResult::Value(kubecortex_core::Snapshot {
                value: list.clone(),
                freshness: kubecortex_core::Freshness::Snapshot {
                    at: fixture_epoch(),
                },
                scope: if self
                    .scenario(context)
                    .is_some_and(|s| s.problems.snapshot_events_denied)
                {
                    kubecortex_core::ResultScope::Partial {
                        missing: vec!["Event: the API server answered 403".to_owned()],
                    }
                } else {
                    kubecortex_core::ResultScope::Complete
                },
            }),
            None => QueryResult::Unsupported {
                reason: "the fixture has no script for this read".to_owned(),
            },
        };
        Box::pin(async move { result })
    }

    fn pod_controllers(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::PodController>>> {
        let result = problems::answer(self.scenario(context), |p| p.controllers.as_ref());
        Box::pin(async move { result })
    }

    fn path_inputs(
        &self,
        subject: &ObjectRef,
        source: Option<String>,
    ) -> BoxFuture<QueryResult<crate::path::PathInputs>> {
        let found = self
            .path_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&path_key(subject, source.as_deref()))
            .cloned();
        let result = match found {
            Some(inputs) => QueryResult::Value(kubecortex_core::Snapshot {
                value: inputs,
                freshness: kubecortex_core::Freshness::Snapshot {
                    at: std::time::UNIX_EPOCH,
                },
                scope: kubecortex_core::ResultScope::Complete,
            }),
            None => QueryResult::Unsupported {
                reason: "this fixture has no path for that object".to_owned(),
            },
        };
        Box::pin(async move { result })
    }

    fn service_proxy(
        &self,
        service: &ObjectRef,
        port: String,
    ) -> BoxFuture<QueryResult<crate::live::ProxyAnswer>> {
        self.proxy_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let result = self
            .proxy_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&proxy_key(service, &port))
            .cloned()
            .unwrap_or(QueryResult::Unsupported {
                reason: "this fixture has no proxy answer for that Service".to_owned(),
            });
        Box::pin(async move { result })
    }

    fn references(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ReferenceCheck>>> {
        let result = problems::answer(self.scenario(context), |p| p.references.as_ref());
        Box::pin(async move { result })
    }

    fn deleting(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::DeletingObject>>> {
        let result = problems::answer(self.scenario(context), |p| p.deleting.as_ref());
        Box::pin(async move { result })
    }

    fn load_balancers(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ServiceLoadBalancer>>> {
        let result = problems::answer(self.scenario(context), |p| p.load_balancers.as_ref());
        Box::pin(async move { result })
    }

    fn volumes(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::VolumeState>>> {
        let result = problems::answer(self.scenario(context), |p| p.volumes.as_ref());
        Box::pin(async move { result })
    }

    fn budgets(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::BudgetState>>> {
        let result = problems::answer(self.scenario(context), |p| p.budgets.as_ref());
        Box::pin(async move { result })
    }

    fn release_hooks(
        &self,
        release: &kubecortex_core::ReleaseRef,
        revision: i64,
    ) -> BoxFuture<QueryResult<kubecortex_core::ReleaseHooks>> {
        let scripted = self
            .hook_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(release.clone(), revision))
            .cloned()
            .or_else(|| {
                self.scenario(&release.context)?
                    .problems
                    .release_hooks
                    .iter()
                    .find(|h| h.release == *release && h.revision == revision)
                    .cloned()
            });
        let result = match scripted {
            Some(hooks) => QueryResult::Value(kubecortex_core::Snapshot {
                value: hooks,
                freshness: kubecortex_core::Freshness::Snapshot {
                    at: fixture_epoch(),
                },
                scope: kubecortex_core::ResultScope::Complete,
            }),
            None if self.w6.release_exists(release, revision) => {
                QueryResult::Value(kubecortex_core::Snapshot {
                    value: kubecortex_core::ReleaseHooks {
                        release: release.clone(),
                        revision,
                        hooks: Vec::new(),
                    },
                    freshness: kubecortex_core::Freshness::Snapshot {
                        at: fixture_epoch(),
                    },
                    scope: kubecortex_core::ResultScope::Complete,
                })
            }
            None => QueryResult::Unsupported {
                reason: "the fixture has no script for this read".to_owned(),
            },
        };
        Box::pin(async move { result })
    }

    fn check_inputs(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<kubecortex_core::CheckInputs>> {
        let result = match self
            .scenario(context)
            .and_then(|s| s.problems.check_inputs.clone())
        {
            Some(inputs) => QueryResult::Value(kubecortex_core::Snapshot {
                value: inputs,
                freshness: kubecortex_core::Freshness::Snapshot {
                    at: fixture_epoch(),
                },
                scope: kubecortex_core::ResultScope::Complete,
            }),
            None => QueryResult::Unsupported {
                reason: "the fixture has no script for this read".to_owned(),
            },
        };
        Box::pin(async move { result })
    }

    fn vulnerability_reads(
        &self,
        _context: &ContextId,
    ) -> BoxFuture<QueryResult<kubecortex_core::VulnRead>> {
        let read = self.insights.vulnerability_read();
        Box::pin(async move { insights::value(read) })
    }

    fn vulnerability_report(
        &self,
        context: &ContextId,
        report: kubecortex_core::ReportKey,
    ) -> BoxFuture<QueryResult<kubecortex_core::ReportDetail>> {
        let result = match insights::vulnerability_detail(&report) {
            Some(detail) => insights::value(detail),
            None => QueryResult::Error(kubecortex_core::QueryError {
                kind: kubecortex_core::QueryErrorKind::Other,
                target: kubecortex_core::Target {
                    context: context.clone(),
                    namespace: Some(report.namespace),
                    kind: "VulnerabilityReport".to_owned(),
                    name: Some(report.name),
                },
                message: "the fixture has no such report".to_owned(),
            }),
        };
        Box::pin(async move { result })
    }

    fn rbac_objects(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<kubecortex_core::RbacObjects>> {
        self.rbac_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let scripted = self
            .rbac_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .objects
            .clone();
        let result = match (scripted, self.scenario(context)) {
            (Some(answer), _) => answer,
            (None, Some(_)) => Self::snapshot_of(rbac::objects()),
            (None, None) => {
                QueryResult::Error(unknown_context_error(target(context, None, "rolebindings")))
            }
        };
        Box::pin(async move { result })
    }

    fn rules_review(
        &self,
        context: &ContextId,
        namespace: String,
    ) -> BoxFuture<QueryResult<kubecortex_core::RulesReview>> {
        self.rbac_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let incomplete = self
            .rbac_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .review_incomplete;
        let result = match self.scenario(context) {
            Some(_) => Self::snapshot_of(rbac::review(&namespace, incomplete)),
            None => QueryResult::Error(unknown_context_error(target(
                context,
                Some(namespace.clone()),
                "SelfSubjectRulesReview",
            ))),
        };
        Box::pin(async move { result })
    }

    fn cost_allocations(
        &self,
        _context: &ContextId,
        window: kubecortex_core::CostWindow,
        group: kubecortex_core::CostGroup,
    ) -> BoxFuture<QueryResult<kubecortex_core::CostReply>> {
        let reply = self.insights.cost_reply(window, group);
        Box::pin(async move { insights::value(reply) })
    }

    fn self_identity(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<kubecortex_core::Identity>> {
        self.rbac_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let scripted = self
            .rbac_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .identity
            .clone();
        let result = match (scripted, self.scenario(context)) {
            (Some(answer), _) => answer,
            (None, Some(_)) => Self::snapshot_of(rbac::identity()),
            (None, None) => QueryResult::Error(unknown_context_error(target(
                context,
                None,
                "SelfSubjectReview",
            ))),
        };
        Box::pin(async move { result })
    }

    fn tls_certificates(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<kubecortex_core::TlsSecrets>> {
        let scripted = self
            .tls_script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let result = scripted.unwrap_or_else(|| {
            match self
                .scenario(context)
                .and_then(|s| s.problems.tls_secrets.clone())
            {
                Some(value) => QueryResult::Value(kubecortex_core::Snapshot {
                    value,
                    freshness: kubecortex_core::Freshness::Snapshot {
                        at: fixture_epoch(),
                    },
                    scope: kubecortex_core::ResultScope::Complete,
                }),
                None => QueryResult::Unsupported {
                    reason: "the fixture has no script for this read".to_owned(),
                },
            }
        });
        Box::pin(async move { result })
    }

    fn helm_manifests(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::ReleaseObjects>>> {
        let result = problems::answer(self.scenario(context), |p| p.helm_manifests.as_ref());
        Box::pin(async move { result })
    }

    /// The kubelet versions are the ones the nodes list shows (its last full list), so the Nodes
    /// screen and the Upgrade check cannot disagree.
    fn kubelet_versions(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::NodeKubelet>>> {
        let result = match self.scenario(context) {
            None => QueryResult::Unsupported {
                reason: "the fixture has no script for this read".to_owned(),
            },
            Some(scenario) => problems::kubelets_of(&scenario.nodes),
        };
        Box::pin(async move { result })
    }

    fn api_services(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::ApiServiceState>>> {
        let result = problems::answer(self.scenario(context), |p| p.api_services.as_ref());
        Box::pin(async move { result })
    }

    fn operator_conditions(
        &self,
        context: &ContextId,
        _scope: ReadScope,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::sre::OperatorCondition>>> {
        let result = problems::answer(self.scenario(context), |p| p.operator_conditions.as_ref());
        Box::pin(async move { result })
    }

    fn server_version(&self, context: &ContextId) -> BoxFuture<QueryResult<String>> {
        let result = match self.scenario(context) {
            Some(scenario) => io_wave4::server_version(scenario),
            None => QueryResult::Error(unknown_context_error(target(context, None, "version"))),
        };
        Box::pin(async move { result })
    }

    fn replace_dry_run(
        &self,
        target: &ObjectRef,
        yaml: &str,
        resource_version: &str,
    ) -> BoxFuture<Result<crate::ReplacePreview, QueryError>> {
        let result = match self.scenario_for(target) {
            Ok(scenario) => wave5::preview(scenario, target, yaml, resource_version),
            Err(error) => Err(error),
        }
        .map_err(|error| *error);
        Box::pin(async move { result })
    }

    fn replace(
        &self,
        target: &ObjectRef,
        _yaml: &str,
        resource_version: &str,
    ) -> BoxFuture<crate::ReplaceOutcome> {
        let outcome = match self.scenario_for(target) {
            Ok(scenario) => wave5::replace(scenario, target, resource_version),
            Err(error) => crate::ReplaceOutcome::Failed(*error),
        };
        Box::pin(async move { outcome })
    }

    fn exec(
        &self,
        request: crate::ExecRequest,
        io: crate::TermIo,
    ) -> BoxFuture<Result<(), QueryError>> {
        self.exec_script(&request, io)
    }

    fn create_node_shell_pod(
        &self,
        spec: &crate::NodeShellSpec,
        dry_run: bool,
    ) -> BoxFuture<Result<DryRun, QueryError>> {
        let result = self.w5_create_shell(spec, dry_run).map_err(|error| *error);
        Box::pin(async move { result })
    }

    fn delete_node_shell_pod(&self, pod: &ObjectRef) -> BoxFuture<Result<(), QueryError>> {
        let result = self.w5_delete_shell(pod).map_err(|error| *error);
        Box::pin(async move { result })
    }

    fn list_node_shell_pods(
        &self,
        context: &ContextId,
    ) -> BoxFuture<QueryResult<Vec<kubecortex_core::NodeShellPod>>> {
        let result = self.w5_list_shells(context);
        Box::pin(async move { result })
    }

    fn forward_pods(
        &self,
        target: &ObjectRef,
        remote_port: u16,
    ) -> BoxFuture<Result<Vec<crate::ForwardPod>, QueryError>> {
        let result = self
            .w5_forward_pods(target, remote_port)
            .map_err(|error| *error);
        Box::pin(async move { result })
    }

    fn port_forward(
        &self,
        pod: &ObjectRef,
        remote_port: u16,
        stream: crate::ForwardStream,
    ) -> BoxFuture<Result<(), QueryError>> {
        // The fixture carries no traffic: it holds the connection open, as a quiet server would,
        // until the forward closes it.
        let alive = self
            .w5_forward_pods(pod, remote_port)
            .map(|_| ())
            .map_err(|error| *error);
        Box::pin(async move {
            let _held = stream;
            alive?;
            std::future::pending::<()>().await;
            Ok(())
        })
    }

    fn stream_logs(&self, request: LogRequest, sink: LogSink) -> BoxFuture {
        let target = Target {
            context: request.context.clone(),
            namespace: Some(request.namespace.clone()),
            kind: "Pod".to_owned(),
            name: Some(request.pod.clone()),
        };
        if let Some(scenario) = self.scenario(&request.context) {
            io::stream_logs(scenario, &request, target, sink)
        } else {
            sink.state(StreamState::Failed(unknown_context_error(target)));
            Box::pin(async {})
        }
    }

    fn log_tail(
        &self,
        pod: &ObjectRef,
        _container: Option<String>,
        lines: u32,
    ) -> BoxFuture<QueryResult<Vec<LogLine>>> {
        io::log_tail(self.scenario(&pod.context), pod, lines)
    }
}

#[cfg(test)]
pub(crate) use demo_kinds::secrets as demo_secrets;
pub(crate) use demo_workloads::{deployments as demo_deployments, nodes as demo_nodes};

#[cfg(test)]
mod tests;
