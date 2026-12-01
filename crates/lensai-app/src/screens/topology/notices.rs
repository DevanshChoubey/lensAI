//! The banners over the graph (partial, capped) and the page-level states that replace it
//! (no workloads, no access, not supported). Copy follows `SCREENS.topology` in
//! `design/mock/index.html`; every figure and kind name is the engine's.

use super::words;
use crate::screens::events::Target;
use crate::screens::states::{self, Tone as CardTone};
use crate::screens::{Request, scope_words};
use crate::shell::NavItem;
use crate::theme::{self, Theme};
use egui::{Align, Button, Label, Layout, RichText, Stroke, Ui, vec2};
use lensai_core::{CapNotice, MissingKind, MissingNode, NamespaceScope};

/// A paragraph that wraps, in the body ink.
fn para(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(Label::new(RichText::new(text).color(theme.palette.ink)).wrap());
}

/// The banner over a graph with kinds that could not be read (the mock's "Incomplete: ...").
pub(super) fn partial(ui: &mut Ui, theme: &Theme, missing: &[MissingNode], scope: &NamespaceScope) {
    if missing.is_empty() {
        return;
    }
    let title = words::partial_title(missing);
    states::warn_banner(ui, theme, &title, |ui| {
        for line in words::partial_lines(missing, scope) {
            para(ui, theme, &line);
        }
    });
}

/// The banner over a capped graph, in one line (UXR-P2): "Showing N of M · K hidden", Choose
/// namespaces, and a Details disclosure with what was hidden and what was kept, and a Problems
/// button when not-ready objects were cut too.
pub(super) fn capped(ui: &mut Ui, theme: &Theme, cap: &CapNotice, out: &mut Vec<Request>) {
    let hidden = cap.total.saturating_sub(cap.shown);
    let title = format!(
        "Showing {} of {} objects \u{b7} {hidden} hidden",
        cap.shown, cap.total
    );
    let id = ui.id().with("topology-cap-details");
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let p = &theme.palette;
    egui::Frame::new()
        .fill(p.warn_soft)
        .stroke(Stroke::new(1.0, p.warn.gamma_multiply(0.25)))
        .corner_radius(theme.radii.m)
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(theme::icons::WARNING).color(p.warn));
                ui.label(
                    RichText::new(&title)
                        .font(theme::semibold_font(12.5))
                        .color(p.ink),
                );
                if ui.link("Choose namespaces").clicked() {
                    crate::shell::open_picker(ui.ctx());
                }
                let caret = if open {
                    theme::icons::CARET_DOWN
                } else {
                    theme::icons::CARET_RIGHT
                };
                let details = ui.add(
                    egui::Button::new(RichText::new(format!("Details {caret}")).size(12.0))
                        .frame(false),
                );
                details.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::Button, true, open, "Details")
                });
                if details.clicked() {
                    open = !open;
                }
            });
            if open {
                for line in words::cap_lines(cap) {
                    para(ui, theme, &line);
                }
                if cap.hidden_not_ready > 0 {
                    ui.add_space(6.0);
                    if button(ui, theme, "Problems") && NavItem::Problems.is_built() {
                        out.push(Request::Open(Target::Screen(NavItem::Problems)));
                    }
                }
            }
        });
    ui.data_mut(|d| d.insert_temp(id, open));
    ui.add_space(8.0);
}

/// A plain button in the mock's `.btn` look.
fn button(ui: &mut Ui, theme: &Theme, label: &str) -> bool {
    let p = &theme.palette;
    ui.add(
        Button::new(RichText::new(label).color(p.ink))
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.line_2))
            .corner_radius(egui::CornerRadius::same(theme.radii.m))
            .min_size(vec2(0.0, theme.spacing.control_height)),
    )
    .clicked()
}

