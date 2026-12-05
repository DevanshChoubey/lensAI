//! The KEDA and VPA lists (`SCREENS.keda`, `SCREENS.vpa` and their `PANE_DETAIL` entries in
//! `design/mock/index.html`), each from the scaling snapshot's read of that tool. A tool that is
//! not installed, cannot be listed or is served at an unknown version is drawn as that state by
//! [`common::tool_read`], never as an empty list. Karpenter is in [`super::karpenter`].
//!
//! Left out (listed in the report): the trigger authentications table sits over the
//! `ScaledObjects` list rather than under it (the list fills the space left), the VPA range bars
//! (the ranges are text), polling, cooldown and last active time (the engine does not read
//! them), and VPA Edit.
//!
//! The header filter (Wave 17) narrows both KEDA tables, each on its own, and the VPA list; what
//! each row is matched on is in [`super::filter`].

use super::a11;
use super::common::{self, Cell, ListPane, Row, Tone};
use super::filter::{self, Field};
use super::{OpsAsk, OpsFeed, OpsRequest, Out, Sub, more, words};
use crate::screens::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use egui::Ui;
use kubecortex_api::ChangeKind;
use kubecortex_core::{
    AuthSource, CondState, FluxKind, KedaInputs, KedaPause, Known, ManagedBy, OperatorFamily,
    ScaledObject, TriggerAuth, VpaDetail, VpaRange,
};

/// The `ScaledObjects` list's columns.
fn keda_columns() -> Vec<crate::screens::table::Column> {
    vec![
        common::column("ScaledObject", None, false),
        common::column("Target", Some(220.0), true),
        common::column("Triggers", Some(200.0), false),
        common::column("Replicas", Some(90.0), true),
        common::column("State", Some(170.0), false),
    ]
}

/// The VPA list's columns.
fn vpa_columns() -> Vec<crate::screens::table::Column> {
    vec![
        common::column("VPA", None, false),
        common::column("Target", Some(220.0), true),
        common::column("Update mode", Some(130.0), false),
        common::column("Recommendation", Some(200.0), false),
    ]
}

/// KEDA: the trigger authentications, then the `ScaledObjects` with a pane each.
pub(super) fn keda(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let Some(inputs) = common::scaling_inputs(ui, ctx, feed, ("KEDA scalers", &keda_columns()))
    else {
        return;
    };
    let Some(keda) = common::tool_read(ui, &ctx.theme, &inputs.keda, "KEDA", out) else {
        return;
    };
    let filter = ctx.filter().to_owned();
    let objects: Vec<&ScaledObject> = keda
        .scaled_objects
        .iter()
        .filter(|o| filter::scaled_object(o, &filter))
        .collect();
    let shown_auths: Vec<&TriggerAuth> = keda
        .auths
        .iter()
        .filter(|a| filter::trigger_auth(a, &filter))
        .collect();
    let total = keda.scaled_objects.len() + keda.auths.len();
    let field = Field {
        noun: "KEDA objects",
        hint: "Filter by name, namespace, target or trigger",
        // The scaling read takes no namespace scope: the lists always span namespaces.
        by_namespace: true,
    };
    let shown = objects.len() + shown_auths.len();
    filter::field(ui, ctx, sub, &field, (shown, total));
    let all: Vec<Row> = keda.scaled_objects.iter().map(object_row).collect();
    let rows: Vec<Row> = objects.iter().map(|o| object_row(o)).collect();
    let list = ListPane {
        id: "keda-objects",
        columns: keda_columns(),
        rows: &rows,
        labels: ("ScaledObject", "Close details"),
    };
    let mut asks = Vec::new();
    common::filtered_list_with_pane(
        ui,
        ctx,
        sub,
        (&list, &all),
        |ui, ctx| {
            if total > 0 && shown == 0 {
                let nouns = (
                    "ScaledObject or trigger authentication",
                    "ScaledObjects or trigger authentications",
                );
                filter::no_match_unscoped(ui, ctx, nouns, total);
                return;
            }
            auths(ui, ctx, keda, &shown_auths);
            if rows.is_empty() && !all.is_empty() {
                filter::none_line(ui, ctx, "ScaledObjects");
            }
        },
        |ui, ctx, key, _expanded, _tab| {
            if let Some(o) = keda.scaled_objects.iter().find(|o| object_key(o) == key) {
                object_pane(ui, ctx, o, feed, &mut asks);
            }
        },
    );
    out.extend(asks);
}

