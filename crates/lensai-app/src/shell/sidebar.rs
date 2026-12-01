//! The sidebar: the context header card, the "Go to" button and the kind navigation, as in the
//! mock's `renderNav` (`design/mock/index.html`).
//!
//! Namespaces, Pods and (Wave 3) Deployments, Nodes, Events and Problems are real, and from Wave 4
//! so are Overview, the fourteen generic lists, Secrets and Custom resources (the last three are
//! placeholders until their tasks land). The rest are drawn disabled with a "Not built yet"
//! tooltip. The only count is the Problems badge, and it
//! is whatever `Api::problems` returned; the sidebar never counts anything itself (rule C5).

use super::ContextView;
use super::fit::mid_label;
pub use super::ops_nav::OpsScreen;
use crate::theme::{self, Palette, Theme, icons};
use egui::{
    Align, FontId, Layout, Margin, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, WidgetType,
};
use lensai_core::KindList;
use std::collections::BTreeSet;

/// Tooltip on everything drawn from the mock that a later wave builds.
pub const NOT_BUILT: &str = "Not built yet";

/// One entry of the sidebar's kind navigation (the mock's `NAV`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NavItem {
    /// Cluster > Overview.
    Overview,
    /// Cluster > Nodes.
    Nodes,
    /// Cluster > Namespaces.
    Namespaces,
    /// Cluster > Events.
    Events,
    /// Cluster > Problems.
    Problems,
    /// Workloads > Pods.
    Pods,
    /// Workloads > Deployments.
    Deployments,
    /// Workloads > `StatefulSets`.
    StatefulSets,
    /// Workloads > `DaemonSets`.
    DaemonSets,
    /// Workloads > Jobs.
    Jobs,
    /// Workloads > `CronJobs`.
    CronJobs,
    /// Network > Services.
    Services,
    /// Network > Ingresses.
    Ingresses,
    /// Network > Network policies.
    NetworkPolicies,
    /// Network > Port forwards.
    PortForwards,
    /// Config > `ConfigMaps`.
    ConfigMaps,
    /// Config > Secrets.
    Secrets,
    /// Config > Autoscalers.
    Autoscalers,
    /// Config > Secret sync.
    SecretSync,
    /// Scaling > Scaling home.
    ScalingHome,
    /// Scaling > KEDA scalers.
    KedaScalers,
    /// Scaling > Vertical recommendations.
    VerticalRecommendations,
    /// Scaling > Karpenter.
    Karpenter,
    /// Storage > Volume claims.
    VolumeClaims,
    /// Storage > Volumes.
    Volumes,
    /// Storage > Storage classes.
    StorageClasses,
    /// Access > Service accounts.
    ServiceAccounts,
    /// Access > Roles and bindings.
    RolesAndBindings,
    /// Packages > Helm releases.
    HelmReleases,
    /// Delivery > Delivery home.
    DeliveryHome,
    /// Delivery > Argo CD applications.
    ArgoApps,
    /// Delivery > Flux resources.
    FluxResources,
    /// Delivery > Rollouts.
    Rollouts,
    /// Custom resources > By API group.
    CustomResources,
    /// Tools > Topology.
    Topology,
    /// Tools > Terminals.
    Terminals,
    /// Tools > Toolbox.
    Toolbox,
    /// Tools > App log.
    AppLog,
}

