//! The content slot: the header of a screen (breadcrumb, title, scope chips) and the screen
//! itself, or the open pod's detail in its place.

use super::Contexts;
use crate::screens::side_pane::{self, Mode};
use crate::screens::yaml::Editor;
use crate::screens::{DetailView, Feeds, PodDetailEvent, PodDetailScreen, Screens};
use crate::shell::{ContentCtx, NAV_GROUPS, NavItem, ROW_HEIGHT, Screen, header_edge};
use crate::theme;
use egui::{RichText, Ui};
use lensai_api::Api;
use lensai_core::{NamespaceRow, PodRow, QueryResult};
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
}

/// The content slot: the header (title, scope chips) and the selected list screen, or the open
/// pod's detail in place of the Pods list.
/// The tab's screen, or with no tab open the sheet that says so (UXR-T1); the dock and the
/// assistant are drawn around it either way.
pub(super) fn sheet(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    load: &LoadState,
    results: &Results<'_>,
    started: Started,
    screens: &mut Screens,
    open: Open<'_>,
) {
    if ctx.has_tab() {
        screen(ui, ctx, load, results, started, screens, open);
    } else {
        ctx.empty_sheet(ui);
    }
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
        // The Edit YAML screen takes the whole slot, as the pod detail does, and is drawn first:
        // a pod detail may still be open behind it.
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(24, 0))
            .show(ui, |ui| crate::screens::yaml::show(ui, ctx, edit, open.api));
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
            if let Some(message) = no_context_message(ctx, load) {
                ui.add_space(9.0);
                ui.label(RichText::new(message).color(p.ink_2));
                return;
            }
            let edge = header_row(ui, ctx);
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
                Screen::Ops(screen) => screens.show_ops(ui, ctx, screen, results.feeds),
                Screen::NotBuilt => {
                    // Only built entries can be opened, so this is unreachable from the sidebar.
                    ui.label(
                        RichText::new(format!("{} is not built yet.", ctx.nav.title()))
                            .color(p.ink_3),
                    );
                }
            }
            edge.finish(ui, ctx);
        });
}

/// Where the header's bottom edge goes; it is painted once the screen has said which freshness
/// state the row shows.
struct Edge {
    shape: egui::layers::ShapeIdx,
    left: f32,
    right: f32,
    y: f32,
}

impl Edge {
    fn finish(self, ui: &Ui, ctx: &ContentCtx<'_>) {
        let line = header_edge(
            &ctx.theme.palette,
            ctx.header_kind(),
            self.left,
            self.right,
            self.y,
        );
        ui.painter().set(self.shape, line);
        if matches!(
            ctx.header_kind(),
            Some(crate::shell::LineKind::Connecting | crate::shell::LineKind::Rereading)
        ) {
            crate::skeleton::edge_sweep(ui, self.left, self.right, self.y);
        }
        crate::shell::forget_filter_focus(ui.ctx());
    }
}

/// The header row (the mock's `.vh.cmp`): a linked crumb when the screen has a home to go back
/// to, the title and the scope chips. The rest of the row is handed to the screen for its filter
/// and freshness state ([`ContentCtx::open_header`]); the bottom edge is drawn under it.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn header_row(ui: &mut Ui, ctx: &mut ContentCtx<'_>) -> Edge {
    let p = ctx.theme.palette;
    let full = ui.max_rect();
    let row = ui.horizontal(|ui| {
        ui.set_min_height(ROW_HEIGHT);
        ui.spacing_mut().item_spacing.x = 8.0;
        if let Some(home) = crumb_link(ctx.nav)
            && crumb(ui, &p, home)
        {
            ctx.go(home);
        }
        ui.label(
            RichText::new(ctx.nav.title())
                .font(theme::semibold_font(16.0))
                .color(p.ink),
        );
        ctx.scope_chips(ui);
        ui.min_rect().right()
    });
    let rect = row.response.rect;
    let free = egui::Rect::from_min_max(
        egui::pos2(row.inner + 12.0, rect.top()),
        egui::pos2(full.right(), rect.bottom()),
    );
    ctx.open_header(free);
    ui.add_space(8.0);
    let (line, _) = ui.allocate_exact_size(egui::vec2(full.width(), 2.0), egui::Sense::hover());
    Edge {
        shape: ui.painter().add(egui::Shape::Noop),
        left: full.left() - 24.0,
        right: full.right() + 24.0,
        y: line.center().y,
    }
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
    response
        .on_hover_text(format!("Back to {}", home.title()))
        .clicked()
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
            .then(|| "Pick a context in the rail (Alt+1 to Alt+9) to open it.".to_owned()),
    }
}
