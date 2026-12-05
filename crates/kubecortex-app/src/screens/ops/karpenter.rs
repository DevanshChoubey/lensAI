//! Karpenter (`SCREENS.karpenter` and `PANE_DETAIL.nodepool` in `design/mock/index.html`): the
//! pools the engine says are at a limit, the pending pods, and the `NodePools` with their limits
//! against usage. A pool's pane lists its `NodeClaims`, each with Protect from disruption or Allow
//! disruption as an [`OpsAsk::Protect`] on the node (or on the claim while it has no node).
//!
//! Left out (listed in the report): the usage bars (limits and usage are text), the pending pods
//! sitting over the pools rather than under them (the list fills the space left), zones and the
//! disruption budget (the engine does not read them), and `NodePool` Edit.
//!
//! The header filter (Wave 17) narrows the pending pods, the `NodeClaims` and the `NodePools`, each
//! table on its own; the limit notices stay. A pending pod's `NodeClaim` is not matched: no field
//! gives it (`docs/interface-requests.md`).

use super::a11;
use super::common::{self, Cell, ListPane, Row, Tone};
use super::filter::{self, Field};
use super::scaling_lists::conditions;
use super::{OpsAsk, OpsFeed, OpsRequest, Out, Sub, more};
use crate::screens::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use egui::Ui;
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    KarpenterInputs, Known, NodeClaim, NodeClaimStage, NodePool, OperatorFamily, PendingPod,
    PoolLimit, ProtectKind, Protection,
};

/// The `NodePools` list's columns.
fn columns() -> Vec<crate::screens::table::Column> {
    vec![
        common::column("NodePool", None, false),
        common::column("NodeClaims", Some(100.0), false),
        common::column("Limits against usage", Some(320.0), false),
        common::column("State", Some(150.0), false),
    ]
}

/// Draws the screen.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let Some(inputs) = common::scaling_inputs(ui, ctx, feed, ("Karpenter", &columns())) else {
        return;
    };
    let Some(karp) = common::tool_read(ui, &ctx.theme, &inputs.karpenter, "Karpenter", out) else {
        return;
    };
    let filter = ctx.filter().to_owned();
    let shown = Shown {
        pools: karp
            .pools
            .iter()
            .filter(|p| filter::pool(p, &filter))
            .collect(),
        pending: inputs
            .pending
            .iter()
            .filter(|p| filter::pending(p, &filter))
            .collect(),
        claims: karp
            .claims
            .iter()
            .filter(|c| filter::claim(c, &filter))
            .collect(),
    };
    let total = karp.pools.len() + inputs.pending.len() + karp.claims.len();
    let count = shown.pools.len() + shown.pending.len() + shown.claims.len();
    let field = Field {
        noun: "Karpenter objects",
        hint: "Filter by name, namespace, NodePool or node",
        // The scaling read takes no namespace scope: the lists always span namespaces.
        by_namespace: true,
    };
    filter::field(ui, ctx, sub, &field, (count, total));
    let all: Vec<Row> = karp.pools.iter().map(|p| pool_row(karp, p)).collect();
    let rows: Vec<Row> = shown.pools.iter().map(|p| pool_row(karp, p)).collect();
    let list = ListPane {
        id: "karpenter-pools",
        columns: columns(),
        rows: &rows,
        labels: ("NodePool", "Close details"),
    };
    let mut asks = Vec::new();
    common::filtered_list_with_pane(
        ui,
        ctx,
        sub,
        (&list, &all),
        |ui, ctx| {
            notices(ui, ctx, karp);
            if total > 0 && count == 0 {
                let nouns = (
                    "NodePool, pending pod or NodeClaim",
                    "NodePools, pending pods or NodeClaims",
                );
                filter::no_match_unscoped(ui, ctx, nouns, total);
                return;
            }
            above(ui, ctx, (karp, &inputs.pending), &shown);
            if rows.is_empty() && !all.is_empty() {
                filter::none_line(ui, ctx, "NodePools");
            }
        },
        |ui, ctx, key, _expanded, _tab| {
            if let Some(pool) = karp.pools.iter().find(|p| p.name == key) {
                pane(ui, ctx, (karp, pool), feed, &mut asks);
            }
        },
    );
    out.extend(asks);
    common::muted(
        ui,
        &ctx.theme,
        "Usage is the NodePool's status.resources; limits are its spec.limits. A NodeClaim belongs \
         to a pool by its karpenter.sh/nodepool label.",
    );
}

fn claims_of<'a>(
    karp: &'a KarpenterInputs,
    pool: &'a NodePool,
) -> impl Iterator<Item = &'a NodeClaim> {
    karp.claims
        .iter()
        .filter(|c| c.nodepool_label.as_deref() == Some(pool.name.as_str()))
}

fn limit_text(l: &PoolLimit) -> String {
    let used = l.used.map_or_else(
        || "usage not reported".to_owned(),
        kubecortex_core::Amount::display,
    );
    format!("{} {used} of {}", l.resource, l.limit.display())
}

