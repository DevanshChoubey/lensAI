//! The side panel of the selected node (`topoSide` in `design/mock/index.html`): what it is, how
//! ready, what it calls, what calls it, and why each edge exists. Every word is a field of the
//! view; the panel joins them (rule C5).

use super::words;
use crate::screens::Request;
use crate::screens::events::Target;
use crate::screens::pill::{PillTone, pill};
use crate::shell::NavItem;
use crate::theme::{self, Palette, Theme};
use egui::{Frame, Label, Margin, RichText, ScrollArea, Stroke, Ui, vec2};
use lensai_core::{NodeId, NodeKind, Readiness, Tone, TopologyEdge, TopologyNode, TopologyView};

/// The words of the facts: what the first row is called for this kind of node.
fn readiness_label(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Service => "Endpoints",
        NodeKind::Deployment | NodeKind::StatefulSet | NodeKind::DaemonSet => "Ready",
        NodeKind::Ingress
        | NodeKind::ExternalHost
        | NodeKind::OutOfScope
        | NodeKind::Placeholder => "Reachability",
    }
}

/// The muted words beside a "Not checked" pill, where there is something true to say.
fn not_checked_note(kind: NodeKind) -> Option<&'static str> {
    match kind {
        NodeKind::ExternalHost => Some("outside the cluster"),
        NodeKind::Ingress => Some("Ingresses are not checked"),
        NodeKind::Service
        | NodeKind::Deployment
        | NodeKind::StatefulSet
        | NodeKind::DaemonSet
        | NodeKind::OutOfScope
        | NodeKind::Placeholder => None,
    }
}

/// "Service checkout-api": the kind and the name, as the mock's `nm`.
fn name_of(view: &TopologyView, id: &NodeId) -> Option<String> {
    view.graph
        .nodes
        .iter()
        .find(|n| &n.id == id)
        .map(|n| format!("{} {}", n.kind.label(), n.name))
}

/// The edges that enter and leave `id`, in the graph's order.
pub(super) fn edges_of<'a>(
    view: &'a TopologyView,
    id: &NodeId,
) -> (Vec<&'a TopologyEdge>, Vec<&'a TopologyEdge>) {
    let into = view.graph.edges.iter().filter(|e| &e.to == id).collect();
    let out = view.graph.edges.iter().filter(|e| &e.from == id).collect();
    (into, out)
}

/// Draws the details panel for `node`, with its Close bar. A click on a link is pushed to `out`;
/// true when Close was clicked.
pub(super) fn show(
    ui: &mut Ui,
    theme: &Theme,
    view: &TopologyView,
    node: &TopologyNode,
    out: &mut Vec<Request>,
) -> bool {
    let closed = bar(ui, &theme.palette);
    ScrollArea::vertical()
        .id_salt("topology-panel")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            head(ui, &theme.palette, node);
            facts(ui, &theme.palette, view, node);
            if let Some(extra) = not_ready_notice(node) {
                section(ui, &theme.palette, |ui| {
                    notice(ui, &theme.palette, node.tone, &extra, out);
                });
            }
            if node.kind == NodeKind::Placeholder {
                section(ui, &theme.palette, |ui| {
                    placeholder_words(ui, &theme.palette, view, node);
                });
            }
            edges(ui, &theme.palette, view, node);
            section_last(ui, &theme.palette, |ui| {
                ui.label(RichText::new(FOOTER).size(12.0).color(theme.palette.ink_3));
            });
        });
    closed
}

/// The mock's `.pane-bar`: "Details" and a Close button (UXR-P1). True when Close was clicked.
fn bar(ui: &mut Ui, p: &Palette) -> bool {
    let mut closed = false;
    Frame::new()
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Details").size(12.0).color(p.ink_3));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = ui
                        .add(
                            egui::Button::new(RichText::new(theme::icons::X).color(p.ink_3))
                                .frame(false),
                        )
                        .on_hover_text("Close (Esc)");
                    close.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Close details")
                    });
                    closed = close.clicked();
                });
            });
        });
    ui.painter().hline(
        ui.min_rect().x_range(),
        ui.min_rect().bottom(),
        Stroke::new(1.0, p.line),
    );
    closed
}

/// The words over the canvas while nothing is selected.
pub(super) const HINT: &str =
    "Select a node to see what it calls, what calls it and why each edge exists.";

/// The mock's closing words of the panel.
pub(super) const FOOTER: &str = "Edges come from Ingress rules, Service selectors and environment variables that name hosts (host and port only; values from Secrets and ConfigMaps are not read). They are not traffic measurements.";

/// `.dhead`: "Service in <b>payments</b>" and the name.
fn head(ui: &mut Ui, p: &Palette, node: &TopologyNode) {
    Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(node.kind.label()).size(12.0).color(p.ink_3));
                if let Some(ns) = &node.namespace {
                    ui.label(RichText::new("in").size(12.0).color(p.ink_3));
                    ui.label(
                        RichText::new(ns)
                            .font(theme::semibold_font(12.0))
                            .color(p.ink_3),
                    );
                }
            });
            ui.add_space(4.0);
            ui.add(
                Label::new(
                    RichText::new(&node.name)
                        .font(theme::semibold_font(15.0))
                        .color(p.ink),
                )
                .wrap(),
            );
        });
}