fn object_key(o: &ScaledObject) -> String {
    format!("{}/{}", o.namespace, o.name)
}

fn object_row(o: &ScaledObject) -> Row {
    let (tone, label) = words::keda_pause(&o.pause);
    let triggers: Vec<&str> = o.triggers.iter().map(|t| t.kind.as_str()).collect();
    Row {
        key: object_key(o),
        cells: vec![
            filter::name_sub(&o.name, o.namespace.clone()),
            Cell::Text(filter::target(&o.target.kind, &o.target.name)),
            Cell::Text(triggers.join(", ")),
            Cell::Text(format!(
                "{} to {}",
                super::scaling::count(o.min_replicas),
                super::scaling::count(o.max_replicas)
            )),
            Cell::Pill(tone, label),
        ],
    }
}

/// The trigger authentications the filter lets through (`shown`), or the line that none does,
/// then the `ScaledObjects` heading.
fn auths(ui: &mut Ui, ctx: &mut ContentCtx<'_>, keda: &KedaInputs, shown: &[&TriggerAuth]) {
    let theme = ctx.theme;
    if !keda.auths.is_empty() && shown.is_empty() {
        common::heading(ui, &theme, "Trigger authentications");
        filter::none_line(ui, ctx, "trigger authentications");
    } else if !keda.auths.is_empty() {
        let rows: Vec<Row> = shown.iter().map(|a| auth_row(keda, a)).collect();
        let columns = vec![
            common::column("Trigger authentication", Some(220.0), false),
            common::column("Kind", Some(200.0), false),
            common::column("Secrets it reads (names and keys only)", None, false),
        ];
        common::heading(ui, &theme, "Trigger authentications");
        common::table_fit(ui, ctx, ("keda-auths", &columns), &rows, None);
        common::muted(
            ui,
            &theme,
            "Secret values are never read: names and keys come from each authentication's spec.",
        );
        ui.add_space(12.0);
    }
    common::heading(ui, &theme, "ScaledObjects");
}

fn auth_row(keda: &KedaInputs, a: &TriggerAuth) -> Row {
    let reads: Vec<String> = a.sources.iter().map(source).collect();
    let used = keda.used_by(a).len();
    Row {
        key: format!("{}/{}", a.namespace.as_deref().unwrap_or(""), a.name),
        cells: vec![
            filter::name_sub(&a.name, filter::auth_place(a).to_owned()),
            Cell::Text(a.kind.wire().to_owned()),
            Cell::Text(format!("{}; used by {used} triggers", reads.join("; "))),
        ],
    }
}

fn source(s: &AuthSource) -> String {
    match s {
        AuthSource::Secret {
            parameter,
            secret,
            key,
        } => format!("{parameter}: Secret {secret} key {key}"),
        AuthSource::ConfigMap {
            parameter,
            name,
            key,
        } => format!("{parameter}: ConfigMap {name} key {key}"),
        AuthSource::Env {
            parameter,
            env_name,
        } => format!("{parameter}: env {env_name}"),
        AuthSource::PodIdentity { provider } => format!("pod identity ({provider})"),
        AuthSource::Other { field } => format!("{field} (not read)"),
    }
}