fn pool_row(karp: &KarpenterInputs, pool: &NodePool) -> Row {
    let limits: Vec<String> = pool.limits.iter().map(limit_text).collect();
    let at = pool.at_limit();
    let state = if at.is_empty() {
        Cell::Pill(PillTone::Ok, "Room to grow".to_owned())
    } else {
        let names: Vec<&str> = at.iter().map(|l| l.resource.as_str()).collect();
        Cell::Pill(PillTone::Bad, format!("At its {} limit", names.join(", ")))
    };
    Row {
        key: pool.name.clone(),
        cells: vec![
            Cell::Name(pool.name.clone()),
            Cell::Text(claims_of(karp, pool).count().to_string()),
            Cell::Text(if limits.is_empty() {
                "no limits set".to_owned()
            } else {
                limits.join(", ")
            }),
            state,
        ],
    }
}

/// The rows the header filter lets through, per table.
struct Shown<'a> {
    pools: Vec<&'a NodePool>,
    pending: Vec<&'a PendingPod>,
    claims: Vec<&'a NodeClaim>,
}

/// The pools at a limit: never filtered (the mock's limit notice stays).
fn notices(ui: &mut Ui, ctx: &ContentCtx<'_>, karp: &KarpenterInputs) {
    let theme = ctx.theme;
    for pool in &karp.pools {
        let at = pool.at_limit();
        if at.is_empty() {
            continue;
        }
        let lines: Vec<String> = at
            .iter()
            .map(|l| {
                format!(
                    "{}, so Karpenter makes no more NodeClaims in it.",
                    limit_text(l)
                )
            })
            .collect();
        common::notice(
            ui,
            &theme,
            Tone::Bad,
            &format!("NodePool {} is at a limit", pool.name),
            &lines,
        );
        ui.add_space(8.0);
    }
}

/// The pending pods and the `NodeClaims` the filter lets through, each table with its "none
/// match" line, then the `NodePools` heading.
fn above(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    (karp, pending): (&KarpenterInputs, &[PendingPod]),
    shown: &Shown<'_>,
) {
    let theme = ctx.theme;
    let rows: Vec<Row> = shown
        .pending
        .iter()
        .map(|p| Row {
            key: format!("{}/{}", p.namespace, p.name),
            cells: vec![
                Cell::Name(p.name.clone()),
                Cell::Muted(p.namespace.clone()),
                Cell::Text(format!("{}: {}", p.scheduled_reason, p.scheduled_message)),
            ],
        })
        .collect();
    let columns = vec![
        common::column("Pod", Some(260.0), false),
        common::column("Namespace", Some(120.0), false),
        common::column("Scheduler says", None, false),
    ];
    filter::sub_table(
        ui,
        ctx,
        ("Pending pods", "pending pods"),
        ("karpenter-pending", &columns),
        (&rows, pending.len()),
    );
    claims_table(ui, ctx, karp, &shown.claims);
    common::heading(ui, &theme, "NodePools, limits against usage");
}

/// The `NodeClaims` (the mock's table under the pools; here over them, as the list fills the
/// space left): name, pool label, node and stage. A claim's actions stay in its pool's pane.
fn claims_table(ui: &mut Ui, ctx: &ContentCtx<'_>, karp: &KarpenterInputs, shown: &[&NodeClaim]) {
    let rows: Vec<Row> = shown
        .iter()
        .map(|c| {
            let (tone, label) = stage(c);
            Row {
                key: c.name.clone(),
                cells: vec![
                    Cell::Name(c.name.clone()),
                    Cell::Text(
                        c.nodepool_label
                            .clone()
                            .unwrap_or_else(|| "no label".to_owned()),
                    ),
                    Cell::Text(c.node_name.clone().unwrap_or_else(|| "none yet".to_owned())),
                    Cell::Pill(tone, label),
                ],
            }
        })
        .collect();
    let columns = vec![
        common::column("NodeClaim", Some(220.0), false),
        common::column("NodePool", Some(160.0), false),
        common::column("Node", None, false),
        common::column("State", Some(140.0), false),
    ];
    filter::sub_table(
        ui,
        ctx,
        ("NodeClaims", "NodeClaims"),
        ("karpenter-claims", &columns),
        (&rows, karp.claims.len()),
    );
}

fn stage(c: &NodeClaim) -> (PillTone, String) {
    match c.stage() {
        Known::Value(NodeClaimStage::Ready) => (PillTone::Ok, "Ready".to_owned()),
        Known::Value(NodeClaimStage::Launching) => (PillTone::Warn, "Launching".to_owned()),
        Known::Value(NodeClaimStage::Registering) => (PillTone::Warn, "Registering".to_owned()),
        Known::Value(NodeClaimStage::Initializing) => (PillTone::Warn, "Initializing".to_owned()),
        Known::Value(NodeClaimStage::NotReady) => (PillTone::Bad, "Not ready".to_owned()),
        Known::Unsupported { reason } => (PillTone::Idle, super::words::unsupported(&reason)),
    }
}

