//! A workload's side pane on the Scaling home (`PANE_DETAIL.scaling`, `chainFor` and
//! `replicaHistory` in `design/mock/index.html`): the replica tiles, the scaling chain from
//! `kubecortex_core::scaling_chain` (each link with the evidence the engine found, or why it is not
//! established), and the replica history `Api::replica_history` kept while the app was open.
//! Pin replicas and Pause or Resume of a KEDA `ScaledObject` are [`OpsAsk`]s.
//!
//! Left out (listed in the report): the history as a drawn chart (it is a list of the engine's
//! samples and gaps here).

use super::a11;
use super::common::{self, Cell, Row, Tone};
use super::scaling::count;
use super::{OpsAsk, OpsFeed, OpsRequest, Out, more, words};
use crate::screens::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    ChainNode, ChainStage, GapReason, HistoryEntry, KedaPause, LinkEvidence, LinkState,
    NodePresence, ScalerKind, ScalingInputs, ScalingRow, ToolRead,
};
use std::fmt::Write as _;

const ICON: &str = egui_phosphor::regular::TREND_UP;

/// Draws the pane of `row`.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (inputs, row): (&ScalingInputs, &ScalingRow),
    feed: &OpsFeed<'_>,
    expanded: bool,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let w = &row.workload;
    let keda = row
        .scalers
        .iter()
        .find(|s| matches!(s.kind, ScalerKind::ScaledObject));
    let paused = keda.and_then(|s| keda_pause(inputs, &w.namespace, &s.name));
    common::head(
        ui,
        ctx,
        (
            ICON,
            &format!("{} in {}", w.kind.kind_name(), w.namespace),
            &w.name,
        ),
        |ui| {
            let (t, l) = words::row_status(&row.status);
            pill(ui, &p, t, &l);
            for s in &row.scalers {
                pill(
                    ui,
                    &p,
                    PillTone::Idle,
                    &format!("{} {}", words::scaler(s.kind), s.name),
                );
            }
        },
        |ui| {
            let pin = egui_phosphor::regular::PUSH_PIN;
            let action = a11::Action {
                kind: ChangeKind::PinReplicas,
                target: (Some(&w.namespace), w.kind.kind_name(), &w.name),
                button: (pin, "Pin replicas"),
                primary: expanded,
            };
            if a11::action(ui, ctx, feed, &action) {
                out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::PinReplicas {
                    workload: w.clone(),
                    current: row.current,
                })));
            }
            if let Some(s) = keda {
                let running = matches!(paused, Some(KedaPause::Running));
                let label = if running {
                    "Pause ScaledObject"
                } else {
                    "Resume ScaledObject"
                };
                let icon = egui_phosphor::regular::PAUSE;
                let action = a11::Action {
                    kind: ChangeKind::ScaledObjectPause,
                    target: (Some(&w.namespace), "ScaledObject", &s.name),
                    button: (icon, label),
                    primary: false,
                };
                if a11::action(ui, ctx, feed, &action) {
                    out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::KedaPause {
                        namespace: w.namespace.clone(),
                        name: s.name.clone(),
                        pause: running,
                    })));
                }
            }
        },
    );
    tiles(ui, ctx, row);
    chain(ui, ctx, inputs, row);
    history(ui, ctx, feed, row);
    more::workload(ui, ctx, feed, w);
}

fn keda_pause<'a>(inputs: &'a ScalingInputs, namespace: &str, name: &str) -> Option<&'a KedaPause> {
    let ToolRead::Read(keda) = &inputs.keda else {
        return None;
    };
    keda.scaled_objects
        .iter()
        .find(|o| o.namespace == namespace && o.name == name)
        .map(|o| &o.pause)
}

fn stage(stage: ChainStage, row: &ScalingRow) -> &'static str {
    match stage {
        ChainStage::ScaledObject => "ScaledObject",
        ChainStage::Hpa => "HorizontalPodAutoscaler",
        ChainStage::Workload => row.workload.kind.kind_name(),
        ChainStage::PendingPods => "Pending pods",
        ChainStage::NodeClaim => "NodeClaim",
        ChainStage::NodePool => "NodePool",
    }
}

/// The chain: each stage, then the link to the next with its evidence or why it is missing.
fn chain(ui: &mut Ui, ctx: &ContentCtx<'_>, inputs: &ScalingInputs, row: &ScalingRow) {
    let theme = ctx.theme;
    let worked = kubecortex_core::scaling_chain(inputs, &row.workload);
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "How it scales");
        for (i, node) in worked.nodes.iter().enumerate() {
            chain_node(ui, ctx, node, row);
            if let Some(link) = worked.links.get(i) {
                chain_link(ui, ctx, link);
            }
        }
        if !worked.pools_at_limit.is_empty() {
            common::notice(
                ui,
                &theme,
                Tone::Bad,
                "A NodePool is at its limit",
                &worked.pools_at_limit,
            );
        }
        if let NodePresence::Found { items } = &worked.vpas {
            let names: Vec<String> = items.iter().map(|i| i.name.clone()).collect();
            common::notice(
                ui,
                &theme,
                Tone::Info,
                "Vertical recommendations",
                &[format!(
                    "VPA {} targets this workload; it changes requests, not the replica count.",
                    names.join(", ")
                )],
            );
        }
    });
}

