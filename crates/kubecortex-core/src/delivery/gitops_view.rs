//! Wave 29: the figures over the `GitOps` list: the summary counts (which double as filters), the
//! health bar, and the counted facets. Every figure is counted here from [`GitOpsItem`]s, so the
//! screen counts nothing (rule C5). A value this version does not know, and "no value", get their
//! own segment and facet entry and are never counted as healthy.

use super::gitops::{Cell, FluxState, GitOpsItem, GitOpsKind, Lifecycle, Urgency};
use crate::operators::{ArgoHealth, ArgoSync};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The summary counts at the top of the list. Each one but `All` is a filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SummaryTile {
    /// Every item.
    All,
    /// Argo CD sync `OutOfSync`.
    OutOfSync,
    /// Argo CD health `Degraded`, or a Flux object failing (not suspended).
    DegradedOrFailing,
    /// Argo CD health `Suspended`, or Flux `spec.suspend`.
    Suspended,
    /// Argo CD health `Progressing`, or Flux reconciling.
    Progressing,
}

impl SummaryTile {
    /// The tiles in the mock's order.
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::OutOfSync,
        Self::DegradedOrFailing,
        Self::Suspended,
        Self::Progressing,
    ];

    /// The words under the count.
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::OutOfSync => "Out of sync",
            Self::DegradedOrFailing => "Degraded or failing",
            Self::Suspended => "Suspended",
            Self::Progressing => "Progressing",
        }
    }

    /// Whether `item` is counted under this tile. A Terminating Application has no sync or
    /// health cell, so it counts under `All` only.
    pub fn matches(self, item: &GitOpsItem) -> bool {
        match self {
            Self::All => true,
            Self::OutOfSync => item.sync == Cell::Value(ArgoSync::OutOfSync),
            Self::DegradedOrFailing => {
                item.health == Cell::Value(ArgoHealth::Degraded)
                    || item.flux == Cell::Value(FluxState::Failing)
            }
            Self::Suspended => {
                item.health == Cell::Value(ArgoHealth::Suspended)
                    || item.flux == Cell::Value(FluxState::Suspended)
            }
            Self::Progressing => {
                item.health == Cell::Value(ArgoHealth::Progressing)
                    || item.flux == Cell::Value(FluxState::Reconciling)
            }
        }
    }
}

/// One segment of the health bar. Every item falls in exactly one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HealthSegment {
    /// Argo CD `Healthy`.
    Healthy,
    /// Flux `Ready`.
    FluxReady,
    /// Argo CD `Progressing`.
    Progressing,
    /// Flux reconciling.
    FluxReconciling,
    /// Argo CD `Degraded`.
    Degraded,
    /// Flux failing.
    FluxFailing,
    /// Argo CD `Missing`.
    Missing,
    /// Argo CD `Suspended`.
    Suspended,
    /// Flux suspended.
    FluxSuspended,
    /// Being deleted.
    Terminating,
    /// Argo CD `Unknown`: the controller itself could not tell.
    Unknown,
    /// No value: an `ApplicationSet`, none recorded, or no `Ready` condition.
    NoValue,
    /// A value this version does not know, as reported.
    Unsupported(String),
}

impl HealthSegment {
    /// The legend's words.
    pub fn label(&self) -> String {
        match self {
            Self::Healthy => "Healthy".to_owned(),
            Self::FluxReady => "Flux ready".to_owned(),
            Self::Progressing => "Progressing".to_owned(),
            Self::FluxReconciling => "Flux reconciling".to_owned(),
            Self::Degraded => "Degraded".to_owned(),
            Self::FluxFailing => "Flux failing".to_owned(),
            Self::Missing => "Missing".to_owned(),
            Self::Suspended => "Suspended".to_owned(),
            Self::FluxSuspended => "Flux suspended".to_owned(),
            Self::Terminating => "Terminating".to_owned(),
            Self::Unknown => "Unknown".to_owned(),
            Self::NoValue => "No health value".to_owned(),
            Self::Unsupported(reason) => format!("Unsupported: {reason}"),
        }
    }