impl NavItem {
    /// The label (the mock's `TITLES`).
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Nodes => "Nodes",
            Self::Namespaces => "Namespaces",
            Self::Events => "Events",
            Self::Problems => "Problems",
            Self::Pods => "Pods",
            Self::Deployments => "Deployments",
            Self::StatefulSets => "StatefulSets",
            Self::DaemonSets => "DaemonSets",
            Self::Jobs => "Jobs",
            Self::CronJobs => "CronJobs",
            Self::Services => "Services",
            Self::Ingresses => "Ingresses",
            Self::NetworkPolicies => "Network policies",
            Self::PortForwards => "Port forwards",
            Self::ConfigMaps => "ConfigMaps",
            Self::Secrets => "Secrets",
            Self::Autoscalers => "Autoscalers",
            // The mock's TITLES: the page titles, which the sidebar shows too.
            Self::SecretSync => "Secret sync",
            Self::ScalingHome => "Scaling",
            Self::KedaScalers => "KEDA scalers",
            Self::VerticalRecommendations => "Vertical recommendations",
            Self::Karpenter => "Karpenter",
            Self::VolumeClaims => "Volume claims",
            Self::Volumes => "Volumes",
            Self::StorageClasses => "Storage classes",
            Self::ServiceAccounts => "Service accounts",
            Self::RolesAndBindings => "Roles and bindings",
            Self::HelmReleases => "Helm releases",
            Self::DeliveryHome => "Delivery",
            Self::ArgoApps => "Argo CD applications",
            Self::FluxResources => "Flux resources",
            Self::Rollouts => "Rollouts",
            Self::CustomResources => "Custom resources",
            Self::Topology => "Topology",
            Self::Terminals => "Terminals",
            Self::Toolbox => "Toolbox",
            Self::AppLog => "App log",
        }
    }

    /// The Phosphor glyph (the mock's `ICONS`).
    pub fn icon(self) -> &'static str {
        match self {
            Self::Overview => icons::SQUARES_FOUR,
            Self::Nodes => icons::HARD_DRIVES,
            Self::Namespaces => icons::FOLDERS,
            Self::Events => icons::BELL,
            Self::Problems => icons::WARNING,
            Self::Pods => icons::CUBE,
            Self::Deployments => icons::STACK,
            Self::StatefulSets => icons::STACK_SIMPLE,
            Self::DaemonSets => icons::CIRCLES_THREE,
            Self::Jobs => icons::LIGHTNING,
            Self::CronJobs => icons::CLOCK_COUNTER_CLOCKWISE,
            Self::Services => icons::SHARE_NETWORK,
            Self::Ingresses => icons::GLOBE,
            Self::NetworkPolicies => icons::SHIELD_CHECK,
            Self::PortForwards => icons::PLUGS_CONNECTED,
            Self::ConfigMaps => icons::FILE_CODE,
            Self::Secrets => icons::KEY,
            Self::Autoscalers => icons::GAUGE,
            Self::SecretSync => egui_phosphor::regular::VAULT,
            Self::ScalingHome => egui_phosphor::regular::TREND_UP,
            Self::KedaScalers => egui_phosphor::regular::PULSE,
            Self::VerticalRecommendations => egui_phosphor::regular::ARROWS_VERTICAL,
            Self::Karpenter => egui_phosphor::regular::CPU,
            Self::VolumeClaims => icons::CYLINDER,
            Self::Volumes => icons::HARD_DRIVE,
            Self::StorageClasses => icons::DATABASE,
            Self::ServiceAccounts => icons::IDENTIFICATION_CARD,
            Self::RolesAndBindings => icons::USERS,
            Self::HelmReleases => icons::PACKAGE,
            Self::DeliveryHome => egui_phosphor::regular::ROCKET_LAUNCH,
            Self::ArgoApps => egui_phosphor::regular::GIT_BRANCH,
            Self::FluxResources => egui_phosphor::regular::ARROWS_CLOCKWISE,
            Self::Rollouts => egui_phosphor::regular::STAIRS,
            Self::CustomResources => icons::BRACKETS_CURLY,
            Self::Topology => icons::GRAPH,
            Self::Terminals => icons::TERMINAL_WINDOW,
            Self::Toolbox => icons::TOOLBOX,
            Self::AppLog => icons::SCROLL,
        }
    }

    /// Which screen draws it in this build. No wildcard: a new entry must be classified here.
    pub fn screen(self) -> Screen {
        match self {
            Self::Overview => Screen::Overview,
            Self::Namespaces => Screen::Namespaces,
            Self::Pods => Screen::Pods,
            Self::Deployments => Screen::Deployments,
            Self::Nodes => Screen::Nodes,
            Self::Events => Screen::Events,
            Self::Problems => Screen::Problems,
            Self::StatefulSets => Screen::Kind(KindList::StatefulSets),
            Self::DaemonSets => Screen::Kind(KindList::DaemonSets),
            Self::Jobs => Screen::Kind(KindList::Jobs),
            Self::CronJobs => Screen::Kind(KindList::CronJobs),
            Self::Services => Screen::Kind(KindList::Services),
            Self::Ingresses => Screen::Kind(KindList::Ingresses),
            Self::NetworkPolicies => Screen::Kind(KindList::NetworkPolicies),
            Self::ConfigMaps => Screen::Kind(KindList::ConfigMaps),
            Self::Autoscalers => Screen::Kind(KindList::Autoscalers),
            Self::VolumeClaims => Screen::Kind(KindList::VolumeClaims),
            Self::Volumes => Screen::Kind(KindList::Volumes),
            Self::StorageClasses => Screen::Kind(KindList::StorageClasses),
            Self::ServiceAccounts => Screen::Kind(KindList::ServiceAccounts),
            Self::RolesAndBindings => Screen::Kind(KindList::Roles),
            Self::Secrets => Screen::Secrets,
            Self::CustomResources => Screen::CustomResources,
            Self::PortForwards => Screen::PortForwards,
            Self::Terminals => Screen::Terminals,
            Self::HelmReleases => Screen::Helm,
            Self::DeliveryHome => Screen::Ops(OpsScreen::DeliveryHome),
            Self::ArgoApps => Screen::Ops(OpsScreen::ArgoApps),
            Self::FluxResources => Screen::Ops(OpsScreen::Flux),
            Self::Rollouts => Screen::Ops(OpsScreen::Rollouts),
            Self::ScalingHome => Screen::Ops(OpsScreen::ScalingHome),
            Self::KedaScalers => Screen::Ops(OpsScreen::Keda),
            Self::VerticalRecommendations => Screen::Ops(OpsScreen::Vpa),
            Self::Karpenter => Screen::Ops(OpsScreen::Karpenter),
            Self::SecretSync => Screen::Ops(OpsScreen::SecretSync),
            Self::Topology => Screen::Topology,
            Self::Toolbox | Self::AppLog => Screen::NotBuilt,
        }
    }

    /// Whether a screen exists for it in this build: Namespaces and Pods (Wave 1), Deployments,
    /// Nodes, Events and Problems (Wave 3), and from Wave 4 Overview, the fourteen generic lists,
    /// Secrets and Custom resources (the last three are placeholders until their tasks land), and
    /// from Wave 5 Port forwards and Terminals, and from Wave 6 Helm releases and Topology
    /// (placeholders until their tasks land).
    pub fn is_built(self) -> bool {
        !matches!(self.screen(), Screen::NotBuilt)
    }
}

