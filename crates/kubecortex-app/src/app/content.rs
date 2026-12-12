//! The content slot: the breadcrumb row of a screen that has one, and the screen itself, or the open pod's detail in its place.

use super::Contexts;
use crate::screens::side_pane::{self, Mode};
use crate::screens::yaml::Editor;
use crate::screens::{DetailView, Feeds, LogsPage, PodDetailEvent, PodDetailScreen, Screens};
use crate::shell::{ContentCtx, NAV_GROUPS, NavItem, ROW_HEIGHT, Screen};
use crate::theme;
use egui::{RichText, Ui};
use kubecortex_api::Api;
use kubecortex_core::{NamespaceRow, PodRow, QueryResult};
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
    /// When the pods on screen were read, while a refresh reads them again.
    pub(super) pods_again: Option<SystemTime>,
    /// When the namespaces on screen were read, while a refresh reads them again.
    pub(super) namespaces_again: Option<SystemTime>,
}

/// What the content slot needs to show a pod's detail instead of the Pods list.
pub(super) struct Open<'a> {
    pub(super) detail: Option<&'a mut PodDetailScreen>,
    pub(super) api: &'a Api,
    pub(super) events: &'a mut Vec<PodDetailEvent>,
    /// The Edit YAML screen, when it is open: it takes the whole slot.
    pub(super) edit: Option<&'a mut Editor>,
    /// A workload's logs, when they are open: they take the slot too. `true` closes them.
    pub(super) logs: Option<(&'a mut LogsPage, &'a mut bool)>,
}

/// The content slot: the selected list screen, or the open
/// pod's detail in place of the Pods list.
/// The tab's screen, or with no tab open the sheet that says so (UXR-T1); the dock is drawn
/// around it either way.
pub(super) fn sheet(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    load: &LoadState,
    results: &Results<'_>,
    started: Started,
    screens: &mut Screens,
    open: Open<'_>,
) {
    // Permissions reads once per open: leaving it forgets what it read (Wave 40).
    if !(ctx.has_tab() && ctx.nav.screen() == Screen::Permissions) {
        screens.leave_permissions();
    }
    if ctx.has_tab() {
        screen(ui, ctx, load, results, started, screens, open);
    } else {
        ctx.empty_sheet(ui);
    }
}

/// The Edit YAML screen takes the whole slot, as the pod detail does, and is drawn first: a pod
/// detail may still be open behind it.
fn edit_yaml(ui: &mut Ui, ctx: &mut ContentCtx<'_>, edit: &mut Editor, api: &Api) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(24, 0))
        .show(ui, |ui| crate::screens::yaml::show(ui, ctx, edit, api));
}

fn screen(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    load: &LoadState,
    results: &Results<'_>,
    started: Started,
    screens: &mut Screens,
    open: Open<'_>,
) {
    if let Some(edit) = open.edit {
        edit_yaml(ui, ctx, edit, open.api);
        return;
    }
    if let Some((page, close)) = open.logs {
        *close = page.show(ui, ctx, open.api);
        return;
    }
    // The open pod's detail: beside the Pods list, or (expanded) in its place.
    let detail = if matches!(ctx.nav.screen(), Screen::Pods) {
        open.detail
    } else {
        None
    };
    if detail.is_none() {
        screens.pods_pane_closed();
    }
    let mut beside = None;
    if let Some(detail) = detail {
        if screens.pods_expanded() {
            detail.set_list_count(screens.pods_visible_count(ctx, results.pods));
            expanded_pod(ui, ctx, screens, detail, (open.api, open.events));
            return;
        }
        beside = Some(detail);
    }
    let p = ctx.theme.palette;
    ui.add_space(9.0);
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(24, 0))
        .show(ui, |ui| {
            // The SRE agent watches the contexts the user chose, not the open one: it draws
            // with no context open.
            if ctx.nav.screen() == Screen::SreAgent {
                screens.show_sre(ui, ctx);
                return;
            }
            if let Some(message) = no_context_message(ctx, load) {
                ui.add_space(9.0);
                ui.label(RichText::new(message).color(p.ink_2));
                return;
            }
            crumb_row(ui, ctx);
            if ctx.nav.screen() == Screen::Pods {
                ctx.set_reading_again(started.pods_again);
            }
            match ctx.nav.screen() {
                Screen::Namespaces => {
                    ctx.set_reading_again(started.namespaces_again);
                    screens.show_namespaces(ui, ctx, results.namespaces, started.namespaces);
                }
                Screen::Pods => match beside {
                    Some(detail) => {
                        let pods = (results.pods, started.pods);
                        pods_beside_pane(ui, ctx, screens, pods, (detail, open.api, open.events));
                    }
                    None => screens.show_pods(ui, ctx, results.pods, started.pods),
                },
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
                Screen::Timeline => screens.show_timeline(ui, ctx, results.feeds),
                Screen::Compare => screens.show_compare(ui, ctx, results.feeds),
                Screen::Ops(screen) => screens.show_ops(ui, ctx, screen, results.feeds),
                Screen::Toolbox => screens.show_toolbox(ui, ctx, results.feeds),
                Screen::AppLog => Screens::show_applog(ui, ctx, results.feeds),
                Screen::UpgradeCheck => screens.show_upgrade(ui, ctx, results.feeds),
                Screen::BestPractice => screens.show_best_practice(ui, ctx, results.feeds),
                Screen::Vulnerabilities => screens.show_vulns(ui, ctx, results.feeds),
                Screen::Cost => screens.show_cost(ui, ctx, results.feeds),
                Screen::Permissions => screens.show_permissions(ui, ctx, results.feeds),
                // Drawn above, before the context checks.
                Screen::SreAgent => {}
            }
        });
}

