//! Wave 29: Argo CD Applications and `ApplicationSets` and Flux Kustomizations and
//! `HelmReleases` as one list (`#screen=argo-apps` in `design/mock/index.html`). Each object
//! becomes a [`GitOpsItem`] whose cells say what the controller reported, or that there is no
//! value for this kind ("not applicable") or none recorded. The urgency order, the "Sync failed"
//! badge and the activity line are worked out here, never on screen (rule C5).

use super::argo::{ArgoAppRow, ArgoAppSetRow, AutoSync, OperationPhase};
use super::flux::FluxRow;
use super::flux_kinds::FluxResourceKind;
use super::reported::Reported;
use crate::operators::{ArgoHealth, ArgoSync, FluxReady};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// Which delivery tool an object belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GitOpsTool {
    /// Argo CD.
    ArgoCd,
    /// Flux.
    Flux,
}

impl GitOpsTool {
    /// The tool's name, as its project writes it.
    pub fn label(self) -> &'static str {
        match self {
            Self::ArgoCd => "Argo CD",
            Self::Flux => "Flux",
        }
    }
}

/// The kinds the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GitOpsKind {
    /// Argo CD `Application`.
    Application,
    /// Argo CD `ApplicationSet`.
    ApplicationSet,
    /// Flux `Kustomization`.
    Kustomization,
    /// Flux `HelmRelease`.
    HelmRelease,
}

impl GitOpsKind {
    /// The kind as written in `kind:`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Application => "Application",
            Self::ApplicationSet => "ApplicationSet",
            Self::Kustomization => "Kustomization",
            Self::HelmRelease => "HelmRelease",
        }
    }

    /// The tool the kind belongs to.
    pub fn tool(self) -> GitOpsTool {
        match self {
            Self::Application | Self::ApplicationSet => GitOpsTool::ArgoCd,
            Self::Kustomization | Self::HelmRelease => GitOpsTool::Flux,
        }
    }
}

/// Whether the object is being deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Lifecycle {
    /// Not being deleted.
    Active,
    /// `metadata.deletionTimestamp` is set; finalizers hold it.
    Terminating,
}

/// A status cell: the controller's value, a value this version does not know (shown as
/// reported), none recorded, or a kind that has no such value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Cell<T> {
    /// The controller's value.
    Value(T),
    /// A value this version does not know, as reported.
    Unsupported(String),
    /// The kind has this value but the object records none.
    NotRecorded,
    /// The kind has no such value (an `ApplicationSet` has no health; Flux has no Argo sync).
    NotApplicable,
}

impl<T: Clone> Cell<T> {
    fn of(reported: &Reported<T>) -> Self {
        match reported {
            Reported::Value(v) => Self::Value(v.clone()),
            Reported::Unsupported { reason } => Self::Unsupported(reason.clone()),
            Reported::Absent => Self::NotRecorded,
        }
    }
}

/// A Flux object's state, from its `Ready` condition and `spec.suspend`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FluxState {
    /// `Ready` is `True`.
    Ready,
    /// `Ready` is `False`.
    Failing,
    /// `Ready` is `Unknown`: the controller is reconciling.
    Reconciling,
    /// `spec.suspend` is true: the controller ignores it.
    Suspended,
    /// No `Ready` condition yet.
    NoCondition,
}

impl FluxState {
    /// The words for the state.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::Failing => "Failing",
            Self::Reconciling => "Reconciling",
            Self::Suspended => "Suspended",
            Self::NoCondition => "No Ready condition",
        }
    }
}

/// An Argo CD Application's sync policy, as the list's facet names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PolicyKind {
    /// No automated sync.
    Manual,
    /// Automated sync, self-heal off.
    Automated,
    /// Automated sync with self-heal.
    SelfHeal,
}

impl PolicyKind {
    /// The words for the policy.
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::Automated => "Automated, self-heal off",
            Self::SelfHeal => "Automated, self-heal on",
        }
    }
}