/// The screens that exist in this build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// The Namespaces list.
    Namespaces,
    /// The Pods list.
    Pods,
    /// The Deployments list.
    Deployments,
    /// The Nodes list.
    Nodes,
    /// The cluster's events.
    Events,
    /// What is failing or stuck, worked out by the engine.
    Problems,
    /// The cluster overview (a placeholder until its task lands).
    Overview,
    /// One of the fourteen generic lists, from `StatefulSets` to Roles.
    Kind(KindList),
    /// Secrets, values hidden (a placeholder until its task lands).
    Secrets,
    /// Custom resources by API group (a placeholder until its task lands).
    CustomResources,
    /// The open context's port forwards (a placeholder until its task lands).
    PortForwards,
    /// The terminal sessions (a placeholder until its task lands).
    Terminals,
    /// Packages > Helm releases (a placeholder until its tasks land).
    Helm,
    /// Tools > Topology (a placeholder until its tasks land).
    Topology,
    /// Delivery, Scaling and Secret sync (Waves 10 and 11).
    Ops(OpsScreen),
    /// Drawn in the sidebar, no screen yet.
    NotBuilt,
}

/// The sidebar's groups in the mock's order.
pub const NAV_GROUPS: &[(&str, &[NavItem])] = &[
    (
        "Cluster",
        &[
            NavItem::Overview,
            NavItem::Nodes,
            NavItem::Namespaces,
            NavItem::Events,
            NavItem::Problems,
        ],
    ),
    (
        "Workloads",
        &[
            NavItem::Pods,
            NavItem::Deployments,
            NavItem::StatefulSets,
            NavItem::DaemonSets,
            NavItem::Jobs,
            NavItem::CronJobs,
        ],
    ),
    (
        "Network",
        &[
            NavItem::Services,
            NavItem::Ingresses,
            NavItem::NetworkPolicies,
            NavItem::PortForwards,
        ],
    ),
    (
        "Config",
        &[
            NavItem::ConfigMaps,
            NavItem::Secrets,
            NavItem::Autoscalers,
            NavItem::SecretSync,
        ],
    ),
    (
        "Scaling",
        &[
            NavItem::ScalingHome,
            NavItem::KedaScalers,
            NavItem::VerticalRecommendations,
            NavItem::Karpenter,
        ],
    ),
    (
        "Storage",
        &[
            NavItem::VolumeClaims,
            NavItem::Volumes,
            NavItem::StorageClasses,
        ],
    ),
    (
        "Access",
        &[NavItem::ServiceAccounts, NavItem::RolesAndBindings],
    ),
    ("Packages", &[NavItem::HelmReleases]),
    (
        "Delivery",
        &[
            NavItem::DeliveryHome,
            NavItem::ArgoApps,
            NavItem::FluxResources,
            NavItem::Rollouts,
        ],
    ),
    ("Custom resources", &[NavItem::CustomResources]),
    (
        "Tools",
        &[
            NavItem::Topology,
            NavItem::Terminals,
            NavItem::Toolbox,
            NavItem::AppLog,
        ],
    ),
];

