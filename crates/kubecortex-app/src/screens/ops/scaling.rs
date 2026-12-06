//! Scaling home (`SCREENS.scaling` and `sclPanel` in `design/mock/index.html`): one panel per
//! tool, what needs attention, and the workloads with their scalers, all from
//! `kubecortex_core::scaling_home` of the scaling snapshot (rule C5). A workload opens in the side pane
//! ([`super::scaling_pane`]) with its chain and replica history. The header filter (Wave 17)
//! narrows the workloads only; the tool panels and Needs attention keep the whole list.

use super::common::{self, Cell, ListPane, Row};
use super::filter::{self, Field};
use super::{OpsFeed, Out, Sub, words};
use crate::screens::pill::PillTone;
use crate::shell::ContentCtx;
use egui::Ui;
use kubecortex_core::{AttentionLevel, ScalingHome, ScalingRow, ToolRead, ToolStatus};

/// Draws the screen.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    common::muted(
        ui,
        &ctx.theme,
        "HPAs, KEDA, VPA and Karpenter, found from the kinds this context served when it opened.",
    );
    ui.add_space(6.0);
    let Some(inputs) = common::scaling_inputs(ui, ctx, feed, ("scaling", &columns())) else {
        return;
    };
    let Some(home) = feed.scaling_home else {
        return;
    };
    let filter = ctx.filter().to_owned();
    let shown: Vec<&ScalingRow> = home
        .rows
        .iter()
        .filter(|r| filter::scaling_row(r, &filter))
        .collect();
    let field = Field {
        noun: "workloads",
        hint: "Filter by workload, namespace or scaler",
        // The scaling read takes no namespace scope: the list always spans namespaces.
        by_namespace: true,
    };
    filter::field(ui, ctx, sub, &field, (shown.len(), home.rows.len()));
    let all: Vec<Row> = home.rows.iter().map(row).collect();
    let rows: Vec<Row> = shown.iter().map(|r| row(r)).collect();
    let list = ListPane {
        id: "scaling-workloads",
        columns: columns(),
        rows: &rows,
        labels: ("Workload", "Close details"),
    };
    common::filtered_list_with_pane(
        ui,
        ctx,
        sub,
        (&list, &all),
        |ui, ctx| {
            above(ui, ctx, home);
            if rows.is_empty() && !all.is_empty() {
                filter::no_match_unscoped(ui, ctx, ("workload", "workloads"), all.len());
            }
        },
        |ui, ctx, key, expanded, _tab| {
            let Some(found) = home.rows.iter().find(|r| key_of(r) == key) else {
                return;
            };
            super::scaling_pane::show(ui, ctx, (inputs, found), feed, expanded, out);
        },
    );
    common::muted(
        ui,
        &ctx.theme,
        "Current is the workload's replica count; desired, minimum and maximum come from its HPA \
         (or the ScaledObject's spec when HPAs cannot be read). A scaler is linked by its target \
         reference, never by a name.",
    );
}

/// The list key of a workload row.
/// The workloads list's columns.
fn columns() -> Vec<crate::screens::table::Column> {
    vec![
        common::column("Workload", None, false),
        common::column("Scalers", Some(190.0), false),
        common::column("Current", Some(70.0), false),
        common::column("Desired", Some(70.0), false),
        common::column("Min", Some(50.0), true),
        common::column("Max", Some(50.0), true),
        common::column("State", Some(170.0), false),
    ]
}

pub(super) fn key_of(r: &ScalingRow) -> String {
    format!(
        "{}/{}/{}",
        r.workload.kind.kind_name(),
        r.workload.namespace,
        r.workload.name
    )
}

/// A count the engine may not know.
pub(super) fn count(n: Option<u32>) -> String {
    n.map_or_else(|| "unknown".to_owned(), |n| n.to_string())
}

