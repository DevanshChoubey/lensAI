//! The `GitOps` list's other figures (Wave 29): facet counts that follow the other picks, and the
//! Sources and Projects modes. Every count here is worked out from what the controllers wrote;
//! a value this version does not know is counted as reported, never as healthy.

use super::argo::ArgoProjectRow;
use super::flux::FluxRow;
use super::flux_kinds::FluxResourceKind;
use super::gitops::{Cell, FluxState, GitOpsItem, GitOpsKind, flux_cell};
use super::gitops_view::{Facet, FacetGroup, FacetPicks, HealthSegment, SummaryTile};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

/// Whether `item` passes the tile (if one is picked) and every facet pick.
pub fn in_view(item: &GitOpsItem, tile: Option<SummaryTile>, picks: &FacetPicks) -> bool {
    tile.is_none_or(|t| t.matches(item)) && super::gitops_view::passes(item, picks)
}

/// The facet groups with a count per value: each group is counted over the items that pass the
/// tile and every other group's picks, so a pick never hides its own siblings. Every value any
/// item has is listed, with 0 when none in view has it. A group no item has a value in is left
/// out.
pub fn facet_counts(
    items: &[GitOpsItem],
    tile: Option<SummaryTile>,
    picks: &FacetPicks,
) -> Vec<Facet> {
    FacetGroup::ALL
        .iter()
        .filter_map(|group| {
            let mut others = picks.clone();
            others.remove(group);
            let mut values: BTreeMap<String, u32> = BTreeMap::new();
            for item in items {
                if let Some(v) = group.value_of(item) {
                    let n = values.entry(v).or_default();
                    if in_view(item, tile, &others) {
                        *n += 1;
                    }
                }
            }
            (!values.is_empty()).then(|| Facet {
                group: *group,
                values: values.into_iter().collect(),
            })
        })
        .collect()
}

/// One row of the Projects mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSummary {
    /// The project's name.
    pub name: String,
    /// Whether the `AppProject` itself was read; `false` when only an application names it.
    pub listed: bool,
    /// `spec.description`.
    pub description: Option<String>,
    /// How many Applications name it.
    pub applications: u32,
    /// How many `ApplicationSet` templates name it.
    pub sets: u32,
    /// Its Applications' health, each counted as reported.
    pub health: Vec<(HealthSegment, u32)>,
    /// `spec.destinations`, as `server or name, namespace`.
    pub destinations: Vec<String>,
}

/// The Projects mode: every `AppProject` read, then every project only an item names, in name
/// order.
pub fn project_summaries(projects: &[ArgoProjectRow], items: &[GitOpsItem]) -> Vec<ProjectSummary> {
    let mut names: BTreeSet<String> = projects.iter().map(|p| p.name.clone()).collect();
    names.extend(items.iter().filter_map(|i| i.project.clone()));
    names
        .into_iter()
        .map(|name| {
            let read = projects.iter().find(|p| p.name == name);
            let mine = items
                .iter()
                .filter(|i| i.project.as_deref() == Some(name.as_str()));
            let mut health: BTreeMap<HealthSegment, u32> = BTreeMap::new();
            let (mut applications, mut sets) = (0, 0);
            for item in mine {
                match item.kind {
                    GitOpsKind::Application => {
                        applications += 1;
                        *health.entry(HealthSegment::of(item)).or_default() += 1;
                    }
                    GitOpsKind::ApplicationSet => sets += 1,
                    GitOpsKind::Kustomization | GitOpsKind::HelmRelease => {}
                }
            }
            ProjectSummary {
                listed: read.is_some(),
                description: read.and_then(|p| p.description.clone()),
                destinations: read.map_or_else(Vec::new, |p| {
                    p.destinations
                        .iter()
                        .map(|d| {
                            let place = d
                                .server
                                .clone()
                                .or_else(|| d.name.clone())
                                .unwrap_or_else(|| "any cluster".to_owned());
                            match &d.namespace {
                                Some(ns) => format!("{place}, {ns}"),
                                None => place,
                            }
                        })
                        .collect()
                }),
                name,
                applications,
                sets,
                health: health.into_iter().collect(),
            }
        })
        .collect()
}

/// One row of the Sources mode: a Flux source and what it fetched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSummary {
    /// The source kind.
    pub kind: FluxResourceKind,
    /// Its namespace.
    pub namespace: Option<String>,
    /// Its name.
    pub name: String,
    /// Wave 30: `spec.url`, when the kind has one.
    pub url: Option<String>,
    /// The fetch state, from its Ready condition.
    pub state: Cell<FluxState>,
    /// The last fetched revision, as reported.
    pub revision: Option<String>,
    /// When the Ready condition last changed.
    pub fetched_since: Option<SystemTime>,
    /// `spec.interval`.
    pub interval: Option<String>,
    /// The Kustomizations and `HelmReleases` that name it, as `Kind name`.
    pub used_by: Vec<String>,
}

/// The Sources mode: each source with the Flux objects (of `flux`) whose `sourceRef` names it.
pub fn source_summaries(sources: &[FluxRow], flux: &[FluxRow]) -> Vec<SourceSummary> {
    sources
        .iter()
        .map(|s| {
            let used_by = flux
                .iter()
                .filter(|f| {
                    f.source_ref.as_ref().is_some_and(|r| {
                        r.kind == s.kind.kind_name()
                            && r.name == s.name
                            && r.namespace.as_ref().or(f.namespace.as_ref()) == s.namespace.as_ref()
                    })
                })
                .map(|f| format!("{} {}", f.kind.kind_name(), f.name))
                .collect();
            SourceSummary {
                kind: s.kind,
                namespace: s.namespace.clone(),
                name: s.name.clone(),
                url: s.url.clone(),
                state: flux_cell(s),
                revision: s.revision.value().cloned(),
                fetched_since: s.ready_since,
                interval: s.interval.clone(),
                used_by,
            }
        })
        .collect()
}
