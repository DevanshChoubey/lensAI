//! The sidebar: the context header card, the "Go to" button, the SRE agent link, the kind
//! navigation and the foot with Settings and Theme, as in the mock's `renderNav`
//! (`design/mock/index.html`; Wave 28 moved the links and the foot here from the cluster rail).
//!
//! Namespaces, Pods and (Wave 3) Deployments, Nodes, Events and Problems are real, and from Wave 4
//! so are Overview, the fourteen generic lists, Secrets and Custom resources (the last three are
//! placeholders until their tasks land). Every entry opens a screen: an entry with no screen is not
//! drawn (rule F7). The only count is the Problems badge, and it
//! is whatever `Api::problems` returned; the sidebar never counts anything itself (rule C5).

use super::ContextView;
use super::fit::mid_label;
use super::nav_rows;
pub use super::ops_nav::OpsScreen;
use crate::menu::ScreenPress;
use crate::theme::{self, Palette, Theme, icons};
use egui::{
    Align, FontId, Layout, Margin, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, WidgetType,
};
use kubecortex_core::KindList;
use std::collections::{BTreeMap, BTreeSet};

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
    /// Cluster > Timeline (Wave 40): events and the changes the app saw, in one feed.
    Timeline,
    /// Cluster > Problems.
    Problems,
    /// Cluster > Upgrade check (Wave 39).
    UpgradeCheck,
    /// Cluster > Best practice (Wave 39).
    BestPractice,
    /// Insights > Vulnerabilities (Wave 40).
    Vulnerabilities,
    /// Insights > Cost (Wave 40).
    Cost,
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
    /// Access > Permissions (Wave 40).
    Permissions,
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
    /// Tools > Compare (Wave 40): two objects of one kind, side by side.
    Compare,
    /// Tools > Terminals.
    Terminals,
    /// Tools > Toolbox.
    Toolbox,
    /// Tools > App log.
    AppLog,
    /// The SRE agent (Wave 34): one link under Go to, outside the groups, drawn with or without
    /// an open context (it watches the contexts the user chose, not the open one).
    SreAgent,
}

impl NavItem {
    /// What the Go to palette matches besides the title: the `GitOps` list also answers to its
    /// old name and the tools it lists (Wave 29 renamed "Argo CD applications").
    pub fn search_words(self) -> String {
        if self == Self::ArgoApps {
            return format!(
                "{} (Argo CD applications, Flux Kustomizations and HelmReleases)",
                self.title()
            );
        }
        self.title().to_owned()
    }