fn object_pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    o: &ScaledObject,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    let crumb = format!("ScaledObject in {}", o.namespace);
    let icon = egui_phosphor::regular::PULSE;
    common::head(
        ui,
        ctx,
        (icon, &crumb, &o.name),
        |ui| {
            let (t, l) = words::keda_pause(&o.pause);
            pill(ui, &p, t, &l);
            for c in o
                .conditions
                .iter()
                .filter(|c| c.kind == "Ready" || c.kind == "Active")
            {
                let (t, l) = condition(&c.kind, &c.status);
                pill(ui, &p, t, &l);
            }
            if let Some(m) = managed(&o.managed_by) {
                pill(ui, &p, PillTone::Idle, &format!("Managed by {m}"));
            }
        },
        |ui| match &o.pause {
            KedaPause::Running | KedaPause::Paused | KedaPause::PausedAtReplicas { .. } => {
                let pause = !o.pause.is_paused();
                let label = if pause { "Pause" } else { "Resume" };
                let icon = if pause {
                    egui_phosphor::regular::PAUSE
                } else {
                    egui_phosphor::regular::PLAY
                };
                let action = a11::Action {
                    kind: ChangeKind::ScaledObjectPause,
                    target: (Some(&o.namespace), "ScaledObject", &o.name),
                    button: (icon, label),
                    primary: false,
                };
                if a11::action(ui, ctx, feed, &action) {
                    out.push(Out::Ops(OpsRequest::Confirm(OpsAsk::KedaPause {
                        namespace: o.namespace.clone(),
                        name: o.name.clone(),
                        pause,
                    })));
                }
            }
            KedaPause::Unsupported { reason } => common::muted(
                ui,
                &theme,
                &format!("Pause and resume are not offered: {reason}."),
            ),
        },
    );
    object_facts(ui, ctx, o);
    triggers(ui, ctx, o);
    let what = (OperatorFamily::Keda.group(), "ScaledObject");
    let named = (Some(o.namespace.as_str()), o.name.as_str());
    more::custom(ui, ctx, feed, what, named, more::CONDITIONS);
}

/// Who manages it, its target, replica bounds and HPA.
fn object_facts(ui: &mut Ui, ctx: &ContentCtx<'_>, o: &ScaledObject) {
    let theme = ctx.theme;
    if let Some(m) = managed(&o.managed_by) {
        common::section(ui, &theme, |ui| {
            common::notice(
                ui,
                &theme,
                Tone::Info,
                &format!("Managed by {m}"),
                &[
                    "A change made here is not written to the source; its controller may put the \
                 declared value back."
                        .to_owned(),
                ],
            );
        });
    }
    common::section(ui, &theme, |ui| {
        common::facts(
            ui,
            &theme,
            "keda",
            &[
                (
                    "Target",
                    format!("{} {} (spec.scaleTargetRef)", o.target.kind, o.target.name),
                ),
                (
                    "Min / max",
                    format!(
                        "{} / {}",
                        super::scaling::count(o.min_replicas),
                        super::scaling::count(o.max_replicas)
                    ),
                ),
                (
                    "HPA",
                    o.hpa_name.clone().map_or_else(
                        || "not reported (status.hpaName)".to_owned(),
                        |h| format!("{h} (status.hpaName)"),
                    ),
                ),
            ],
        );
    });
}

/// Its triggers, metric health and conditions.
fn triggers(ui: &mut Ui, ctx: &ContentCtx<'_>, o: &ScaledObject) {
    let theme = ctx.theme;
    let rows: Vec<Row> = o
        .triggers
        .iter()
        .enumerate()
        .map(|(i, t)| Row {
            key: format!("trigger-{i}"),
            cells: vec![
                Cell::Pill(PillTone::Idle, t.kind.clone()),
                Cell::Text(t.name.clone().unwrap_or_else(|| "unnamed".to_owned())),
                Cell::Muted(t.metadata_keys.join(", ")),
                Cell::Text(
                    t.auth
                        .as_ref()
                        .map_or_else(|| "none".to_owned(), |a| a.name.clone()),
                ),
            ],
        })
        .collect();
    let columns = vec![
        common::column("Type", Some(110.0), false),
        common::column("Name", Some(120.0), false),
        common::column("Metadata keys", None, false),
        common::column("Authentication", Some(140.0), false),
    ];
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "Triggers");
        common::table_fit(ui, ctx, ("keda-triggers", &columns), &rows, None);
    });
    if !o.health.is_empty() {
        let lines: Vec<String> = o
            .health
            .iter()
            .map(|h| {
                let failures = h.failures.map_or_else(
                    || "failures not reported".to_owned(),
                    |n| format!("{n} failures"),
                );
                format!(
                    "{}: {}, {failures}",
                    h.metric_name,
                    words::known(&h.status, |s| s.wire())
                )
            })
            .collect();
        common::section(ui, &theme, |ui| {
            common::notice(
                ui,
                &theme,
                Tone::Info,
                "Metric health (status.health)",
                &lines,
            );
        });
    }
    conditions(
        ui,
        ctx,
        "keda-conditions",
        o.conditions
            .iter()
            .map(|c| (&c.kind, &c.status, &c.reason, &c.message)),
    );
}

