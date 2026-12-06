//! Argo CD resources (`argoproj.io/v1alpha1`) as rows and details, parsed from the objects the
//! generic watcher delivers. Field paths are those of the Application, `ApplicationSet` and
//! `AppProject` specs and statuses (argo-cd API reference, `Application` CRD); the tests carry
//! their own provenance. Health and sync stay closed; an unknown string is `Unsupported`.

use super::attention::Attention;
use super::json::{count, field, field_text, items, text, time, walk};
use super::reported::Reported;
use crate::operators::{ArgoHealth, ArgoSync, CustomObject, UnknownStatus};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::SystemTime;

/// `status.operationState.phase` (argo-cd `OperationPhase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum OperationPhase {
    /// `Running`.
    Running,
    /// `Terminating`.
    Terminating,
    /// `Failed`.
    Failed,
    /// `Error`.
    Error,
    /// `Succeeded`.
    Succeeded,
}

impl OperationPhase {
    /// Parses the exact upstream string.
    ///
    /// # Errors
    /// [`UnknownStatus`] for any other string.
    pub fn parse(text: &str) -> Result<Self, UnknownStatus> {
        match text {
            "Running" => Ok(Self::Running),
            "Terminating" => Ok(Self::Terminating),
            "Failed" => Ok(Self::Failed),
            "Error" => Ok(Self::Error),
            "Succeeded" => Ok(Self::Succeeded),
            other => Err(UnknownStatus::new("argo cd operation phase", other)),
        }
    }

    /// Whether the operation has not finished.
    pub fn is_in_progress(self) -> bool {
        match self {
            Self::Running | Self::Terminating => true,
            Self::Failed | Self::Error | Self::Succeeded => false,
        }
    }
}

/// The Application's sync policy, from `spec.syncPolicy.automated`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoSync {
    /// No `automated` block: syncs run when someone asks.
    Manual,
    /// An `automated` block.
    Automated {
        /// `prune`: delete resources that left Git.
        prune: bool,
        /// `selfHeal`: revert changes made in the cluster.
        self_heal: bool,
    },
}

/// Where an Application deploys to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoDestination {
    /// `spec.destination.server`.
    pub server: Option<String>,
    /// `spec.destination.name`.
    pub name: Option<String>,
    /// `spec.destination.namespace`.
    pub namespace: Option<String>,
}

impl ArgoDestination {
    fn read(value: &Value) -> Self {
        Self {
            server: text(value, &["server"]).map(str::to_owned),
            name: text(value, &["name"]).map(str::to_owned),
            namespace: text(value, &["namespace"]).map(str::to_owned),
        }
    }
}

/// A single source of an Application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoSource {
    /// `repoURL`.
    pub repo_url: String,
    /// `path`, for a Git source.
    pub path: Option<String>,
    /// `chart`, for a Helm repository source.
    pub chart: Option<String>,
    /// `targetRevision`.
    pub target_revision: Option<String>,
}

impl ArgoSource {
    fn read(value: &Value) -> Option<Self> {
        Some(Self {
            repo_url: text(value, &["repoURL"])?.to_owned(),
            path: text(value, &["path"]).map(str::to_owned),
            chart: text(value, &["chart"]).map(str::to_owned),
            target_revision: text(value, &["targetRevision"]).map(str::to_owned),
        })
    }
}