/// Some of the six watches have not answered: nothing is drawn as current, and the card names
/// the kinds still waited for (the mock's "connecting" state). Not an empty cluster, not a
/// refusal (rule A1).
pub(super) fn connecting(
    ui: &mut Ui,
    theme: &Theme,
    context: &str,
    (waiting, since): (&[String], Option<std::time::SystemTime>),
) {
    let names: Vec<String> = waiting.iter().map(|k| words::plural(k)).collect();
    let still = if names.is_empty() {
        String::new()
    } else {
        format!(" Still waiting for {}.", words::join_and(&names))
    };
    // Nothing is drawn as a graph until all six kinds have answered (a kind that has not answered
    // would look like a kind with no objects): bars, the label, and which kinds are awaited.
    let region = crate::skeleton::Region {
        what: "the topology",
        from: context,
        since,
    };
    crate::skeleton::block(ui, theme, &region, (6, false));
    ui.add_space(8.0);
    crate::skeleton::caption(
        ui,
        theme,
        &format!(
            "Topology reads Services, Ingresses, Deployments, StatefulSets, DaemonSets and EndpointSlices.{still} Nothing is drawn until all six have answered. This is not an empty cluster."
        ),
    );
}

/// The engine found every kind readable and no workload in scope.
pub(super) fn no_workloads(
    ui: &mut Ui,
    theme: &Theme,
    scope: &NamespaceScope,
    out: &mut Vec<Request>,
) {
    let place = if matches!(scope, NamespaceScope::All) {
        "all namespaces".to_owned()
    } else {
        scope_words(scope).to_owned()
    };
    states::card(
        ui,
        theme,
        CardTone::Quiet,
        theme::icons::GRAPH,
        &format!("No workloads in {place}"),
        &[
            "Topology draws Deployments, StatefulSets and DaemonSets with the Services and Ingresses that reach them. There are none in the current scope. Pick other namespaces with the scope chip above, or switch context.".to_owned(),
        ],
    );
    ui.add_space(12.0);
    // The mock puts the two buttons side by side under the card, centred: two columns, the left
    // one's button against the middle and the right one's too.
    ui.columns_const(|[left, right]| {
        left.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if button(ui, theme, "Choose namespaces") {
                crate::shell::open_picker(ui.ctx());
            }
        });
        right.with_layout(Layout::left_to_right(Align::Min), |ui| {
            if button(ui, theme, "Deployments") && NavItem::Deployments.is_built() {
                out.push(Request::Open(Target::Screen(NavItem::Deployments)));
            }
        });
    });
}

/// Every workload kind could not be read: never "no workloads". "RBAC" only when every kind was
/// refused by RBAC.
pub(super) fn no_access(
    ui: &mut Ui,
    theme: &Theme,
    context: &str,
    scope: &NamespaceScope,
    kinds: &[MissingKind],
) {
    let (names, rbac) = words::no_access_kinds(kinds);
    let place = words::scope_phrase(scope);
    let (title, first, last) = if rbac {
        (
            "You cannot list workloads here".to_owned(),
            format!(
                "Your credentials for {context} are not allowed to list {names} in {place}, so there is nothing to draw. This is an RBAC refusal, not an empty cluster."
            ),
            "Ask a cluster admin for the list permission on those kinds, or switch context."
                .to_owned(),
        )
    } else {
        (
            "Workloads could not be read here".to_owned(),
            format!(
                "{names} could not be listed in {place} on {context}, so there is nothing to draw. This is not an empty cluster."
            ),
            "Check the connection and the permissions, then open the context again.".to_owned(),
        )
    };
    let mut lines = vec![first];
    for kind in kinds {
        lines.push(format!(
            "{}: {}.",
            words::plural(&kind.kind),
            words::why(kind.why)
        ));
    }
    lines.push(last);
    states::card(
        ui,
        theme,
        CardTone::Warn,
        theme::icons::LOCK_SIMPLE,
        &title,
        &lines,
    );
}

/// The engine does not handle the topology here, and says why.
pub(super) fn unsupported(ui: &mut Ui, theme: &Theme, reason: &str) {
    states::card(
        ui,
        theme,
        CardTone::Warn,
        theme::icons::WARNING,
        "Topology cannot be drawn here",
        &[reason.to_owned()],
    );
}