/// A condition's pill: the type with its status.
fn condition(kind: &str, status: &Known<CondState>) -> (PillTone, String) {
    match status {
        Known::Value(CondState::True) => (PillTone::Ok, kind.to_owned()),
        Known::Value(CondState::False) => (PillTone::Idle, format!("Not {}", kind.to_lowercase())),
        Known::Value(CondState::Unknown) => (PillTone::Warn, format!("{kind} unknown")),
        Known::Unsupported { reason } => (PillTone::Idle, words::unsupported(reason)),
    }
}

/// Who manages an object, in words, or `None`.
pub(super) fn managed(m: &ManagedBy) -> Option<String> {
    match m {
        ManagedBy::ArgoCd { app } => Some(format!("Argo CD: {app}")),
        ManagedBy::Flux { kind, name } => Some(format!(
            "Flux: {} {name}",
            match kind {
                FluxKind::Kustomization => "Kustomization",
                FluxKind::HelmRelease => "HelmRelease",
            }
        )),
        ManagedBy::Helm { release } => Some(format!("Helm: {release}")),
        ManagedBy::None => None,
    }
}

/// The conditions table of a pane.
pub(super) fn conditions<'a>(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    id: &'static str,
    items: impl Iterator<Item = (&'a String, &'a Known<CondState>, &'a String, &'a String)>,
) {
    let rows: Vec<Row> = items
        .enumerate()
        .map(|(i, (kind, status, reason, message))| {
            let (tone, _) = condition(kind, status);
            Row {
                key: format!("{id}-{i}"),
                cells: vec![
                    Cell::Name(kind.clone()),
                    Cell::Pill(tone, words::known(status, |s| s.wire())),
                    Cell::Text(reason.clone()),
                    Cell::Muted(message.clone()),
                ],
            }
        })
        .collect();
    if rows.is_empty() {
        return;
    }
    let columns = vec![
        common::column("Type", Some(110.0), false),
        common::column("Status", Some(90.0), false),
        common::column("Reason", Some(140.0), false),
        common::column("Message", None, false),
    ];
    common::section(ui, &ctx.theme, |ui| {
        common::heading(ui, &ctx.theme, "Conditions");
        common::table_fit(ui, ctx, (id, &columns), &rows, None);
    });
}

/// VPA: the recommendations as reported; nothing is applied from here.
pub(super) fn vpa(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    feed: &OpsFeed<'_>,
    out: &mut Vec<Out>,
) {
    let Some(inputs) =
        common::scaling_inputs(ui, ctx, feed, ("vertical recommendations", &vpa_columns()))
    else {
        return;
    };
    let Some(vpas) = common::tool_read(ui, &ctx.theme, &inputs.vpas, "VPA", out) else {
        return;
    };
    let filter = ctx.filter().to_owned();
    let shown: Vec<&VpaDetail> = vpas.iter().filter(|v| filter::vpa(v, &filter)).collect();
    let field = Field {
        noun: "VPAs",
        hint: "Filter by name, namespace or target",
        // The scaling read takes no namespace scope: the list always spans namespaces.
        by_namespace: true,
    };
    filter::field(ui, ctx, sub, &field, (shown.len(), vpas.len()));
    let all: Vec<Row> = vpas.iter().map(vpa_row).collect();
    let rows: Vec<Row> = shown.iter().map(|v| vpa_row(v)).collect();
    let list = ListPane {
        id: "vpa-list",
        columns: vpa_columns(),
        rows: &rows,
        labels: ("VerticalPodAutoscaler", "Close details"),
    };
    common::filtered_list_with_pane(
        ui,
        ctx,
        sub,
        (&list, &all),
        |ui, ctx| {
            if rows.is_empty() && !all.is_empty() {
                filter::no_match_unscoped(ui, ctx, ("VPA", "VPAs"), all.len());
            }
        },
        |ui, ctx, key, _expanded, _tab| {
            if let Some(v) = vpas.iter().find(|v| vpa_key(v) == key) {
                vpa_pane(ui, ctx, v, feed);
            }
        },
    );
    common::muted(
        ui,
        &ctx.theme,
        "Recommendations come from each VPA's status, written by the VPA recommender. KubeCortex AI \
         shows them as reported and does not apply them.",
    );
}