    /// The label (the mock's `TITLES`).
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Nodes => "Nodes",
            Self::Namespaces => "Namespaces",
            Self::Events => "Events",
            Self::Timeline => "Timeline",
            Self::Problems => "Problems",
            Self::UpgradeCheck => "Upgrade check",
            Self::BestPractice => "Best practice",
            Self::Vulnerabilities => "Vulnerabilities",
            Self::Cost => "Cost",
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
            Self::Permissions => "Permissions",
            Self::HelmReleases => "Helm releases",
            Self::DeliveryHome => "Delivery",
            Self::ArgoApps => "GitOps applications",
            Self::FluxResources => "Flux resources",
            Self::Rollouts => "Rollouts",
            Self::CustomResources => "Custom resources",
            Self::Topology => "Topology",
            Self::Compare => "Compare",
            Self::Terminals => "Terminals",
            Self::Toolbox => "Toolbox",
            Self::AppLog => "App log",
            Self::SreAgent => "SRE agent",
        }
    }

    /// The Phosphor glyph (the mock's `ICONS`).
    pub fn icon(self) -> &'static str {
        match self {
            Self::Overview => icons::SQUARES_FOUR,
            Self::Nodes => icons::HARD_DRIVES,
            Self::Namespaces => icons::FOLDERS,
            Self::Events => icons::BELL,
            Self::Timeline => egui_phosphor::regular::CLOCK_COUNTER_CLOCKWISE,
            Self::Problems => icons::WARNING,
            Self::UpgradeCheck => egui_phosphor::regular::ARROW_CIRCLE_UP,
            Self::BestPractice => egui_phosphor::regular::LIST_CHECKS,
            Self::Vulnerabilities => egui_phosphor::regular::BUG,
            Self::Cost => egui_phosphor::regular::COINS,
            Self::Pods => icons::CUBE,
            Self::Deployments => icons::STACK,
            Self::StatefulSets => icons::STACK_SIMPLE,
            Self::DaemonSets => icons::CIRCLES_THREE,
            Self::Jobs => icons::LIGHTNING,
            Self::CronJobs => icons::CLOCK_COUNTER_CLOCKWISE,
            Self::Services => icons::SHARE_NETWORK,
            Self::Ingresses => icons::GLOBE,
            Self::NetworkPolicies | Self::Permissions => icons::SHIELD_CHECK,
            Self::PortForwards => icons::PLUGS_CONNECTED,
            Self::ConfigMaps => icons::FILE_CODE,
            Self::Secrets => icons::KEY,
            Self::Autoscalers => icons::GAUGE,
            Self::SecretSync => egui_phosphor::regular::VAULT,
            Self::ScalingHome => egui_phosphor::regular::TREND_UP,
            // The SRE agent's pulse is the mock's (`ICONS.pulse`), as KEDA's is.
            Self::KedaScalers | Self::SreAgent => egui_phosphor::regular::PULSE,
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
            Self::Compare => egui_phosphor::regular::GIT_DIFF,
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
            Self::Timeline => Screen::Timeline,
            Self::Problems => Screen::Problems,
            Self::UpgradeCheck => Screen::UpgradeCheck,
            Self::BestPractice => Screen::BestPractice,
            Self::Vulnerabilities => Screen::Vulnerabilities,
            Self::Cost => Screen::Cost,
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
            Self::Permissions => Screen::Permissions,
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
            Self::Compare => Screen::Compare,
            Self::Toolbox => Screen::Toolbox,
            Self::AppLog => Screen::AppLog,
            Self::SreAgent => Screen::SreAgent,
        }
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
    /// Events and saved changes in one feed (Wave 40).
    Timeline,
    /// What is failing or stuck, worked out by the engine.
    Problems,
    /// Cluster > Upgrade check (Wave 39).
    UpgradeCheck,
    /// Cluster > Best practice (Wave 39).
    BestPractice,
    /// Insights > Vulnerabilities (Wave 40).
    Vulnerabilities,
    /// Insights > Cost (Wave 40).
    Cost,
    /// Access > Permissions (Wave 40).
    Permissions,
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
    /// Tools > Compare (Wave 40).
    Compare,
    /// Delivery, Scaling and Secret sync (Waves 10 and 11).
    Ops(OpsScreen),
    /// Tools > Toolbox (Wave 36): the command-line tools and the auth plugins.
    Toolbox,
    /// Tools > App log (Wave 36): the app's own log.
    AppLog,
    /// The SRE agent's issues (Wave 34), across the watched contexts.
    SreAgent,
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
            NavItem::Timeline,
            NavItem::Problems,
            NavItem::UpgradeCheck,
            NavItem::BestPractice,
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
        &[
            NavItem::ServiceAccounts,
            NavItem::RolesAndBindings,
            NavItem::Permissions,
        ],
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
    ("Insights", &[NavItem::Vulnerabilities, NavItem::Cost]),
    ("Custom resources", &[NavItem::CustomResources]),
    (
        "Tools",
        &[
            NavItem::Topology,
            NavItem::Compare,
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
    Open(NavItem, ScreenPress),
    /// A group header was clicked.
    ToggleGroup(&'static str),
    /// The "Go to" row was clicked.
    OpenPalette,
    /// A context was picked in the switcher the card opens (UXR-C3).
    Switch(super::switcher::SwitcherPick),
    /// The Collapse or Expand button was clicked (U21).
    ToggleIcons,
    /// Settings or Theme in the foot was clicked (Wave 28).
    Foot(super::sidebar_links::FootAction),
}

/// What the sidebar draws besides the fixed navigation.
pub(super) struct SidebarState<'a> {
    /// The icon layout (Ctrl+B, U21).
    pub compact: bool,
    /// The counts the engine gave, by entry (U9), Problems included.
    pub counts: &'a BTreeMap<NavItem, super::chrome::NavCount>,
    /// The Problems count is not read yet: a shimmer pill, never a 0.
    pub problems_reading: bool,
}

/// Draws the sidebar into `ui` (already inside its panel, 232 px, or 52 px in the icon layout).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    contexts: &[ContextView],
    context: Option<&ContextView>,
    current: NavItem,
    collapsed: &BTreeSet<&'static str>,
    state: &SidebarState<'_>,
) -> Vec<SidebarAction> {
    let palette = &theme.palette;
    let mut actions = Vec::new();
    ui.spacing_mut().item_spacing.y = 2.0;
    // macOS: the system's buttons sit here, above the card (Wave 28).
    super::window_frame::system_buttons_strip(ui);
    let card = if state.compact {
        compact_card(ui, theme, context)
    } else {
        context_card(ui, theme, context)
    };
    let open = context.map(|c| &c.id);
    if let Some(pick) = super::switcher::show(ui, theme, &card, contexts, open) {
        actions.push(SidebarAction::Switch(pick));
    }
    if go_to_button(ui, palette, state.compact) {
        actions.push(SidebarAction::OpenPalette);
    }
    // Wave 34: the SRE agent sits under Go to, outside the groups, with or without an open
    // context (the mock's `renderNav` override, `margin-top:4px`). Home waits for its screen (PR 56
    // review): no link is drawn for it.
    ui.add_space(4.0);
    let sre = NavItem::SreAgent;
    let shown = nav_rows::RowCount {
        count: state.counts.get(&sre),
        reading: false,
    };
    let press = nav_rows::nav_row(ui, palette, (sre, sre == current), shown, state.compact);
    actions.extend(press.map(|press| SidebarAction::Open(sre, press)));
    // The list scrolls; the foot stays pinned under it (`.nav-foot{position:sticky;bottom:0}`).
    let foot_h = super::sidebar_links::foot_height(state.compact);
    ScrollArea::vertical()
        .max_height((ui.available_height() - foot_h).max(0.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // The mock's nav rows are 28.8 px apart with no gap (`.nav a`).
            ui.spacing_mut().item_spacing.y = 0.0;
            // Every group is a cluster's: with no context open none is drawn, rather than drawn
            // off (PR 56 review).
            let groups = if context.is_some() { NAV_GROUPS } else { &[] };
            for (group, items) in groups {
                if state.compact {
                    nav_rows::icon_divider(ui, palette);
                } else {
                    let closed = collapsed.contains(group);
                    if group_header(ui, palette, group, closed) {
                        actions.push(SidebarAction::ToggleGroup(group));
                    }
                    if closed {
                        continue;
                    }
                }
                for item in *items {
                    let reading = *item == NavItem::Problems
                        && state.problems_reading
                        && !state.counts.contains_key(item);
                    let shown = nav_rows::RowCount {
                        count: state.counts.get(item),
                        reading,
                    };
                    let row = (*item, *item == current);
                    let press = nav_rows::nav_row(ui, palette, row, shown, state.compact);
                    actions.extend(press.map(|press| SidebarAction::Open(*item, press)));
                }
            }
            if nav_rows::collapse_button(ui, palette, state.compact) {
                actions.push(SidebarAction::ToggleIcons);
            }
        });
    actions.extend(super::sidebar_links::foot(ui, theme, state.compact).map(SidebarAction::Foot));
    actions
}