/// How urgent an object is, most urgent first (the mock's default sort: failed last operation,
/// Terminating, Degraded, Missing, `OutOfSync`, Suspended, Progressing, unknown values, settled).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Urgency {
    /// The last operation or apply failed.
    Failed,
    /// Being deleted.
    Terminating,
    /// Health `Degraded`.
    Degraded,
    /// Health `Missing`.
    Missing,
    /// Sync `OutOfSync`.
    OutOfSync,
    /// Suspended (Argo CD health or Flux `spec.suspend`).
    Suspended,
    /// Health `Progressing`, or Flux reconciling.
    Progressing,
    /// A value this version does not know, or no value recorded.
    Unknown,
    /// Nothing to act on.
    Settled,
}

/// What happened last to an object, for the list's Activity column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GitOpsEvent {
    /// An Argo CD operation is running.
    SyncRunning,
    /// The last Argo CD operation failed (`Failed` or `Error`).
    SyncFailed {
        /// `status.operationState.retryCount`.
        retries: Option<u32>,
    },
    /// The last Argo CD operation succeeded.
    Deployed,
    /// An Argo CD operation is being terminated.
    SyncTerminating,
    /// The operation phase is not one this version knows.
    OperationUnsupported(String),
    /// No operation has run on this Application.
    NeverSynced,
    /// A Flux object applied this revision.
    Applied(Option<String>),
    /// A Flux object's last apply failed.
    ApplyFailed,
    /// A Flux object's `Ready` changed to this state.
    StatusChanged(FluxState),
    /// A delete is waiting on finalizers.
    PendingDeletion,
    /// An `ApplicationSet` generated this many Applications.
    Generated(Option<u32>),
}

impl GitOpsEvent {
    /// The words for the event, without its time.
    pub fn words(&self) -> String {
        match self {
            Self::SyncRunning => "Sync attempt running".to_owned(),
            Self::SyncFailed { retries: Some(n) } if *n > 0 => {
                format!("Sync attempt failed, retried {n} times")
            }
            Self::SyncFailed { .. } => "Sync attempt failed".to_owned(),
            Self::Deployed => "Deployed".to_owned(),
            Self::SyncTerminating => "Sync being terminated".to_owned(),
            Self::OperationUnsupported(reason) => format!("Last operation: {reason}"),
            Self::NeverSynced => "No sync has run".to_owned(),
            Self::Applied(Some(rev)) => format!("Applied {rev}"),
            Self::Applied(None) => "Applied".to_owned(),
            Self::ApplyFailed => "Apply attempt failed".to_owned(),
            Self::StatusChanged(state) => {
                format!("Status changed ({})", state.label().to_lowercase())
            }
            Self::PendingDeletion => "Pending deletion".to_owned(),
            Self::Generated(Some(n)) => format!("Generated {n} applications"),
            Self::Generated(None) => "Generated applications".to_owned(),
        }
    }

    /// Whether the event is a failure (shown in the failure colour).
    pub fn is_failure(&self) -> bool {
        match self {
            Self::SyncFailed { .. } | Self::ApplyFailed => true,
            Self::SyncRunning
            | Self::Deployed
            | Self::SyncTerminating
            | Self::OperationUnsupported(_)
            | Self::NeverSynced
            | Self::Applied(_)
            | Self::StatusChanged(_)
            | Self::PendingDeletion
            | Self::Generated(_) => false,
        }
    }
}

/// The last event and when it happened (`None` when the status records no time).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastEvent {
    /// What happened.
    pub kind: GitOpsEvent,
    /// When, as the status records it.
    pub at: Option<SystemTime>,
}

/// Where an object's manifests come from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLine {
    /// The repository URL, or the Flux source reference (`Kind/name`).
    pub repo: Option<String>,
    /// The branch, tag or chart revision it targets.
    pub revision: Option<String>,
    /// The path or chart in the repository.
    pub path: Option<String>,
    /// How many sources an Argo CD Application has, when more than one.
    pub more: Option<u32>,
}