/// The host (and port) of an API server URL, for the header card. Drops the scheme, any
/// `user:password@` part (credentials never reach the screen, rule D7) and the path.
pub fn server_host(server: &str) -> String {
    let rest = server.split_once("://").map_or(server, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
        .to_owned()
}

/// What the sidebar reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SidebarAction {
    /// A built nav entry was clicked.
    Open(NavItem),
    /// A group header was clicked.
    ToggleGroup(&'static str),
    /// The "Go to" row was clicked.
    OpenPalette,
    /// A context was picked in the switcher the card opens (UXR-C3).
    Switch(super::switcher::SwitcherPick),
}

/// Draws the sidebar into `ui` (already inside its 232 px panel).
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    contexts: &[ContextView],
    context: Option<&ContextView>,
    current: NavItem,
    collapsed: &BTreeSet<&'static str>,
    (problems, problems_reading): (Option<usize>, bool),
) -> Vec<SidebarAction> {
    let palette = &theme.palette;
    let mut actions = Vec::new();
    ui.spacing_mut().item_spacing.y = 2.0;
    let card = context_card(ui, theme, context);
    let open = context.map(|c| &c.id);
    if let Some(pick) = super::switcher::show(ui, theme, &card, contexts, open) {
        actions.push(SidebarAction::Switch(pick));
    }
    if go_to_button(ui, palette) {
        actions.push(SidebarAction::OpenPalette);
    }
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // The mock's nav rows are 28.8 px apart with no gap (`.nav a`).
            ui.spacing_mut().item_spacing.y = 0.0;
            for (group, items) in NAV_GROUPS {
                let closed = collapsed.contains(group);
                if group_header(ui, palette, group, closed) {
                    actions.push(SidebarAction::ToggleGroup(group));
                }
                if closed {
                    continue;
                }
                for item in *items {
                    let is_problems = *item == NavItem::Problems;
                    let badge = is_problems.then_some(problems).flatten();
                    let reading = is_problems && problems_reading && badge.is_none();
                    if nav_row(ui, palette, *item, *item == current, (badge, reading)) {
                        actions.push(SidebarAction::Open(*item));
                    }
                }
            }
        });
    actions
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
/// The card naming the open context. Clicking it opens the switcher (UXR-C3).
fn context_card(ui: &mut Ui, theme: &Theme, context: Option<&ContextView>) -> egui::Response {
    let p = &theme.palette;
    let card = egui::Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(theme.radii.l)
        .shadow(theme.shadows.sh_1)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Leave room for the caret at the right; long names truncate with a tooltip.
                let text_w = (ui.available_width() - 22.0).max(40.0);
                ui.vertical(|ui| {
                    ui.set_width(text_w);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if let Some(c) = context {
                        let lock_w = if c.protected { 20.0 } else { 0.0 };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            let (swatch, _) =
                                ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                            ui.painter().rect_filled(swatch, 3, c.color);
                            let tip = c.name_tip();
                            let width = (ui.available_width() - lock_w).max(20.0);
                            mid_label(
                                ui,
                                &c.name,
                                theme::semibold_font(13.0),
                                p.ink,
                                width,
                                Some(&tip),
                            );
                            if c.protected {
                                ui.label(RichText::new(icons::LOCK_SIMPLE).color(p.ink_3));
                            }
                        });
                        let tip = c.name_tip();
                        let width = ui.available_width();
                        mid_label(
                            ui,
                            &c.place,
                            FontId::proportional(12.0),
                            p.ink_3,
                            width,
                            Some(&tip),
                        );
                    } else {
                        ui.label(
                            RichText::new("No context open")
                                .font(theme::semibold_font(13.0))
                                .color(p.ink),
                        );
                        ui.label(
                            RichText::new("Pick one in the rail")
                                .size(12.0)
                                .color(p.ink_3),
                        );
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(icons::CARET_UP_DOWN).color(p.ink_3));
                });
            });
        })
        .response
        .interact(Sense::click());
    card.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Switch context (C)"));
    let card = match context {
        Some(c) => card.on_hover_text(format!("{}\nSwitch context (C)", c.full)),
        None => card.on_hover_text("Switch context (C)"),
    };
    ui.add_space(6.0);
    card
}