    /// The segment of one item.
    pub fn of(item: &GitOpsItem) -> Self {
        if item.lifecycle == Lifecycle::Terminating {
            return Self::Terminating;
        }
        match (&item.health, &item.flux) {
            (Cell::Value(h), _) => match h {
                ArgoHealth::Healthy => Self::Healthy,
                ArgoHealth::Progressing => Self::Progressing,
                ArgoHealth::Degraded => Self::Degraded,
                ArgoHealth::Suspended => Self::Suspended,
                ArgoHealth::Missing => Self::Missing,
                ArgoHealth::Unknown => Self::Unknown,
            },
            (Cell::Unsupported(reason), _) | (_, Cell::Unsupported(reason)) => {
                Self::Unsupported(reason.clone())
            }
            (_, Cell::Value(f)) => match f {
                FluxState::Ready => Self::FluxReady,
                FluxState::Failing => Self::FluxFailing,
                FluxState::Reconciling => Self::FluxReconciling,
                FluxState::Suspended => Self::FluxSuspended,
                FluxState::NoCondition => Self::NoValue,
            },
            (Cell::NotRecorded | Cell::NotApplicable, Cell::NotRecorded | Cell::NotApplicable) => {
                Self::NoValue
            }
        }
    }
}

/// The counts over a list of items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitOpsSummary {
    /// How many items in all.
    pub total: u32,
    /// How many of each kind, in kind order; kinds with none are left out.
    pub by_kind: Vec<(GitOpsKind, u32)>,
    /// The count under each tile, in [`SummaryTile::ALL`] order.
    pub tiles: Vec<(SummaryTile, u32)>,
    /// The health bar: each segment with its count, in segment order; empty ones left out.
    pub segments: Vec<(HealthSegment, u32)>,
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl GitOpsSummary {
    /// Counts `items`.
    pub fn of(items: &[GitOpsItem]) -> Self {
        let mut by_kind: BTreeMap<GitOpsKind, u32> = BTreeMap::new();
        let mut segments: BTreeMap<HealthSegment, u32> = BTreeMap::new();
        for item in items {
            *by_kind.entry(item.kind).or_default() += 1;
            *segments.entry(HealthSegment::of(item)).or_default() += 1;
        }
        Self {
            total: count(items.len()),
            by_kind: by_kind.into_iter().collect(),
            tiles: SummaryTile::ALL
                .iter()
                .map(|t| (*t, count(items.iter().filter(|i| t.matches(i)).count())))
                .collect(),
            segments: segments.into_iter().collect(),
        }
    }

    /// The count under `tile`.
    pub fn tile(&self, tile: SummaryTile) -> u32 {
        self.tiles
            .iter()
            .find(|(t, _)| *t == tile)
            .map_or(0, |(_, n)| *n)
    }
}

/// A facet group of the list's filter column, in the mock's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FacetGroup {
    /// Argo CD or Flux.
    Tool,
    /// The kind.
    Kind,
    /// Active or Terminating.
    Lifecycle,
    /// Argo CD sync.
    Sync,
    /// Argo CD health.
    Health,
    /// Flux state.
    FluxState,
    /// Argo CD sync policy.
    Policy,
    /// Argo CD project.
    Project,
    /// The namespace it deploys to.
    Destination,
}

impl FacetGroup {
    /// The groups in order.
    pub const ALL: [Self; 9] = [
        Self::Tool,
        Self::Kind,
        Self::Lifecycle,
        Self::Sync,
        Self::Health,
        Self::FluxState,
        Self::Policy,
        Self::Project,
        Self::Destination,
    ];