/// One row of the `GitOps` applications list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitOpsItem {
    /// The kind (and so the tool).
    pub kind: GitOpsKind,
    /// The object's namespace.
    pub namespace: Option<String>,
    /// Its name.
    pub name: String,
    /// The version an action binds to.
    pub resource_version: String,
    /// Argo CD `spec.project`; `None` for Flux.
    pub project: Option<String>,
    /// The namespace it deploys to.
    pub destination: Option<String>,
    /// Whether it is being deleted.
    pub lifecycle: Lifecycle,
    /// Argo CD sync.
    pub sync: Cell<ArgoSync>,
    /// Argo CD health: the controller's verdict, never one of this app's.
    pub health: Cell<ArgoHealth>,
    /// Flux state.
    pub flux: Cell<FluxState>,
    /// Argo CD sync policy.
    pub policy: Cell<PolicyKind>,
    /// Where it comes from.
    pub source: SourceLine,
    /// The last operation or apply failed, whatever the sync status says.
    pub sync_failed: bool,
    /// Where it sorts.
    pub urgency: Urgency,
    /// The last event.
    pub activity: LastEvent,
    /// The `ApplicationSet` that generated it, or the Application that declares it.
    pub parent: Option<String>,
}

impl GitOpsItem {
    /// The tool.
    pub fn tool(&self) -> GitOpsTool {
        self.kind.tool()
    }

    /// The list key: `namespace/name` for an Argo CD Application (the key the Wave 10 list
    /// used, so ticks and open panes carry over), `Kind/namespace/name` for the other kinds.
    pub fn key(&self) -> String {
        let ns = self.namespace.as_deref().unwrap_or("");
        match self.kind {
            GitOpsKind::Application => format!("{ns}/{}", self.name),
            GitOpsKind::ApplicationSet | GitOpsKind::Kustomization | GitOpsKind::HelmRelease => {
                format!("{}/{ns}/{}", self.kind.label(), self.name)
            }
        }
    }

    fn of_app(app: &ArgoAppRow, parents: &[(String, String)]) -> Self {
        let terminating = app.deleting.is_some();
        let op = &app.operation_phase;
        let sync_failed = matches!(
            op,
            Reported::Value(OperationPhase::Failed | OperationPhase::Error)
        );
        let (sync, health) = if terminating {
            (Cell::NotApplicable, Cell::NotApplicable)
        } else {
            (Cell::of(&app.sync), Cell::of(&app.health))
        };
        let activity = if let Some(deleting) = &app.deleting {
            LastEvent {
                kind: GitOpsEvent::PendingDeletion,
                at: Some(deleting.since),
            }
        } else {
            app_activity(app)
        };
        let parent = app.owner_set.clone().or_else(|| {
            parents
                .iter()
                .find(|(_, child)| *child == app.name)
                .map(|(parent, _)| parent.clone())
        });
        let mut item = Self {
            kind: GitOpsKind::Application,
            namespace: app.namespace.clone(),
            name: app.name.clone(),
            resource_version: app.resource_version.clone(),
            project: app.project.clone(),
            destination: app.destination.namespace.clone(),
            lifecycle: if terminating {
                Lifecycle::Terminating
            } else {
                Lifecycle::Active
            },
            sync,
            health,
            flux: Cell::NotApplicable,
            policy: Cell::Value(match app.policy {
                AutoSync::Manual => PolicyKind::Manual,
                AutoSync::Automated {
                    self_heal: false, ..
                } => PolicyKind::Automated,
                AutoSync::Automated {
                    self_heal: true, ..
                } => PolicyKind::SelfHeal,
            }),
            source: SourceLine {
                repo: app.source.as_ref().map(|s| s.repo_url.clone()),
                revision: app.source.as_ref().and_then(|s| s.target_revision.clone()),
                path: app
                    .source
                    .as_ref()
                    .and_then(|s| s.path.clone().or_else(|| s.chart.clone())),
                more: (app.source_count > 1).then_some(app.source_count),
            },
            sync_failed,
            urgency: Urgency::Settled,
            activity,
            parent,
        };
        item.urgency = urgency_of(&item);
        item
    }

    fn of_set(set: &ArgoAppSetRow) -> Self {
        let mut item = Self {
            kind: GitOpsKind::ApplicationSet,
            namespace: set.namespace.clone(),
            name: set.name.clone(),
            resource_version: set.resource_version.clone(),
            project: set.template_project.clone(),
            destination: None,
            lifecycle: Lifecycle::Active,
            sync: Cell::NotApplicable,
            health: Cell::NotApplicable,
            flux: Cell::NotApplicable,
            policy: Cell::NotApplicable,
            source: SourceLine::default(),
            sync_failed: set.error.is_some(),
            urgency: Urgency::Settled,
            activity: LastEvent {
                kind: GitOpsEvent::Generated(set.applications),
                at: None,
            },
            parent: None,
        };
        item.urgency = urgency_of(&item);
        item
    }