/// The "Go to" row with its `Ctrl K` key cap. True when clicked.
fn go_to_button(ui: &mut Ui, p: &Palette) -> bool {
    let response = ui.add(
        egui::Button::new(
            RichText::new(format!("{}  Go to", icons::MAGNIFYING_GLASS)).color(p.ink_3),
        )
        .frame(false)
        .min_size(Vec2::new(ui.available_width(), 28.0)),
    );
    crate::keymap::view::paint_kbd_trailing(ui, p, response.rect, "Ctrl K");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Go to"));
    response.clicked()
}

fn group_header(ui: &mut Ui, p: &Palette, name: &str, closed: bool) -> bool {
    ui.add_space(12.0);
    let caret = if closed {
        icons::CARET_RIGHT
    } else {
        icons::CARET_DOWN
    };
    let text = RichText::new(format!("{caret}  {name}"))
        .size(12.0)
        .color(p.ink_3);
    let response = ui.add(
        egui::Button::new(text)
            .frame(false)
            .min_size(Vec2::new(0.0, 21.4)),
    );
    ui.add_space(2.0);
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Button, true, !closed, format!("{name} group"))
    });
    response.clicked()
}

fn nav_row(
    ui: &mut Ui,
    theme_palette: &Palette,
    item: NavItem,
    current: bool,
    (badge, reading): (Option<usize>, bool),
) -> bool {
    let p = theme_palette;
    let enabled = item.is_built();
    let size = Vec2::new(ui.available_width(), 28.8);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    // While the count is not read, the pill is a shimmer bar, never a 0 (Wave 18); the name says so.
    let name = if reading {
        format!("{}, count not read yet", item.title())
    } else {
        item.title().to_owned()
    };
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, current, &name));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if current {
            painter.rect_filled(rect, 7, p.sheet);
            painter.rect_stroke(rect, 7, Stroke::new(1.0, p.line), StrokeKind::Inside);
        } else if response.hovered() && enabled {
            painter.rect_filled(rect, 7, p.sheet_3);
        }
        let dim = if enabled { 1.0 } else { 0.5 };
        let icon_color = if current { p.accent } else { p.ink_3 };
        let text_color = if current || response.hovered() && enabled {
            p.ink
        } else {
            p.ink_2
        };
        let font = if current {
            theme::semibold_font(13.0)
        } else {
            egui::FontId::proportional(13.0)
        };
        painter.text(
            rect.left_center() + Vec2::new(10.0, 0.0),
            egui::Align2::LEFT_CENTER,
            item.icon(),
            egui::FontId::proportional(16.0),
            icon_color.gamma_multiply(dim),
        );
        painter.text(
            rect.left_center() + Vec2::new(35.0, 0.0),
            egui::Align2::LEFT_CENTER,
            item.title(),
            font,
            text_color.gamma_multiply(dim),
        );
        if let Some(count) = badge {
            problems_badge(painter, p, rect, count);
        }
        if reading {
            crate::skeleton::bar_in(ui, reading_pill(rect));
        }
    }
    if enabled {
        response.clicked()
    } else {
        response.on_hover_text(NOT_BUILT);
        false
    }
}

/// Where the shimmer pill of an unread count goes: the badge's place at the row's right edge.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn reading_pill(rect: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(rect.right() - 10.0 - 24.0, rect.center().y - 9.0),
        Vec2::new(24.0, 18.0),
    )
}