/// One row of the Argo CD applications list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoAppRow {
    /// The Application's namespace.
    pub namespace: Option<String>,
    /// Its name.
    pub name: String,
    /// The version a gated patch binds to (rule A5).
    pub resource_version: String,
    /// `spec.project`.
    pub project: Option<String>,
    /// `status.health.status`.
    pub health: Reported<ArgoHealth>,
    /// `status.health.message`.
    pub health_message: Option<String>,
    /// `status.sync.status`.
    pub sync: Reported<ArgoSync>,
    /// `spec.source`, when the Application has exactly one source.
    pub source: Option<ArgoSource>,
    /// How many sources it has (`spec.sources`, or 1 for `spec.source`). More than one means
    /// `source` is `None`: the app does not pick one.
    pub source_count: u32,
    /// `spec.destination`.
    pub destination: ArgoDestination,
    /// `status.sync.revision`: the revision the last comparison resolved in Git.
    pub git_revision: Option<String>,
    /// The revision of the newest `status.history` entry: what was last synced.
    pub live_revision: Option<String>,
    /// `status.operationState.finishedAt`.
    pub last_sync: Option<SystemTime>,
    /// `status.operationState.phase`.
    pub operation_phase: Reported<OperationPhase>,
    /// Whether the object carries `operation`: a sync is requested and not yet finished.
    pub operation_pending: bool,
    /// `spec.syncPolicy.automated`.
    pub policy: AutoSync,
    /// How many `status.conditions` it has.
    pub condition_count: u32,
    /// Where it stands against the attention rule, set by `AttentionTracker`.
    pub attention: Attention,
    /// `metadata.creationTimestamp`.
    pub created: Option<SystemTime>,
    /// Wave 29: `status.operationState` (phase, message, start and finish).
    pub last_operation: Option<OperationState>,
    /// Wave 29: who asked for the last operation (`status.operationState.operation.initiatedBy`).
    pub operation_by: Initiator,
    /// Wave 29: `status.operationState.retryCount`, when the controller retried.
    pub operation_retries: Option<u32>,
    /// Wave 29: set while a delete waits on finalizers (`metadata.deletionTimestamp`).
    pub deleting: Option<ArgoDeletion>,
    /// Wave 29: the `ApplicationSet` that owns this Application (`metadata.ownerReferences`).
    /// Its template wins: a change made here can be reverted by it.
    pub owner_set: Option<String>,
    /// Wave 29: the Applications this one declares (`status.resources` of kind `Application`):
    /// an app of apps.
    pub child_apps: Vec<String>,
    /// Wave 29: where Argo CD keeps each resource's health (`status.resourceHealthSource`).
    pub health_source: HealthSource,
}

/// A delete in progress on an Application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoDeletion {
    /// `metadata.deletionTimestamp`.
    pub since: SystemTime,
    /// `metadata.finalizers` still holding it, in the server's order.
    pub finalizers: Vec<String>,
}

/// Where Argo CD keeps each resource's health (`status.resourceHealthSource`). Argo CD 3 keeps
/// it outside the Application by default, so `status.resources[].health` is empty: the app shows
/// "not recorded", never a value of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealthSource {
    /// Not set, or `inline`: each resource's health is in `status.resources`.
    Inline,
    /// `appTree`: kept in Argo CD's resource tree, outside the object.
    AppTree,
    /// A value this version does not know, shown as reported.
    Other(String),
}

impl HealthSource {
    fn parse(text: Option<&str>) -> Self {
        match text {
            None | Some("inline") => Self::Inline,
            Some("appTree") => Self::AppTree,
            Some(other) => Self::Other(other.to_owned()),
        }
    }
}