    fn of_flux(row: &FluxRow) -> Option<Self> {
        let kind = match row.kind {
            FluxResourceKind::Kustomization => GitOpsKind::Kustomization,
            FluxResourceKind::HelmRelease => GitOpsKind::HelmRelease,
            FluxResourceKind::GitRepository
            | FluxResourceKind::OciRepository
            | FluxResourceKind::HelmRepository
            | FluxResourceKind::HelmChart
            | FluxResourceKind::Bucket
            | FluxResourceKind::ImageRepository
            | FluxResourceKind::ImagePolicy
            | FluxResourceKind::ImageUpdateAutomation
            | FluxResourceKind::Alert
            | FluxResourceKind::Provider
            | FluxResourceKind::Receiver => return None,
        };
        let flux = flux_cell(row);
        let failing = matches!(flux, Cell::Value(FluxState::Failing));
        let activity = LastEvent {
            kind: match &flux {
                Cell::Value(FluxState::Failing) => GitOpsEvent::ApplyFailed,
                Cell::Value(FluxState::Ready) => {
                    GitOpsEvent::Applied(row.revision.value().cloned())
                }
                Cell::Value(
                    state
                    @ (FluxState::Suspended | FluxState::Reconciling | FluxState::NoCondition),
                ) => GitOpsEvent::StatusChanged(state.clone()),
                Cell::Unsupported(reason) => GitOpsEvent::OperationUnsupported(reason.clone()),
                Cell::NotRecorded | Cell::NotApplicable => {
                    GitOpsEvent::StatusChanged(FluxState::NoCondition)
                }
            },
            at: row.ready_since,
        };
        let source = SourceLine {
            repo: row
                .source_ref
                .as_ref()
                .map(|s| format!("{}/{}", s.kind, s.name)),
            revision: None,
            path: row.target.as_ref().map(|t| t.value.clone()),
            more: None,
        };
        let mut item = Self {
            kind,
            namespace: row.namespace.clone(),
            name: row.name.clone(),
            resource_version: row.resource_version.clone(),
            project: None,
            destination: row.destination.clone(),
            lifecycle: Lifecycle::Active,
            sync: Cell::NotApplicable,
            health: Cell::NotApplicable,
            flux,
            policy: Cell::NotApplicable,
            source,
            sync_failed: failing,
            urgency: Urgency::Settled,
            activity,
            parent: None,
        };
        item.urgency = urgency_of(&item);
        Some(item)
    }
}

pub(super) fn flux_cell(row: &FluxRow) -> Cell<FluxState> {
    if row.suspended {
        return Cell::Value(FluxState::Suspended);
    }
    match &row.ready {
        Reported::Value(FluxReady::True { .. }) => Cell::Value(FluxState::Ready),
        Reported::Value(FluxReady::False { .. }) => Cell::Value(FluxState::Failing),
        Reported::Value(FluxReady::Unknown { .. }) => Cell::Value(FluxState::Reconciling),
        Reported::Value(FluxReady::Absent) | Reported::Absent => {
            Cell::Value(FluxState::NoCondition)
        }
        Reported::Unsupported { reason } => Cell::Unsupported(reason.clone()),
    }
}

fn app_activity(app: &ArgoAppRow) -> LastEvent {
    let op = app.last_operation.as_ref();
    let started = op.and_then(|o| o.started_at);
    let finished = op.and_then(|o| o.finished_at).or(app.last_sync);
    match &app.operation_phase {
        Reported::Value(OperationPhase::Running) => LastEvent {
            kind: GitOpsEvent::SyncRunning,
            at: started,
        },
        Reported::Value(OperationPhase::Terminating) => LastEvent {
            kind: GitOpsEvent::SyncTerminating,
            at: started,
        },
        Reported::Value(OperationPhase::Failed | OperationPhase::Error) => LastEvent {
            kind: GitOpsEvent::SyncFailed {
                retries: app.operation_retries,
            },
            at: finished,
        },
        Reported::Value(OperationPhase::Succeeded) => LastEvent {
            kind: GitOpsEvent::Deployed,
            at: finished,
        },
        Reported::Unsupported { reason } => LastEvent {
            kind: GitOpsEvent::OperationUnsupported(reason.clone()),
            at: finished,
        },
        Reported::Absent => LastEvent {
            kind: GitOpsEvent::NeverSynced,
            at: None,
        },
    }
}