/// A section with the mock's `.dsec` padding and a line under it.
fn section(ui: &mut Ui, p: &Palette, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
    let y = ui.cursor().top();
    ui.painter()
        .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, p.line));
}

/// The last section: no line under it.
fn section_last(ui: &mut Ui, _p: &Palette, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

/// The facts: readiness, calls out to, called by.
fn facts(ui: &mut Ui, p: &Palette, view: &TopologyView, node: &TopologyNode) {
    let (into, out) = edges_of(view, &node.id);
    let names = |edges: &[&TopologyEdge], pick: fn(&TopologyEdge) -> &NodeId| -> Vec<String> {
        edges
            .iter()
            .filter_map(|e| name_of(view, pick(e)))
            .collect()
    };
    let calls = names(&out, |e| &e.to);
    let called = names(&into, |e| &e.from);
    section(ui, p, |ui| {
        egui::Grid::new("topology-facts")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .min_col_width(130.0)
            .show(ui, |ui| {
                ui.label(RichText::new(readiness_label(node.kind)).color(p.ink_3));
                ready_value(ui, p, node);
                ui.end_row();
                list_row(ui, p, "Calls out to", &calls);
                list_row(ui, p, "Called by", &called);
            });
    });
}

fn ready_value(ui: &mut Ui, p: &Palette, node: &TopologyNode) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        pill(ui, p, PillTone::of(node.tone), &node.readiness.label());
        if node.readiness == Readiness::NotChecked
            && let Some(note) = not_checked_note(node.kind)
        {
            ui.label(RichText::new(note).color(p.ink_3));
        }
    });
}

fn list_row(ui: &mut Ui, p: &Palette, label: &str, names: &[String]) {
    ui.label(RichText::new(label).color(p.ink_3));
    if names.is_empty() {
        ui.label(RichText::new("nothing found").color(p.ink_3));
    } else {
        ui.add(Label::new(RichText::new(names.join(", ")).color(p.ink)).wrap());
    }
    ui.end_row();
}

/// The not-ready sentence for a node the engine toned Bad or Warn.
fn not_ready_notice(node: &TopologyNode) -> Option<String> {
    match node.tone {
        Tone::Bad | Tone::Warn => Some(format!(
            "Not fully ready: {}. Red edges lead to something that is not fully ready. This shows where readiness is short, not why. ",
            node.readiness.label()
        )),
        Tone::Ok | Tone::Idle => None,
    }
}

/// `.notice.bad` or `.notice.warn` with the link to Events.
fn notice(ui: &mut Ui, p: &Palette, tone: Tone, text: &str, out: &mut Vec<Request>) {
    let (ink, soft) = match tone {
        Tone::Bad => (p.bad, p.bad_soft),
        Tone::Warn | Tone::Ok | Tone::Idle => (p.warn, p.warn_soft),
    };
    Frame::new()
        .fill(soft)
        .stroke(Stroke::new(1.0, ink.gamma_multiply(0.25)))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.label(RichText::new(theme::icons::WARNING).size(18.0).color(ink));
                ui.vertical(|ui| {
                    ui.add(Label::new(RichText::new(text).color(p.ink)).wrap());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        links(ui, p, out);
                        ui.label(RichText::new("hold the reasons.").color(p.ink));
                    });
                });
            });
        });
}

/// "Events and the pods' Logs", with Events a link where the app can go there.
fn links(ui: &mut Ui, p: &Palette, out: &mut Vec<Request>) {
    let events = ui.add(
        Label::new(RichText::new("Events").color(p.info))
            .selectable(false)
            .sense(egui::Sense::click()),
    );
    if events.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if events.clicked() && NavItem::Events.is_built() {
        out.push(Request::Open(Target::Screen(NavItem::Events)));
    }
    ui.label(RichText::new("and the pods' Logs").color(p.ink));
}

/// Why a stand-in box is on the canvas: the kind that could not be read, or the objects the cap
/// hid.
fn placeholder_words(ui: &mut Ui, p: &Palette, view: &TopologyView, node: &TopologyNode) {
    let text = match view.graph.missing.iter().find(|m| m.node == node.id) {
        Some(m) => format!(
            "{} could not be read: {}. Nothing of that kind is drawn.",
            words::plural(&m.kind),
            words::why(m.why)
        ),
        None => "Objects the graph does not draw. The notice above the graph says how many, and of which kinds.".to_owned(),
    };
    ui.add(Label::new(RichText::new(text).color(p.ink)).wrap());
}

/// "Why these edges exist": the engine's sentence for each edge, into the node first.
fn edges(ui: &mut Ui, p: &Palette, view: &TopologyView, node: &TopologyNode) {
    let (into, out) = edges_of(view, &node.id);
    section(ui, p, |ui| {
        ui.label(
            RichText::new("Why these edges exist")
                .font(theme::semibold_font(13.0))
                .color(p.ink_2),
        );
        ui.add_space(10.0);
        if into.is_empty() && out.is_empty() {
            ui.label(RichText::new("No edges.").color(p.ink_3));
        }
        for edge in into.iter().chain(out.iter()) {
            ui.add_space(3.0);
            ui.add(Label::new(RichText::new(&edge.why).size(12.5).color(p.ink)).wrap());
            ui.add_space(3.0);
        }
    });
}