impl ArgoAppRow {
    /// Parses one Application. Never fails: what cannot be read is `Absent` or `Unsupported`.
    #[expect(
        clippy::too_many_lines,
        reason = "one read per Application field, in the order of its status; split, it would hide the order"
    )]
    pub fn from_object(o: &CustomObject) -> Self {
        let status = |path: &[&str]| field_text(o, "status", path);
        let health = Reported::parse(status(&["health", "status"]), ArgoHealth::parse);
        let sync = Reported::parse(status(&["sync", "status"]), ArgoSync::parse);
        let spec = o.fields.get("spec");
        let sources = spec.map_or(0, |s| items(s, &["sources"]).len());
        let single = spec
            .and_then(|s| walk(s, &["source"]))
            .and_then(ArgoSource::read);
        let source_count = if sources > 0 {
            u32::try_from(sources).unwrap_or(u32::MAX)
        } else {
            u32::from(single.is_some())
        };
        let status_value = o.fields.get("status");
        let newest = status_value.and_then(|s| {
            items(s, &["history"])
                .iter()
                .max_by_key(|h| h.get("id").and_then(Value::as_i64).unwrap_or(i64::MIN))
        });
        let policy = match spec.and_then(|s| walk(s, &["syncPolicy", "automated"])) {
            // `enabled: false` turns the block off (argo-cd `SyncPolicyAutomated.Enabled`).
            Some(auto @ Value::Object(_))
                if auto.get("enabled").and_then(Value::as_bool) == Some(false) =>
            {
                AutoSync::Manual
            }
            Some(auto @ Value::Object(_)) => AutoSync::Automated {
                prune: auto.get("prune").and_then(Value::as_bool).unwrap_or(false),
                self_heal: auto
                    .get("selfHeal")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
            Some(
                Value::Null
                | Value::Bool(_)
                | Value::Number(_)
                | Value::String(_)
                | Value::Array(_),
            )
            | None => AutoSync::Manual,
        };
        let health_ref = &health;
        let sync_ref = &sync;
        Self {
            namespace: o.namespace.clone(),
            name: o.name.clone(),
            resource_version: o.resource_version.clone(),
            project: field_text(o, "spec", &["project"]).map(str::to_owned),
            attention: Attention::first_sight(health_ref, sync_ref),
            health,
            health_message: status(&["health", "message"]).map(str::to_owned),
            sync,
            source: if sources > 1 { None } else { single },
            source_count,
            destination: spec
                .and_then(|s| walk(s, &["destination"]))
                .map_or_else(ArgoDestination::default, ArgoDestination::read),
            git_revision: status(&["sync", "revision"]).map(str::to_owned),
            live_revision: newest
                .and_then(|h| text(h, &["revision"]))
                .map(str::to_owned),
            last_sync: status_value.and_then(|s| time(s, &["operationState", "finishedAt"])),
            operation_phase: Reported::parse(
                status(&["operationState", "phase"]),
                OperationPhase::parse,
            ),
            operation_pending: o
                .fields
                .get("operation")
                .is_some_and(|op| matches!(op, Value::Object(_))),
            policy,
            condition_count: status_value.map_or(0, |s| {
                u32::try_from(items(s, &["conditions"]).len()).unwrap_or(u32::MAX)
            }),
            created: o.created,
            last_operation: operation_of(o),
            operation_by: field(o, "status", &["operationState", "operation"])
                .map_or(Initiator::Unknown, initiator_of),
            operation_retries: status_value
                .and_then(|s| count(s, &["operationState", "retryCount"])),
            deleting: o.lifecycle.deleting_since.map(|since| ArgoDeletion {
                since,
                finalizers: o.lifecycle.finalizers.clone(),
            }),
            owner_set: o
                .lifecycle
                .owners
                .iter()
                .find(|w| w.kind == "ApplicationSet")
                .map(|w| w.name.clone()),
            child_apps: status_value.map_or_else(Vec::new, |s| {
                items(s, &["resources"])
                    .iter()
                    .filter(|r| text(r, &["kind"]) == Some("Application"))
                    .filter_map(|r| text(r, &["name"]).map(str::to_owned))
                    .collect()
            }),
            health_source: HealthSource::parse(status(&["resourceHealthSource"])),
        }
    }
}

fn operation_of(o: &CustomObject) -> Option<OperationState> {
    field(o, "status", &["operationState"]).map(|s| OperationState {
        phase: Reported::parse(text(s, &["phase"]), OperationPhase::parse),
        message: text(s, &["message"]).map(str::to_owned),
        started_at: time(s, &["startedAt"]),
        finished_at: time(s, &["finishedAt"]),
    })
}

/// A condition of an Application or `ApplicationSet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoCondition {
    /// `type`, the controller's own open string (for example `ComparisonError`).
    pub kind: String,
    /// `status` (`True`, `False`), present on `ApplicationSet` conditions only.
    pub status: Option<String>,
    /// `message`.
    pub message: Option<String>,
    /// `lastTransitionTime`.
    pub last_transition: Option<SystemTime>,
}

impl ArgoCondition {
    fn read_all(status: Option<&Value>) -> Vec<Self> {
        status.map_or_else(Vec::new, |s| {
            items(s, &["conditions"])
                .iter()
                .filter_map(|c| {
                    Some(Self {
                        kind: text(c, &["type"])?.to_owned(),
                        status: text(c, &["status"]).map(str::to_owned),
                        message: text(c, &["message"]).map(str::to_owned),
                        last_transition: time(c, &["lastTransitionTime"]),
                    })
                })
                .collect()
        })
    }
}

/// One resource of an Application, from `status.resources`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoResource {
    /// The API group (empty for the core group).
    pub group: String,
    /// The version.
    pub version: Option<String>,
    /// The kind.
    pub kind: String,
    /// The namespace, absent for a cluster-scoped kind.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// `status`: whether it matches Git.
    pub sync: Reported<ArgoSync>,
    /// `health.status`; absent for kinds Argo CD does not assess.
    pub health: Reported<ArgoHealth>,
    /// Whether the resource is a hook.
    pub hook: bool,
    /// Whether it would be pruned by a sync.
    pub requires_pruning: bool,
}