/// `.nav a .count.bad`: the number in a red pill at the row's right edge. Zero draws nothing:
/// "no problems" is the absence of a badge, not a "0" (the mock shows the pill only when bad).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn problems_badge(painter: &egui::Painter, p: &Palette, rect: egui::Rect, count: usize) {
    if count == 0 {
        return;
    }
    let galley = painter.layout_no_wrap(count.to_string(), theme::semibold_font(11.5), p.bad);
    let size = Vec2::new((galley.size().x + 12.0).max(18.0), 18.0);
    let pill = egui::Rect::from_min_size(
        egui::pos2(rect.right() - 10.0 - size.x, rect.center().y - size.y / 2.0),
        size,
    );
    painter.rect_filled(pill, 9, p.bad_soft);
    painter.galley(
        egui::pos2(
            pill.center().x - galley.size().x / 2.0,
            pill.center().y - galley.size().y / 2.0,
        ),
        galley,
        p.bad,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from design/mock/index.html (contract, F5): `renderNav` strips scheme
    // and path; credentials in a URL must never be shown (rule D7).
    #[test]
    fn server_host_keeps_host_and_port_only() {
        assert_eq!(server_host("https://10.4.0.1:6443"), "10.4.0.1:6443");
        assert_eq!(
            server_host("https://api.example.com/k8s/clusters/c-1?x=y"),
            "api.example.com"
        );
        assert_eq!(
            server_host("https://admin:hunter2@api.example.com:6443/"),
            "api.example.com:6443"
        );
        assert_eq!(server_host("api.example.com"), "api.example.com");
    }

    // provenance: derived from the mock's NAV array and the Wave 3 plan (docs/plans/wave-3.md,
    // task O): Wave 1 built Namespaces and Pods; Wave 3 registers Deployments, Nodes, Events and
    // Problems. The expected list changed from the Wave 1 one for that reason and no other; the
    // mock's order is Nodes, Namespaces, Events, Problems (Cluster group), then Pods,
    // Deployments (Workloads).
    //
    // Wave 4 task Q (docs/plans/wave-4.md) registers Overview, the fourteen generic lists, Secrets
    // and Custom resources. The expected list grew by exactly those and in the mock's NAV order;
    // Port forwards, Helm releases and the Tools group stay unbuilt.
    //
    // Wave 5 step 0 (docs/plans/wave-5.md, "lensai-app wiring") makes Tools > Terminals and
    // Network > Port forwards built entries (placeholder bodies). The expected list grew by
    // exactly those two, at the mock's NAV positions (Port forwards ends Network; Terminals is
    // the only built Tools entry); Helm releases, Topology, Toolbox and App log stay unbuilt.
    //
    // Wave 6 step 0 (docs/plans/wave-6.md, "lensai-app wiring") moves Helm releases and Topology
    // from unbuilt to built (placeholder bodies until their tasks land), for that reason and no
    // other. Helm releases is the only Packages entry; Topology leads the Tools group, before
    // Terminals. Toolbox and App log stay unbuilt.
    //
    // Waves 10 and 11 (docs/plans/wave-10.md, wave-11.md; the mock's NAV, design/mock/index.html
    // lines 850-855) add Secret sync at the end of Config, a Scaling group (Scaling home, KEDA
    // scalers, Vertical recommendations, Karpenter) between Config and Storage, and a Delivery
    // group (Delivery home, Argo CD applications, Flux resources, Rollouts) between Packages and
    // Custom resources, all built. The list grew by exactly those nine, and the mock's NAV by them
    // to 38 entries.
    #[test]
    fn the_built_entries_are_the_wave_1_3_4_5_6_10_and_11_screens_in_the_mocks_order() {
        let built: Vec<NavItem> = NAV_GROUPS
            .iter()
            .flat_map(|(_, items)| items.iter().copied())
            .filter(|i| i.is_built())
            .collect();
        assert_eq!(
            built,
            vec![
                NavItem::Overview,
                NavItem::Nodes,
                NavItem::Namespaces,
                NavItem::Events,
                NavItem::Problems,
                NavItem::Pods,
                NavItem::Deployments,
                NavItem::StatefulSets,
                NavItem::DaemonSets,
                NavItem::Jobs,
                NavItem::CronJobs,
                NavItem::Services,
                NavItem::Ingresses,
                NavItem::NetworkPolicies,
                NavItem::PortForwards,
                NavItem::ConfigMaps,
                NavItem::Secrets,
                NavItem::Autoscalers,
                NavItem::SecretSync,
                NavItem::ScalingHome,
                NavItem::KedaScalers,
                NavItem::VerticalRecommendations,
                NavItem::Karpenter,
                NavItem::VolumeClaims,
                NavItem::Volumes,
                NavItem::StorageClasses,
                NavItem::ServiceAccounts,
                NavItem::RolesAndBindings,
                NavItem::HelmReleases,
                NavItem::DeliveryHome,
                NavItem::ArgoApps,
                NavItem::FluxResources,
                NavItem::Rollouts,
                NavItem::CustomResources,
                NavItem::Topology,
                NavItem::Terminals,
            ]
        );
        let total: usize = NAV_GROUPS.iter().map(|(_, items)| items.len()).sum();
        assert_eq!(total, 38, "the mock's NAV has 38 entries");
    }
}