/// The slim row under the bar (the mock's `.vh22`), on a screen with a home to go back to: the
/// linked crumb and the screen's title. Any other screen is named by its tab.
fn crumb_row(ui: &mut Ui, ctx: &mut ContentCtx<'_>) {
    let Some(home) = crumb_link(ctx.nav) else {
        return;
    };
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.set_min_height(ROW_HEIGHT);
        ui.spacing_mut().item_spacing.x = 8.0;
        if crumb(ui, &p, home) {
            ctx.go(home);
        }
        ui.label(
            RichText::new(ctx.nav.title())
                .font(theme::semibold_font(15.0))
                .color(p.ink),
        );
    });
}

/// The linked crumb before the title (`.crumb-in`): "Delivery /". Returns whether it was clicked.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn crumb(ui: &mut Ui, p: &theme::Palette, home: NavItem) -> bool {
    let font = egui::FontId::proportional(12.0);
    let words = ui
        .painter()
        .layout_no_wrap(home.title().to_owned(), font.clone(), p.ink_3);
    let sep = ui.painter().layout_no_wrap("/".to_owned(), font, p.line_2);
    let size = egui::vec2(words.size().x + 6.0 + sep.size().x, ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let ink = if response.hovered() { p.ink } else { p.ink_3 };
    let y = rect.center().y - words.size().y / 2.0;
    let sep_x = rect.left() + words.size().x + 6.0;
    ui.painter().galley(egui::pos2(rect.left(), y), words, ink);
    ui.painter().galley(egui::pos2(sep_x, y), sep, p.line_2);
    let name = format!("Go to {}", home.title());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, &name));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let response = response.on_hover_text(format!("Back to {}", home.title()));
    crate::menu::screen_link(&response, home)
}

/// The pod's detail as the whole page (the pane expanded).
fn expanded_pod(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    screens: &mut Screens,
    detail: &mut PodDetailScreen,
    (api, events): (&Api, &mut Vec<PodDetailEvent>),
) {
    let view = detail_view(ctx);
    let split = side_pane::begin(ui, Mode::Expanded);
    let event = split.pane_ui(ui, &ctx.theme, ("Pod", "Close pod"), |ui| {
        events.extend(detail.show(ui, &view, api));
    });
    if let Some(event) = event {
        pane_event(event, screens, events);
    }
}

/// The Pods list narrowed, with the open pod's pane on its right.
fn pods_beside_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    screens: &mut Screens,
    (rows, since): (Option<&QueryResult<Vec<PodRow>>>, Option<SystemTime>),
    (detail, api, events): (&mut PodDetailScreen, &Api, &mut Vec<PodDetailEvent>),
) {
    detail.set_list_count(screens.pods_visible_count(ctx, rows));
    let split = side_pane::begin(ui, Mode::Open);
    split.list_ui(ui, |ui| {
        screens.show_pods_beside_pane(ui, ctx, rows, since);
    });
    let view = detail_view(ctx);
    let event = split.pane_ui(ui, &view.theme, ("Pod", "Close pod"), |ui| {
        events.extend(detail.show_pane(ui, &view, api));
    });
    if let Some(event) = event {
        pane_event(event, screens, events);
    }
}

/// What the pod detail draws with.
fn detail_view<'a>(ctx: &'a ContentCtx<'_>) -> DetailView<'a> {
    DetailView {
        theme: ctx.theme,
        now: ctx.view.now,
        zone: ctx.view.zone,
        reduce_motion: ctx.reduce_motion,
        context: ctx.context(),
    }
}

/// What the user did to the pod pane's header: expand and collapse change the mode, close asks the
/// app to drop the detail.
fn pane_event(event: side_pane::Event, screens: &mut Screens, events: &mut Vec<PodDetailEvent>) {
    match event {
        side_pane::Event::Close => events.push(PodDetailEvent::Dismiss),
        side_pane::Event::Expand | side_pane::Event::Collapse => screens.pods_pane_event(event),
    }
}

/// The home a screen's header links back to (`.crumb-in`): the first entry of its sidebar group
/// when that entry is the group's own page (Delivery, Scaling). A plain group label is not shown:
/// the sidebar and the tab already say it (the mock's `header`).
fn crumb_link(item: NavItem) -> Option<NavItem> {
    let (group, items) = NAV_GROUPS.iter().find(|(_, items)| items.contains(&item))?;
    let home = *items.first()?;
    (home != item && home.title() == *group).then_some(home)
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
            .then(|| "Pick a context with Alt+1 to Alt+9, or find one with Ctrl K.".to_owned()),
    }
}