/// The icon layout's context card: the context's colour swatch alone (`w19-sbi .nav-ctx`). It
/// opens the switcher like the full card.
fn compact_card(ui: &mut Ui, theme: &Theme, context: Option<&ContextView>) -> egui::Response {
    let p = &theme.palette;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    let radius = theme.radii.l;
    ui.painter().rect_filled(rect, radius, p.sheet);
    ui.painter()
        .rect_stroke(rect, radius, Stroke::new(1.0, p.line), StrokeKind::Inside);
    let swatch = egui::Rect::from_center_size(rect.center(), Vec2::splat(12.0));
    ui.painter()
        .rect_filled(swatch, 3, context.map_or(p.none, |c| c.color));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Switch context (C)"));
    ui.add_space(6.0);
    match context {
        Some(c) => response.on_hover_text(format!("{}\nSwitch context (C)", c.full)),
        None => response.on_hover_text("Switch context (C)"),
    }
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
                        no_cluster_lines(ui, theme);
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

/// The card's words with no context open: "No cluster open" over "Pick one", with the swatch in
/// the no-colour tone (`.nav-ctx.none`, PR 56 review).
fn no_cluster_lines(ui: &mut Ui, theme: &Theme) {
    let p = &theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (swatch, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
        ui.painter().rect_filled(swatch, 3, p.none);
        ui.label(
            RichText::new("No cluster open")
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
    });
    ui.label(RichText::new("Pick one").size(12.0).color(p.ink_3));
}

/// The "Go to" row with its `Ctrl K` key cap (an icon alone in the icon layout). True when
/// clicked.
fn go_to_button(ui: &mut Ui, p: &Palette, compact: bool) -> bool {
    let text = if compact {
        icons::MAGNIFYING_GLASS.to_owned()
    } else {
        format!("{}  Go to", icons::MAGNIFYING_GLASS)
    };
    let response = ui.add(
        egui::Button::new(RichText::new(text).color(p.ink_3))
            .frame(false)
            .min_size(Vec2::new(ui.available_width(), 28.0)),
    );
    if compact {
        response.clone().on_hover_text("Go to (Ctrl K)");
    } else {
        crate::keymap::view::paint_kbd_trailing(ui, p, response.rect, "Ctrl K");
    }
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
    // Wave 5 step 0 (docs/plans/wave-5.md, "kubecortex-app wiring") makes Tools > Terminals and
    // Network > Port forwards built entries (placeholder bodies). The expected list grew by
    // exactly those two, at the mock's NAV positions (Port forwards ends Network; Terminals is
    // the only built Tools entry); Helm releases, Topology, Toolbox and App log stay unbuilt.
    //
    // Wave 6 step 0 (docs/plans/wave-6.md, "kubecortex-app wiring") moves Helm releases and Topology
    // from unbuilt to built (placeholder bodies until their tasks land), for that reason and no
    // other. Helm releases is the only Packages entry; Topology leads the Tools group, before
    // Terminals. Toolbox and App log stay unbuilt.
    //
    // Waves 10 and 11 (docs/plans/wave-10.md, wave-11.md; the mock's NAV, design/mock/index.html
    // lines 850-855) add Secret sync at the end of Config, a Scaling group (Scaling home, KEDA
    // scalers, Vertical recommendations, Karpenter) between Config and Storage, and a Delivery
    // group (Delivery home, Argo CD applications, Flux resources, Rollouts) between Packages and
    // Custom resources, all built. The list grew by exactly those nine, and the mock's NAV by them
    // to 38 entries. Wave 36 (rule F7) first stopped drawing Toolbox and App log, which had no
    // screen, then built both (owner, 2026-12-09: "build before merging"): the sidebar lists 38. Wave 39 (design/mock/NOTES.md, Gaps) adds Upgrade check and Best practice
    // after Problems in the Cluster group, as the mock's NAV has them: 40.
    #[test]
    fn the_built_entries_are_the_wave_1_3_4_5_6_10_and_11_screens_in_the_mocks_order() {
        let built: Vec<NavItem> = NAV_GROUPS
            .iter()
            .flat_map(|(_, items)| items.iter().copied())
            .collect();
        assert_eq!(
            built,
            vec![
                NavItem::Overview,
                NavItem::Nodes,
                NavItem::Namespaces,
                NavItem::Events,
                NavItem::Timeline,
                NavItem::Problems,
                NavItem::UpgradeCheck,
                NavItem::BestPractice,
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
                NavItem::Permissions,
                NavItem::HelmReleases,
                NavItem::DeliveryHome,
                NavItem::ArgoApps,
                NavItem::FluxResources,
                NavItem::Rollouts,
                NavItem::Vulnerabilities,
                NavItem::Cost,
                NavItem::CustomResources,
                NavItem::Topology,
                NavItem::Compare,
                NavItem::Terminals,
                NavItem::Toolbox,
                NavItem::AppLog,
            ]
        );
        let total: usize = NAV_GROUPS.iter().map(|(_, items)| items.len()).sum();
        // derived: design/mock/index.html NAV has 38 entries (counted by hand) and two splices
        // after them (`g.splice(... "upgrade" ...)` and `... "checks" ...`, Cluster group): 40.
        // Wave 36 builds Toolbox and App log, Wave 39 the two spliced entries: all 40 are drawn
        // and each opens a screen. Wave 40's block (index.html, "Wave 40 gaps") pushes five more:
        // Timeline after Events, Permissions last under Access, Compare after Topology, and
        // Wave 40 adds Timeline and Compare, Permissions (Access), and Vulnerabilities and Cost
        // (a new Insights group): the mock's 45.
        assert_eq!(
            total, 45,
            "the mock's 40 entries before Wave 40, Timeline, Compare, Permissions, Vulnerabilities and Cost"
        );
    }
}