fn vpa_key(v: &VpaDetail) -> String {
    format!("{}/{}", v.namespace, v.name)
}

fn mode(v: &VpaDetail) -> String {
    v.update_mode
        .as_ref()
        .map_or_else(|| "not set".to_owned(), |m| words::known(m, |m| m.wire()))
}

fn vpa_row(v: &VpaDetail) -> Row {
    let with = v
        .containers
        .iter()
        .filter(|c| c.cpu.is_some() || c.memory.is_some())
        .count();
    let rec = if with == 0 {
        Cell::Pill(PillTone::Idle, "No recommendation".to_owned())
    } else {
        Cell::Pill(
            PillTone::Ok,
            format!("{with} of {} containers", v.containers.len()),
        )
    };
    Row {
        key: vpa_key(v),
        cells: vec![
            filter::name_sub(&v.name, v.namespace.clone()),
            Cell::Text(filter::target(&v.target.kind, &v.target.name)),
            Cell::Pill(PillTone::Idle, mode(v)),
            rec,
        ],
    }
}

fn range(r: Option<&VpaRange>) -> [String; 3] {
    let show = |a: Option<kubecortex_core::Amount>| {
        a.map_or_else(
            || "not reported".to_owned(),
            kubecortex_core::Amount::display,
        )
    };
    match r {
        Some(r) => [show(r.lower), show(r.target), show(r.upper)],
        None => ["none".to_owned(), "none".to_owned(), "none".to_owned()],
    }
}

fn vpa_pane(ui: &mut Ui, ctx: &ContentCtx<'_>, v: &VpaDetail, feed: &OpsFeed<'_>) {
    let theme = ctx.theme;
    let p = theme.palette;
    let crumb = format!("VerticalPodAutoscaler in {}", v.namespace);
    common::head(
        ui,
        ctx,
        (egui_phosphor::regular::ARROWS_VERTICAL, &crumb, &v.name),
        |ui| {
            pill(ui, &p, PillTone::Idle, &format!("Update mode {}", mode(v)));
        },
        |_| {},
    );
    common::section(ui, &theme, |ui| {
        common::facts(
            ui,
            &theme,
            "vpa",
            &[
                (
                    "Target",
                    format!("{} {} (spec.targetRef)", v.target.kind, v.target.name),
                ),
                ("Update mode", mode(v)),
            ],
        );
    });
    let rows: Vec<Row> = v
        .containers
        .iter()
        .flat_map(|c| {
            [("cpu", c.cpu.as_ref()), ("memory", c.memory.as_ref())].map(|(res, r)| {
                let [lower, target, upper] = range(r);
                Row {
                    key: format!("{}/{res}", c.name),
                    cells: vec![
                        Cell::Name(c.name.clone()),
                        Cell::Text(res.to_owned()),
                        Cell::Text(lower),
                        Cell::Text(target),
                        Cell::Text(upper),
                    ],
                }
            })
        })
        .collect();
    let columns = vec![
        common::column("Container", None, false),
        common::column("Resource", Some(80.0), false),
        common::column("Lower", Some(90.0), false),
        common::column("Target", Some(90.0), false),
        common::column("Upper", Some(90.0), false),
    ];
    common::section(ui, &theme, |ui| {
        common::heading(ui, &theme, "Recommendation per container");
        common::table_fit(ui, ctx, ("vpa-containers", &columns), &rows, None);
    });
    conditions(
        ui,
        ctx,
        "vpa-conditions",
        v.conditions
            .iter()
            .map(|c| (&c.kind, &c.status, &c.reason, &c.message)),
    );
    let what = (OperatorFamily::Vpa.group(), "VerticalPodAutoscaler");
    let named = (Some(v.namespace.as_str()), v.name.as_str());
    more::custom(ui, ctx, feed, what, named, more::CONDITIONS);
}
