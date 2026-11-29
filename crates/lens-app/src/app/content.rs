//! The content slot: the header of a screen (breadcrumb, title, scope chips) and the screen
//! itself, or the open pod's detail in its place.

use super::Contexts;
use crate::screens::yaml::Editor;
use crate::screens::{DetailView, Feeds, PodDetailEvent, PodDetailScreen, Screens};
use crate::shell::{ContentCtx, NAV_GROUPS, NavItem, Screen};
use crate::theme;
use egui::{RichText, Ui};
use lens_api::Api;
use lens_core::{NamespaceRow, PodRow, QueryResult};
use std::time::SystemTime;

/// What the listing of contexts is doing, as the content slot needs it.
pub(super) enum LoadState {
    Loading,
    Loaded { empty: bool },
    Failed(String),
}

impl LoadState {
    pub(super) fn of(contexts: &Contexts) -> Self {
        match contexts {
            Contexts::Loading(_) => Self::Loading,
            Contexts::Loaded(infos) => Self::Loaded {
                empty: infos.is_empty(),
            },
            Contexts::Failed(message) => Self::Failed(message.clone()),
        }
    }
}

/// The latest results of the open context's watches, for the content slot.
pub(super) struct Results<'a> {
    pub(super) namespaces: Option<&'a QueryResult<Vec<NamespaceRow>>>,
    pub(super) pods: Option<&'a QueryResult<Vec<PodRow>>>,
    /// Everything the Wave 3 screens read.
    pub(super) feeds: &'a Feeds<'a>,
}

/// When each watch was started, for "Connecting for 42s".
#[derive(Clone, Copy)]
pub(super) struct Started {
    pub(super) namespaces: Option<SystemTime>,
    pub(super) pods: Option<SystemTime>,
}

/// What the content slot needs to show a pod's detail instead of the Pods list.
pub(super) struct Open<'a> {
    pub(super) detail: Option<&'a mut PodDetailScreen>,
    pub(super) api: &'a Api,
    pub(super) events: &'a mut Vec<PodDetailEvent>,
    /// The Edit YAML screen, when it is open: it takes the whole slot.
    pub(super) edit: Option<&'a mut Editor>,
}

/// The content slot: the header (title, scope chips) and the selected list screen, or the open
/// pod's detail in place of the Pods list.
pub(super) fn screen(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    load: &LoadState,
    results: &Results<'_>,
    started: Started,
    screens: &mut Screens,
    open: Open<'_>,
) {
    if let Some(edit) = open.edit {
        // The Edit YAML screen takes the whole slot, as the pod detail does, and is drawn first:
        // a pod detail may still be open behind it.
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(24, 0))
            .show(ui, |ui| crate::screens::yaml::show(ui, ctx, edit, open.api));
        return;
    }
    if matches!(ctx.nav.screen(), Screen::Pods)
        && let Some(detail) = open.detail
    {
        let view = DetailView {
            theme: ctx.theme,
            now: ctx.view.now,
            zone: ctx.view.zone,
            reduce_motion: ctx.reduce_motion,
            context: ctx.context(),
        };
        open.events.extend(detail.show(ui, &view, open.api));
        return;
    }
    let p = ctx.theme.palette;
    ui.add_space(18.0);
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(24, 0))
        .show(ui, |ui| {
            if let Some(message) = no_context_message(ctx, load) {
                ui.label(RichText::new(message).color(p.ink_2));
                return;
            }
            // The mock's Overview header passes no crumb (`header("Overview", null, ..)`).
            if let Some(group) = group_of(ctx.nav).filter(|_| ctx.nav != NavItem::Overview) {
                ui.label(RichText::new(group).size(12.0).color(p.ink_3));
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(ctx.nav.title())
                        .font(theme::semibold_font(20.0))
                        .color(p.ink),
                );
                ctx.scope_chips(ui);
            });
            ui.add_space(14.0);
            match ctx.nav.screen() {
                Screen::Namespaces => {
                    screens.show_namespaces(ui, ctx, results.namespaces, started.namespaces);
                }
                Screen::Pods => screens.show_pods(ui, ctx, results.pods, started.pods),
                Screen::Deployments => screens.show_deployments(ui, ctx, results.feeds),
                Screen::Nodes => screens.show_nodes(ui, ctx, results.feeds),
                Screen::Events => screens.show_events(ui, ctx, results.feeds),
                Screen::Problems => screens.show_problems(ui, ctx, results.feeds),
                Screen::Kind(list) => screens.show_kind(ui, ctx, list, results.feeds),
                Screen::Overview => screens.show_overview(ui, ctx, results.feeds),
                Screen::Secrets => screens.show_secrets(ui, ctx, results.feeds),
                Screen::CustomResources => screens.show_custom(ui, ctx, results.feeds),
                Screen::PortForwards => screens.show_forwards(ui, ctx, results.feeds),
                Screen::Terminals => screens.show_terminals(ui, ctx, results.feeds),
                Screen::Helm => screens.show_helm(ui, ctx, results.feeds),
                Screen::Topology => screens.show_topology(ui, ctx, results.feeds),
                Screen::NotBuilt => {
                    // Only built entries can be opened, so this is unreachable from the sidebar.
                    ui.label(
                        RichText::new(format!("{} is not built yet.", ctx.nav.title()))
                            .color(p.ink_3),
                    );
                }
            }
        });
}

/// The sidebar group an entry sits in, for the breadcrumb above its title (`.crumbs` in the mock).
fn group_of(item: NavItem) -> Option<&'static str> {
    NAV_GROUPS
        .iter()
        .find(|(_, items)| items.contains(&item))
        .map(|(group, _)| *group)
}

/// Why there is nothing to show yet, in words: no listing, a failed listing, or no context open.
fn no_context_message(ctx: &ContentCtx<'_>, load: &LoadState) -> Option<String> {
    match load {
        LoadState::Loading => Some("Reading kubeconfig contexts...".to_owned()),
        LoadState::Failed(message) => Some(format!("Could not list contexts: {message}")),
        LoadState::Loaded { empty: true } => {
            Some("The kubeconfig lists no contexts. Add one, then restart.".to_owned())
        }
        LoadState::Loaded { empty: false } => ctx
            .context()
            .is_none()
            .then(|| "Pick a context in the rail (Alt+1 to Alt+9) to open it.".to_owned()),
    }
}