fn row(r: &ScalingRow) -> Row {
    let (tone, label) = words::row_status(&r.status);
    let scalers = if r.scalers.is_empty() {
        Cell::Muted("none".to_owned())
    } else {
        Cell::Pills(
            r.scalers
                .iter()
                .map(|s| {
                    (
                        PillTone::Idle,
                        format!("{} {}", words::scaler(s.kind), s.name),
                    )
                })
                .collect(),
        )
    };
    Row {
        key: key_of(r),
        cells: vec![
            filter::name_sub(
                &r.workload.name,
                format!("{}, {}", r.workload.kind.kind_name(), r.workload.namespace),
            ),
            scalers,
            Cell::Text(r.current.to_string()),
            Cell::Text(count(r.desired)),
            Cell::Text(count(r.min)),
            Cell::Text(count(r.max)),
            Cell::Pill(tone, label),
        ],
    }
}

fn above(ui: &mut Ui, ctx: &ContentCtx<'_>, home: &ScalingHome) {
    let theme = ctx.theme;
    let across = if ui.available_width() < 600.0 { 2 } else { 4 };
    for tools in home.tools.chunks(across) {
        ui.columns(across, |cols| {
            for (col, status) in cols.iter_mut().zip(tools) {
                tool_panel(col, ctx, status);
            }
        });
    }
    ui.add_space(14.0);
    common::panel(ui, &theme, ("", "Needs attention"), None, |ui| {
        if home.attention.is_empty() {
            common::muted(ui, &theme, "Nothing the scalers report needs attention.");
            return;
        }
        let rows: Vec<Row> = home
            .attention
            .iter()
            .map(|a| {
                let (tone, word) = match a.level {
                    AttentionLevel::Bad => (PillTone::Bad, "Blocked"),
                    AttentionLevel::Warn => (PillTone::Warn, "Check"),
                };
                Row {
                    key: a.subject.clone(),
                    cells: vec![
                        Cell::Pill(tone, word.to_owned()),
                        Cell::Name(a.subject.clone()),
                        Cell::Text(a.detail.clone()),
                    ],
                }
            })
            .collect();
        let columns = vec![
            common::column("State", Some(104.0), false),
            common::column("Object", Some(260.0), false),
            common::column("Why", None, false),
        ];
        common::table_fit(ui, ctx, ("scaling-attention", &columns), &rows, None);
    });
    ui.add_space(14.0);
    common::heading(ui, &theme, "Workloads and their scalers");
}

/// One `sclPanel`: the tool, whether it is here, and the engine's count lines.
fn tool_panel(ui: &mut Ui, ctx: &ContentCtx<'_>, status: &ToolStatus) {
    let theme = ctx.theme;
    let name = words::tool(status.tool);
    let chip = match &status.read {
        ToolRead::Read(_) => (PillTone::Ok, "Found"),
        ToolRead::NotInstalled { .. } => (PillTone::Idle, "Not installed"),
        ToolRead::NotReadable { .. } => (PillTone::Warn, "Cannot list"),
        ToolRead::UnsupportedVersion { .. } => (PillTone::Warn, "Unsupported version"),
    };
    common::panel(ui, &theme, ("", name), Some(chip), |ui| {
        match &status.read {
            ToolRead::Read(lines) => {
                if lines.is_empty() {
                    common::muted(ui, &theme, "Found, with nothing to report.");
                }
                for line in lines {
                    common::line(ui, &theme, &format!("{} {}", line.count, line.label));
                }
            }
            ToolRead::NotInstalled { crd } => {
                common::muted(ui, &theme, &format!("{crd} is not served here."));
            }
            ToolRead::NotReadable { reason } => common::muted(ui, &theme, reason),
            ToolRead::UnsupportedVersion { served, known } => common::muted(
                ui,
                &theme,
                &format!(
                    "Served as {}; KubeCortex AI reads {}.",
                    served.join(", "),
                    known.join(", ")
                ),
            ),
        }
    });
}