/// The mark that a protect or allow acts on: the node's while the claim has one, else the claim's.
fn mark<'a>(karp: &'a KarpenterInputs, c: &'a NodeClaim) -> (ProtectKind, &'a str, &'a Protection) {
    match &c.node_name {
        Some(node) => match karp.nodes.iter().find(|n| &n.node == node) {
            Some(n) => (ProtectKind::Node, node.as_str(), &n.protection),
            None => (ProtectKind::Node, node.as_str(), &c.protection),
        },
        None => (ProtectKind::NodeClaim, c.name.as_str(), &c.protection),
    }
}

fn pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (karp, pool): (&KarpenterInputs, &NodePool),
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let at = pool.at_limit();
    common::head(
        ui,
        ctx,
        (
            egui_phosphor::regular::STACK,
            "NodePool, cluster-scoped",
            &pool.name,
        ),
        |ui| {
            for l in &at {
                pill(
                    ui,
                    &p,
                    PillTone::Bad,
                    &format!("At its {} limit", l.resource),
                );
            }
        },
        |_| {},
    );
    if !at.is_empty() {
        common::section(ui, &theme, |ui| {
            common::notice(
                ui,
                &theme,
                Tone::Bad,
                "No more NodeClaims in this pool",
                &at.iter()
                    .map(|l| format!("{} used.", limit_text(l)))
                    .collect::<Vec<_>>(),
            );
        });
    }
    pool_facts(ui, ctx, pool);
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "NodeClaims");
        let mut any = false;
        for c in claims_of(karp, pool) {
            if any {
                ui.add_space(8.0);
            }
            any = true;
            claim(ui, ctx, (karp, c), feed, out);
        }
        if !any {
            common::muted(ui, &theme, "No NodeClaim carries this pool's label.");
        }
    });
    conditions(
        ui,
        ctx,
        "pool-conditions",
        pool.conditions
            .iter()
            .map(|c| (&c.kind, &c.status, &c.reason, &c.message)),
    );
    let what = (OperatorFamily::Karpenter.group(), "NodePool");
    more::custom(ui, ctx, feed, what, (None, &pool.name), more::CONDITIONS);
}

fn claim(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (karp, c): (&KarpenterInputs, &NodeClaim),
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let (what, name, protection) = mark(karp, c);
    ui.vertical(|ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(&c.name)
                    .font(crate::theme::semibold_font(13.0))
                    .color(p.ink),
            );
            let (t, l) = stage(c);
            pill(ui, &p, t, &l);
            match protection {
                Protection::Protected => {
                    pill(ui, &p, PillTone::Ok, "Protected from disruption");
                }
                Protection::NotProtected => {}
                Protection::Unsupported { reason } => {
                    pill(ui, &p, PillTone::Idle, &super::words::unsupported(reason));
                }
            }
        });
        let node = c
            .node_name
            .clone()
            .unwrap_or_else(|| "no node yet".to_owned());
        let kind = c
            .instance_type
            .clone()
            .unwrap_or_else(|| "instance type not reported".to_owned());
        common::muted(ui, &theme, &format!("Node {node}, {kind}"));
        let on = match protection {
            Protection::Protected => Some(false),
            Protection::NotProtected => Some(true),
            Protection::Unsupported { .. } => None,
        };
        let target = match what {
            ProtectKind::Node => "node",
            ProtectKind::NodeClaim => "NodeClaim",
            ProtectKind::Pod => "pod",
        };
        if let Some(on) = on {
            let label = if on {
                format!("Protect {target} from disruption")
            } else {
                format!("Allow disruption of {target}")
            };
            let action = a11::Action {
                kind: ChangeKind::KarpenterProtect,
                target: (None, target, name),
                button: (egui_phosphor::regular::SHIELD, &label),
                primary: false,
            };
            if a11::action(ui, ctx, feed, &action) {
                out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::Protect {
                    what,
                    name: name.to_owned(),
                    on,
                })));
            }
        }
    });
}

/// The pool's limits against usage, taints, disruption and expiry, as its spec reads.
fn pool_facts(ui: &mut Ui, ctx: &ContentCtx<'_>, pool: &NodePool) {
    let theme = ctx.theme;
    common::section(ui, &theme, |ui| {
        let none = |v: &Option<String>| v.clone().unwrap_or_else(|| "not set".to_owned());
        let mut facts: Vec<(&str, String)> = pool
            .limits
            .iter()
            .map(|l| (l.resource.as_str(), limit_text(l)))
            .collect();
        facts.push((
            "Taints",
            if pool.taints.is_empty() {
                "none".to_owned()
            } else {
                pool.taints.join(", ")
            },
        ));
        facts.push((
            "Disruption",
            format!(
                "{} after {}",
                none(&pool.consolidation_policy),
                none(&pool.consolidate_after)
            ),
        ));
        facts.push(("Expire after", none(&pool.expire_after)));
        if let Some(class) = &pool.node_class {
            facts.push(("Node class", format!("{} {}", class.kind, class.name)));
        }
        common::facts(ui, &theme, "pool", &facts);
    });
}
