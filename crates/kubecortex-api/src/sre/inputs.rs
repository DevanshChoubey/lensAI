//! Everything the detectors read, as one snapshot. Each input is read or `Unsupported { reason }`
//! (rule A1); [`Inputs::unread`] starts with every input unread, so a collector fills in only
//! what it could read and the rest shows up on the coverage line, never as an empty list.

use kubecortex_core::sre::{
    ApiServiceState, BudgetState, CertificateStatus, ChangeEvent, DeletingObject, EventRate, Input,
    OomSighting, OperatorCondition, ReferenceCheck, RestartBaseline, ServiceLoadBalancer,
    SupportEntry, VolumeState, WorkloadConfig,
};
use kubecortex_core::{ContextId, DeploymentRow, EventRow, NodeRow, PodRow, ReleaseRow};
use std::time::SystemTime;

/// One context's readings at one time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inputs {
    /// The context the rows came from.
    pub context: ContextId,
    /// The injected current time (rule C6).
    pub now: SystemTime,
    /// Pods.
    pub pods: Input<PodRow>,
    /// Deployments.
    pub deployments: Input<DeploymentRow>,
    /// Nodes.
    pub nodes: Input<NodeRow>,
    /// Events.
    pub events: Input<EventRow>,
    /// Helm releases (release metadata only).
    pub releases: Input<ReleaseRow>,
    /// cert-manager Certificates (IR-1).
    pub certificates: Input<CertificateStatus>,
    /// Workload resilience facts (IR-1).
    pub workload_config: Input<WorkloadConfig>,
    /// Container kills the engine saw.
    pub oom_sightings: Input<OomSighting>,
    /// Restart baselines.
    pub restart_baselines: Input<RestartBaseline>,
    /// Warning-event rates per namespace.
    pub event_rates: Input<EventRate>,
    /// The API server's version text.
    pub server_version: Input<String>,
    /// The provider's support table (shipped empty).
    pub support_table: Input<SupportEntry>,
    /// References and whether their targets exist (IR-5).
    pub references: Input<ReferenceCheck>,
    /// Objects being deleted (IR-6).
    pub deleting: Input<DeletingObject>,
    /// Load balancer Services (IR-7).
    pub load_balancers: Input<ServiceLoadBalancer>,
    /// Volumes and claims (IR-7).
    pub volumes: Input<VolumeState>,
    /// Disruption budgets (IR-8).
    pub budgets: Input<BudgetState>,
    /// Operator conditions (IR-8).
    pub operator_conditions: Input<OperatorCondition>,
    /// Aggregated APIs whose `Available` condition is not true (Wave 37).
    pub api_services: Input<ApiServiceState>,
    /// Recorded changes, for "What changed before".
    pub changes: Input<ChangeEvent>,
}

impl Inputs {
    /// A snapshot with every input unread.
    pub fn unread(context: ContextId, now: SystemTime) -> Self {
        let none = || "not read".to_owned();
        Self {
            context,
            now,
            pods: Input::unsupported(none()),
            deployments: Input::unsupported(none()),
            nodes: Input::unsupported(none()),
            events: Input::unsupported(none()),
            releases: Input::unsupported(none()),
            certificates: Input::unsupported(none()),
            workload_config: Input::unsupported(none()),
            oom_sightings: Input::unsupported(none()),
            restart_baselines: Input::unsupported(none()),
            event_rates: Input::unsupported(none()),
            server_version: Input::unsupported(none()),
            support_table: Input::unsupported(none()),
            references: Input::unsupported(none()),
            deleting: Input::unsupported(none()),
            load_balancers: Input::unsupported(none()),
            volumes: Input::unsupported(none()),
            budgets: Input::unsupported(none()),
            operator_conditions: Input::unsupported(none()),
            api_services: Input::unsupported(none()),
            changes: Input::unsupported(none()),
        }
    }
}