    /// The group's heading.
    pub fn label(self) -> &'static str {
        match self {
            Self::Tool => "Tool",
            Self::Kind => "Kind",
            Self::Lifecycle => "Lifecycle",
            Self::Sync => "Sync",
            Self::Health => "Health",
            Self::FluxState => "Flux state",
            Self::Policy => "Sync policy",
            Self::Project => "Project",
            Self::Destination => "Destination namespace",
        }
    }

    /// The value `item` has in this group, or `None` when the group does not apply to it (an
    /// `ApplicationSet` has no health, Flux has no project). A value this version does not
    /// know is its reported text.
    pub fn value_of(self, item: &GitOpsItem) -> Option<String> {
        match self {
            Self::Tool => Some(item.tool().label().to_owned()),
            Self::Kind => Some(item.kind.label().to_owned()),
            Self::Lifecycle => Some(
                match item.lifecycle {
                    Lifecycle::Active => "Active",
                    Lifecycle::Terminating => "Terminating",
                }
                .to_owned(),
            ),
            Self::Sync => cell_value(&item.sync, |s| sync_word(*s).to_owned()),
            Self::Health => cell_value(&item.health, |h| health_word(*h).to_owned()),
            Self::FluxState => cell_value(&item.flux, |f| f.label().to_owned()),
            Self::Policy => cell_value(&item.policy, |p| p.label().to_owned()),
            Self::Project => item.project.clone(),
            Self::Destination => item.destination.clone(),
        }
    }
}

fn cell_value<T>(cell: &Cell<T>, word: impl Fn(&T) -> String) -> Option<String> {
    match cell {
        Cell::Value(v) => Some(word(v)),
        Cell::Unsupported(reason) => Some(reason.clone()),
        Cell::NotRecorded => Some("Not recorded".to_owned()),
        Cell::NotApplicable => None,
    }
}

/// The upstream word for a sync value.
pub fn sync_word(s: ArgoSync) -> &'static str {
    match s {
        ArgoSync::Synced => "Synced",
        ArgoSync::OutOfSync => "OutOfSync",
        ArgoSync::Unknown => "Unknown",
    }
}

/// The upstream word for a health value.
pub fn health_word(h: ArgoHealth) -> &'static str {
    match h {
        ArgoHealth::Healthy => "Healthy",
        ArgoHealth::Progressing => "Progressing",
        ArgoHealth::Degraded => "Degraded",
        ArgoHealth::Suspended => "Suspended",
        ArgoHealth::Missing => "Missing",
        ArgoHealth::Unknown => "Unknown",
    }
}

/// One facet group with its values and how many items have each, values in name order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facet {
    /// The group.
    pub group: FacetGroup,
    /// Each value with its count.
    pub values: Vec<(String, u32)>,
}

/// The counted facets of `items`, in group order; a group no item has a value in is left out.
pub fn facets(items: &[GitOpsItem]) -> Vec<Facet> {
    FacetGroup::ALL
        .iter()
        .filter_map(|group| {
            let mut values: BTreeMap<String, u32> = BTreeMap::new();
            for item in items {
                if let Some(v) = group.value_of(item) {
                    *values.entry(v).or_default() += 1;
                }
            }
            (!values.is_empty()).then(|| Facet {
                group: *group,
                values: values.into_iter().collect(),
            })
        })
        .collect()
}

/// The facet values picked, per group.
pub type FacetPicks = BTreeMap<FacetGroup, BTreeSet<String>>;

/// Whether `item` passes the picks: every group with a pick must match (AND across groups), any
/// picked value in a group will do (OR within). An item with no value in a picked group fails.
pub fn passes(item: &GitOpsItem, picks: &FacetPicks) -> bool {
    picks.iter().all(|(group, picked)| {
        picked.is_empty() || group.value_of(item).is_some_and(|v| picked.contains(&v))
    })
}

/// Whether `item` is urgent enough for the Needs attention list: a failure, a deletion, or a
/// health or sync the user should look at.
pub fn needs_attention(item: &GitOpsItem) -> bool {
    match item.urgency {
        Urgency::Failed | Urgency::Degraded | Urgency::Missing | Urgency::OutOfSync => true,
        Urgency::Terminating
        | Urgency::Suspended
        | Urgency::Progressing
        | Urgency::Unknown
        | Urgency::Settled => false,
    }
}