/// Where an item sorts. One rule over every cell, so the order never depends on the screen.
fn urgency_of(item: &GitOpsItem) -> Urgency {
    if item.sync_failed {
        return Urgency::Failed;
    }
    if item.lifecycle == Lifecycle::Terminating {
        return Urgency::Terminating;
    }
    let health = match &item.health {
        Cell::Value(ArgoHealth::Degraded) => Some(Urgency::Degraded),
        Cell::Value(ArgoHealth::Missing) => Some(Urgency::Missing),
        Cell::Value(ArgoHealth::Suspended) => Some(Urgency::Suspended),
        Cell::Value(ArgoHealth::Progressing) => Some(Urgency::Progressing),
        Cell::Value(ArgoHealth::Unknown) | Cell::Unsupported(_) | Cell::NotRecorded => {
            Some(Urgency::Unknown)
        }
        Cell::Value(ArgoHealth::Healthy) | Cell::NotApplicable => None,
    };
    if matches!(health, Some(Urgency::Degraded | Urgency::Missing)) {
        return health.unwrap_or(Urgency::Settled);
    }
    if item.sync == Cell::Value(ArgoSync::OutOfSync) {
        return Urgency::OutOfSync;
    }
    let flux = match &item.flux {
        Cell::Value(FluxState::Suspended) => Some(Urgency::Suspended),
        Cell::Value(FluxState::Reconciling) => Some(Urgency::Progressing),
        Cell::Value(FluxState::NoCondition) | Cell::Unsupported(_) | Cell::NotRecorded => {
            Some(Urgency::Unknown)
        }
        Cell::Value(FluxState::Ready | FluxState::Failing) | Cell::NotApplicable => None,
    };
    let sync_unknown = matches!(
        item.sync,
        Cell::Value(ArgoSync::Unknown) | Cell::Unsupported(_) | Cell::NotRecorded
    )
    .then_some(Urgency::Unknown);
    [health, flux, sync_unknown]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(Urgency::Settled)
}

/// Every Application, `ApplicationSet`, Kustomization and `HelmRelease` as one list, most urgent
/// first, then by name, kind and namespace (a stable, total order: rule A7). Flux rows of other
/// kinds are left out.
pub fn gitops_items(
    apps: &[ArgoAppRow],
    sets: &[ArgoAppSetRow],
    flux: &[FluxRow],
) -> Vec<GitOpsItem> {
    let parents: Vec<(String, String)> = apps
        .iter()
        .flat_map(|a| a.child_apps.iter().map(|c| (a.name.clone(), c.clone())))
        .collect();
    let mut items: Vec<GitOpsItem> = apps
        .iter()
        .map(|a| GitOpsItem::of_app(a, &parents))
        .chain(sets.iter().map(GitOpsItem::of_set))
        .chain(flux.iter().filter_map(GitOpsItem::of_flux))
        .collect();
    sort_by_urgency(&mut items);
    items
}

/// Sorts most urgent first, then by name, kind and namespace.
pub fn sort_by_urgency(items: &mut [GitOpsItem]) {
    items.sort_by(|a, b| {
        a.urgency
            .cmp(&b.urgency)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.namespace.cmp(&b.namespace))
    });
}

/// Sorts by name, then kind and namespace.
pub fn sort_by_name(items: &mut [GitOpsItem]) {
    items.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.namespace.cmp(&b.namespace))
    });
}

/// The newest events across `items`, newest first, at most `limit`; events with no recorded
/// time are left out (they cannot be placed in time). Ties keep the list's order.
pub fn recent_events(items: &[GitOpsItem], limit: usize) -> Vec<&GitOpsItem> {
    let mut timed: Vec<&GitOpsItem> = items.iter().filter(|i| i.activity.at.is_some()).collect();
    timed.sort_by_key(|i| std::cmp::Reverse(i.activity.at));
    timed.truncate(limit);
    timed
}