impl ArgoResource {
    fn read(value: &Value) -> Option<Self> {
        Some(Self {
            group: value
                .get("group")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            version: text(value, &["version"]).map(str::to_owned),
            kind: text(value, &["kind"])?.to_owned(),
            namespace: text(value, &["namespace"]).map(str::to_owned),
            name: text(value, &["name"])?.to_owned(),
            sync: Reported::parse(text(value, &["status"]), ArgoSync::parse),
            health: Reported::parse(text(value, &["health", "status"]), ArgoHealth::parse),
            hook: value.get("hook").and_then(Value::as_bool).unwrap_or(false),
            requires_pruning: value
                .get("requiresPruning")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

/// Who started a sync, from `status.history[].initiatedBy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Initiator {
    /// A person or token with this name.
    User {
        /// `initiatedBy.username`.
        username: String,
    },
    /// The automated sync policy.
    Automated,
    /// The history entry does not say.
    Unknown,
}

/// One entry of `status.history`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoHistoryEntry {
    /// `id`.
    pub id: i64,
    /// `revision`.
    pub revision: Option<String>,
    /// `deployedAt`.
    pub deployed_at: Option<SystemTime>,
    /// `source.path`, or the chart for a Helm source.
    pub source_path: Option<String>,
    /// `initiatedBy`.
    pub initiator: Initiator,
}

/// `status.operationState`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationState {
    /// `phase`.
    pub phase: Reported<OperationPhase>,
    /// `message`.
    pub message: Option<String>,
    /// `startedAt`.
    pub started_at: Option<SystemTime>,
    /// `finishedAt`.
    pub finished_at: Option<SystemTime>,
}

/// What the Application's status says differs from Git. Argo CD stores the sync status of each
/// resource, not the field-level difference (it computes that when asked), so the field detail is
/// `Unsupported` and says so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncSummary {
    /// How many resources `status.resources` lists.
    pub total: u32,
    /// How many are `Synced`.
    pub synced: u32,
    /// How many are `OutOfSync`.
    pub out_of_sync: u32,
    /// How many have another, unknown or no sync value.
    pub not_reported: u32,
    /// The `OutOfSync` resources, in the order Argo CD listed them.
    pub out_of_sync_resources: Vec<ArgoResource>,
    /// How many resources a sync would prune.
    pub requires_pruning: u32,
    /// Why there is no field-level difference.
    pub field_diff_unsupported: String,
}

/// An Application with everything the side pane and the expanded details show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoAppDetail {
    /// The list row.
    pub row: ArgoAppRow,
    /// `status.conditions`.
    pub conditions: Vec<ArgoCondition>,
    /// `status.resources`.
    pub resources: Vec<ArgoResource>,
    /// `status.history`, newest first.
    pub history: Vec<ArgoHistoryEntry>,
    /// `status.operationState`.
    pub operation: Option<OperationState>,
    /// The sync summary worked out from `resources`.
    pub summary: SyncSummary,
    /// The value of the refresh annotation while a refresh request is still pending.
    pub refresh_requested: Option<String>,
}

const FIELD_DIFF_REASON: &str = "Argo CD does not store field-level differences in the \
Application status; it computes them when asked, and this app does not ask";

impl ArgoAppDetail {
    /// Parses one Application with its details.
    pub fn from_object(o: &CustomObject) -> Self {
        let status = o.fields.get("status");
        let resources: Vec<ArgoResource> = status.map_or_else(Vec::new, |s| {
            items(s, &["resources"])
                .iter()
                .filter_map(ArgoResource::read)
                .collect()
        });
        let mut history: Vec<ArgoHistoryEntry> = status.map_or_else(Vec::new, |s| {
            items(s, &["history"])
                .iter()
                .filter_map(|h| {
                    Some(ArgoHistoryEntry {
                        id: h.get("id")?.as_i64()?,
                        revision: text(h, &["revision"]).map(str::to_owned),
                        deployed_at: time(h, &["deployedAt"]),
                        source_path: text(h, &["source", "path"])
                            .or_else(|| text(h, &["source", "chart"]))
                            .map(str::to_owned),
                        initiator: initiator_of(h),
                    })
                })
                .collect()
        });
        history.sort_by_key(|h| std::cmp::Reverse(h.id));
        let operation = operation_of(o);
        let summary = summarize(&resources);
        Self {
            row: ArgoAppRow::from_object(o),
            conditions: ArgoCondition::read_all(status),
            resources,
            history,
            operation,
            summary,
            refresh_requested: o
                .annotations
                .get("argocd.argoproj.io/refresh")
                .filter(|v| !v.is_empty())
                .cloned(),
        }
    }
}

