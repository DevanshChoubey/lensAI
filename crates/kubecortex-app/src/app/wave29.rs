//! The reads Wave 29 adds to the Delivery screens: Argo CD `ApplicationSets` and `AppProjects`,
//! and the Flux sources (Git, OCI and Helm repositories). Like the Wave 10 watches in
//! [`super::wave11`], they are opened while a screen that shows them is up, follow the namespace
//! scope, and are dropped otherwise (rule D4). A refresh reopens them; until they answer the
//! screen says it is loading, never an empty list (rule A1).

use super::wave4::Opened;
use crate::screens::ops::{FLUX_SOURCE_KINDS, Listing};
use crate::shell::{OpsScreen, Screen};
use kubecortex_api::{Api, MappedWatch};
use kubecortex_core::{
    ArgoAppSetRow, ArgoProjectRow, ContextId, CustomObject, FluxResourceKind, FluxRow,
    NamespaceScope, QueryResult,
};
use std::sync::Arc;
use std::time::SystemTime;

type Rows<T> = MappedWatch<CustomObject, T>;
type Latest<T> = Option<Arc<QueryResult<Vec<T>>>>;

/// The Wave 29 watches and their answers for this frame.
#[derive(Default)]
pub(super) struct Wave29 {
    sets: Option<Opened<Rows<ArgoAppSetRow>>>,
    projects: Option<Opened<Rows<ArgoProjectRow>>>,
    sources: Vec<(FluxResourceKind, Opened<Rows<FluxRow>>)>,
    latest_sets: Latest<ArgoAppSetRow>,
    latest_projects: Latest<ArgoProjectRow>,
    latest_sources: Vec<(FluxResourceKind, Latest<FluxRow>, SystemTime)>,
}

/// Whether `screen` shows the Wave 29 reads: the Delivery home (sources strip) and the `GitOps`
/// applications list (`ApplicationSet` rows, Sources and Projects modes).
fn wanted(screen: Screen) -> bool {
    let Screen::Ops(screen) = screen else {
        return false;
    };
    match screen {
        OpsScreen::DeliveryHome | OpsScreen::ArgoApps => true,
        OpsScreen::Flux
        | OpsScreen::Rollouts
        | OpsScreen::ScalingHome
        | OpsScreen::Keda
        | OpsScreen::Vpa
        | OpsScreen::Karpenter
        | OpsScreen::SecretSync => false,
    }
}

fn open<W>(watch: W, scope: &NamespaceScope, now: SystemTime) -> Opened<W> {
    Opened {
        watch,
        scope: scope.clone(),
        started: now,
    }
}

impl Wave29 {
    /// Drops every watch; the next sync opens them again (F5, Refresh).
    pub(super) fn refresh(&mut self) {
        *self = Self::default();
    }

    /// Opens or drops the watches for `screen` and takes their latest answers.
    pub(super) fn sync(
        &mut self,
        api: &Api,
        context: &ContextId,
        (screen, scope, now): (Screen, &NamespaceScope, SystemTime),
    ) {
        let stale = self.sets.as_ref().is_some_and(|o| o.scope != *scope);
        if !wanted(screen) || stale {
            *self = Self::default();
        }
        if !wanted(screen) {
            return;
        }
        if self.sets.is_none() {
            self.sets = Some(open(
                api.watch_argo_appsets(context, scope.clone()),
                scope,
                now,
            ));
            self.projects = Some(open(
                api.watch_argo_projects(context, scope.clone()),
                scope,
                now,
            ));
            self.sources = FLUX_SOURCE_KINDS
                .iter()
                .map(|kind| {
                    (
                        *kind,
                        open(api.watch_flux(context, *kind, scope.clone()), scope, now),
                    )
                })
                .collect();
        }
        self.latest_sets = self.sets.as_ref().and_then(|o| o.watch.latest());
        self.latest_projects = self.projects.as_ref().and_then(|o| o.watch.latest());
        self.latest_sources = self
            .sources
            .iter()
            .map(|(kind, o)| (*kind, o.watch.latest(), o.started))
            .collect();
    }

    /// The `ApplicationSets` as the screens see them.
    pub(super) fn sets(&self) -> Option<Listing<'_, ArgoAppSetRow>> {
        self.sets.as_ref().map(|o| Listing {
            result: self.latest_sets.as_deref(),
            started: Some(o.started),
            reading_again: None,
        })
    }

    /// The `AppProjects` as the screens see them.
    pub(super) fn projects(&self) -> Option<Listing<'_, ArgoProjectRow>> {
        self.projects.as_ref().map(|o| Listing {
            result: self.latest_projects.as_deref(),
            started: Some(o.started),
            reading_again: None,
        })
    }

    /// The Flux sources, one listing per kind.
    pub(super) fn sources(&self) -> Vec<(FluxResourceKind, Listing<'_, FluxRow>)> {
        self.latest_sources
            .iter()
            .map(|(kind, latest, started)| {
                (
                    *kind,
                    Listing {
                        result: latest.as_deref(),
                        started: Some(*started),
                        reading_again: None,
                    },
                )
            })
            .collect()
    }
}
