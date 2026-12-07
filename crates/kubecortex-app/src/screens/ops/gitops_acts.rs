//! Wave 30: each `GitOps` list row's own action (`w29RowAct` in `design/mock/index.html`): Sync
//! on an Argo CD Application, Reconcile on a Flux object, nothing on an `ApplicationSet`. The
//! button only asks: the app prepares the change through the Api and opens the same confirmation
//! as the pane's button (rules A4, A5), and the production gate (A11) is read first.

use super::common::{Cell, RowAct};
use super::{OpsAsk, OpsFeed};
use kubecortex_api::{ChangeKind, ProductionVerdict};
use kubecortex_core::{FluxResourceKind, FluxState, GitOpsCell, GitOpsItem, GitOpsKind, Lifecycle};

/// Why the gate keeps each action off on this context, when it does.
pub(super) struct Gates {
    sync: Option<String>,
    reconcile: Option<String>,
}

fn verdict(feed: &OpsFeed<'_>, kind: ChangeKind, word: &str) -> Option<String> {
    let (api, context) = feed.api?;
    match api.production_gate(context, kind) {
        ProductionVerdict::Allowed => None,
        ProductionVerdict::PullRequest => Some(format!(
            "{context} is production: {word} goes through a pull request (A11)."
        )),
        ProductionVerdict::Unsupported { reason } => Some(reason),
    }
}

/// The gate's verdicts for this frame.
pub(super) fn gates(feed: &OpsFeed<'_>) -> Gates {
    Gates {
        sync: verdict(feed, ChangeKind::ArgoSync, "Sync"),
        reconcile: verdict(feed, ChangeKind::FluxReconcile, "Reconcile"),
    }
}

fn flux_kind(kind: GitOpsKind) -> Option<FluxResourceKind> {
    match kind {
        GitOpsKind::Kustomization => Some(FluxResourceKind::Kustomization),
        GitOpsKind::HelmRelease => Some(FluxResourceKind::HelmRelease),
        GitOpsKind::Application | GitOpsKind::ApplicationSet => None,
    }
}

/// The row's action cell; an empty cell for an `ApplicationSet`.
pub(super) fn cell(item: &GitOpsItem, gates: &Gates) -> Cell {
    match item.kind {
        GitOpsKind::Application => {
            let off = match item.lifecycle {
                Lifecycle::Terminating => {
                    Some("Sync is off while the application is being deleted".to_owned())
                }
                Lifecycle::Active => gates.sync.clone(),
            };
            Cell::Act(RowAct {
                icon: egui_phosphor::regular::ARROWS_CLOCKWISE,
                word: "Sync",
                name: format!("Sync {}", item.name),
                off,
            })
        }
        GitOpsKind::Kustomization | GitOpsKind::HelmRelease => {
            let off = if item.flux == GitOpsCell::Value(FluxState::Suspended) {
                Some("Suspended: Flux ignores a reconcile request until it is resumed".to_owned())
            } else {
                gates.reconcile.clone()
            };
            Cell::Act(RowAct {
                icon: egui_phosphor::regular::ARROWS_CLOCKWISE,
                word: "Reconcile",
                name: format!("Reconcile {}", item.name),
                off,
            })
        }
        GitOpsKind::ApplicationSet => Cell::Text(String::new()),
    }
}

/// What a click on `item`'s button asks to confirm.
pub(super) fn ask(item: &GitOpsItem) -> Option<OpsAsk> {
    let namespace = item.namespace.clone().unwrap_or_default();
    let name = item.name.clone();
    match item.kind {
        GitOpsKind::Application => {
            (item.lifecycle == Lifecycle::Active).then_some(OpsAsk::ArgoSync { namespace, name })
        }
        GitOpsKind::Kustomization | GitOpsKind::HelmRelease => {
            let kind = flux_kind(item.kind)?;
            (item.flux != GitOpsCell::Value(FluxState::Suspended)).then_some(
                OpsAsk::FluxReconcile {
                    kind,
                    namespace,
                    name,
                },
            )
        }
        GitOpsKind::ApplicationSet => None,
    }
}