fn initiator_of(history: &Value) -> Initiator {
    let Some(by) = history.get("initiatedBy") else {
        return Initiator::Unknown;
    };
    if by.get("automated").and_then(Value::as_bool) == Some(true) {
        return Initiator::Automated;
    }
    text(by, &["username"]).map_or(Initiator::Unknown, |username| Initiator::User {
        username: username.to_owned(),
    })
}

fn summarize(resources: &[ArgoResource]) -> SyncSummary {
    let mut synced = 0_u32;
    let mut out_of_sync = 0_u32;
    let mut not_reported = 0_u32;
    let mut pruning = 0_u32;
    let mut listed = Vec::new();
    for r in resources {
        match &r.sync {
            Reported::Value(ArgoSync::Synced) => synced += 1,
            Reported::Value(ArgoSync::OutOfSync) => {
                out_of_sync += 1;
                listed.push(r.clone());
            }
            Reported::Value(ArgoSync::Unknown)
            | Reported::Unsupported { .. }
            | Reported::Absent => {
                not_reported += 1;
            }
        }
        if r.requires_pruning {
            pruning += 1;
        }
    }
    SyncSummary {
        total: u32::try_from(resources.len()).unwrap_or(u32::MAX),
        synced,
        out_of_sync,
        not_reported,
        out_of_sync_resources: listed,
        requires_pruning: pruning,
        field_diff_unsupported: FIELD_DIFF_REASON.to_owned(),
    }
}

/// One row of the `ApplicationSets` list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoAppSetRow {
    /// The namespace.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// The version.
    pub resource_version: String,
    /// The generator kinds in `spec.generators`, as written (`list`, `git`, ...).
    pub generators: Vec<String>,
    /// `spec.template.spec.project`.
    pub template_project: Option<String>,
    /// How many applications `status.applicationStatus` lists.
    pub applications: Option<u32>,
    /// `status.conditions`.
    pub conditions: Vec<ArgoCondition>,
    /// The message of the `ErrorOccurred` condition when its status is `True`.
    pub error: Option<String>,
}

impl ArgoAppSetRow {
    /// Parses one `ApplicationSet`.
    pub fn from_object(o: &CustomObject) -> Self {
        let status = o.fields.get("status");
        let conditions = ArgoCondition::read_all(status);
        let error = conditions
            .iter()
            .find(|c| c.kind == "ErrorOccurred" && c.status.as_deref() == Some("True"))
            .map(|c| c.message.clone().unwrap_or_default());
        let mut generators = Vec::new();
        if let Some(spec) = o.fields.get("spec") {
            for generator in items(spec, &["generators"]) {
                if let Value::Object(map) = generator {
                    generators.extend(map.keys().filter(|k| *k != "selector").cloned());
                }
            }
        }
        Self {
            namespace: o.namespace.clone(),
            name: o.name.clone(),
            resource_version: o.resource_version.clone(),
            generators,
            template_project: field_text(o, "spec", &["template", "spec", "project"])
                .map(str::to_owned),
            applications: status
                .filter(|s| s.get("applicationStatus").is_some())
                .map(|s| u32::try_from(items(s, &["applicationStatus"]).len()).unwrap_or(u32::MAX)),
            conditions,
            error,
        }
    }
}

/// One row of the `AppProjects` list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoProjectRow {
    /// The namespace.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// The version.
    pub resource_version: String,
    /// `spec.description`.
    pub description: Option<String>,
    /// `spec.sourceRepos`.
    pub source_repos: Vec<String>,
    /// `spec.destinations`.
    pub destinations: Vec<ArgoDestination>,
}

impl ArgoProjectRow {
    /// Parses one `AppProject`.
    pub fn from_object(o: &CustomObject) -> Self {
        let spec = o.fields.get("spec");
        Self {
            namespace: o.namespace.clone(),
            name: o.name.clone(),
            resource_version: o.resource_version.clone(),
            description: field_text(o, "spec", &["description"]).map(str::to_owned),
            source_repos: spec.map_or_else(Vec::new, |s| {
                items(s, &["sourceRepos"])
                    .iter()
                    .filter_map(|r| r.as_str().map(str::to_owned))
                    .collect()
            }),
            destinations: spec.map_or_else(Vec::new, |s| {
                items(s, &["destinations"])
                    .iter()
                    .map(ArgoDestination::read)
                    .collect()
            }),
        }
    }
}