fn chain_node(ui: &mut Ui, ctx: &ContentCtx<'_>, node: &ChainNode, row: &ScalingRow) {
    let theme = ctx.theme;
    let p = theme.palette;
    let kind = stage(node.stage, row);
    let (tone, body) = match &node.presence {
        NodePresence::Found { items } => (
            PillTone::Ok,
            items
                .iter()
                .map(|i| match &i.namespace {
                    Some(ns) => format!("{ns}/{}", i.name),
                    None => i.name.clone(),
                })
                .collect::<Vec<_>>()
                .join(", "),
        ),
        NodePresence::NotReadable { reason } => (PillTone::Warn, format!("Cannot list: {reason}")),
        NodePresence::NotInstalled { reason } => {
            (PillTone::Idle, format!("Not installed: {reason}"))
        }
        NodePresence::Nothing { reason } => (PillTone::Idle, reason.clone()),
    };
    egui::Frame::new()
        .fill(p.sheet_2)
        .stroke(egui::Stroke::new(1.0, p.line))
        .corner_radius(egui::CornerRadius::same(theme.radii.m))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(kind).size(12.0).color(p.ink_3));
                pill(
                    ui,
                    &p,
                    tone,
                    match tone {
                        PillTone::Ok => "Found",
                        PillTone::Warn => "Cannot list",
                        PillTone::Bad | PillTone::Idle => "None",
                    },
                );
            });
            ui.add(egui::Label::new(RichText::new(body).color(p.ink)).wrap());
        });
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn chain_link(ui: &mut Ui, ctx: &ContentCtx<'_>, link: &LinkState) {
    let theme = ctx.theme;
    let p = theme.palette;
    let (color, text) = match link {
        LinkState::Established { evidence, unlinked } => {
            let mut text = match evidence {
                LinkEvidence::Fields(fields) => format!("Linked by {}", fields.join(", ")),
                LinkEvidence::Event {
                    reason,
                    reporting,
                    at,
                } => format!(
                    "Linked by the {reason} event from {reporting} ({}). An event, not a field.",
                    common::ago(*at, ctx.view.now, "time not recorded")
                ),
            };
            if !unlinked.is_empty() {
                let _ = write!(text, ". Not linked: {}", unlinked.join(", "));
            }
            (p.line_2, text)
        }
        LinkState::NotEstablished { reason } => (p.bad, format!("Not established: {reason}")),
        LinkState::NotApplicable { reason } => (p.line, reason.clone()),
    };
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 18,
            right: 0,
            top: 4,
            bottom: 4,
        })
        .show(ui, |ui| {
            let top = ui.cursor().min;
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(p.ink_2)).wrap());
            let bottom = ui.min_rect().bottom();
            ui.painter()
                .vline(top.x - 10.0, top.y..=bottom, egui::Stroke::new(2.0, color));
        });
}

/// The replica history the engine kept: samples and the gaps it could not see, never filled in.
fn history(ui: &mut Ui, ctx: &ContentCtx<'_>, feed: &OpsFeed<'_>, row: &ScalingRow) {
    let theme = ctx.theme;
    let Some((api, context)) = feed.api else {
        return;
    };
    let kept = api.replica_history(context, &row.workload);
    if kept.entries.is_empty() {
        common::section(ui, &theme, |ui| {
            common::heading(ui, &theme, "Replica history");
            common::muted(
                ui,
                &theme,
                "Nothing seen yet: the history starts when the app opens.",
            );
        });
        return;
    }
    let now = ctx.view.now;
    let rows: Vec<Row> = kept
        .entries
        .iter()
        .rev()
        .take(12)
        .enumerate()
        .map(|(i, e)| match e {
            HistoryEntry::Sample { at, desired, ready } => Row {
                key: format!("history-{i}"),
                cells: vec![
                    Cell::Muted(common::ago(Some(*at), now, "")),
                    Cell::Text(count(*desired)),
                    Cell::Text(ready.to_string()),
                ],
            },
            HistoryEntry::Gap { from, reason, .. } => Row {
                key: format!("history-{i}"),
                cells: vec![
                    Cell::Muted(common::ago(Some(*from), now, "")),
                    Cell::Pill(PillTone::Idle, "Unknown".to_owned()),
                    Cell::Muted(match reason {
                        GapReason::WatchDropped => "the watch dropped".to_owned(),
                        GapReason::ReadFailed { reason } => reason.clone(),
                        GapReason::ContextClosed => "the app or context was closed".to_owned(),
                        GapReason::NoSample => {
                            "no sample arrived; the cause was not seen".to_owned()
                        }
                    }),
                ],
            },
        })
        .collect();
    let columns = vec![
        common::column("Seen", Some(100.0), false),
        common::column("Desired", Some(90.0), false),
        common::column("Ready", None, false),
    ];
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "Replica history");
        common::table_fit(ui, ctx, ("scaling-history", &columns), &rows, None);
        common::muted(
            ui,
            &theme,
            &format!(
                "{} Only what this app saw while it was open; gaps are unknown, never filled in.",
                kept.label
            ),
        );
    });
}

/// The replica tiles; every figure is the engine's.
fn tiles(ui: &mut Ui, ctx: &ContentCtx<'_>, row: &ScalingRow) {
    let theme = ctx.theme;
    let p = theme.palette;
    common::section(ui, &theme, |ui| {
        ui.columns(4, |cols| {
            let tiles = [
                ("Current", row.current.to_string()),
                ("Desired", count(row.desired)),
                ("Ready", row.ready.to_string()),
                ("Pending pods", row.pending.to_string()),
            ];
            for (col, (label, value)) in cols.iter_mut().zip(tiles) {
                col.label(RichText::new(label).size(12.0).color(p.ink_3));
                col.label(RichText::new(value).size(20.0).color(p.ink));
            }
        });
        common::muted(
            ui,
            &theme,
            &format!("Minimum {}, maximum {}.", count(row.min), count(row.max)),
        );
    });
}
