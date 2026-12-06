//! The list filter on the Wave 11 screens (Wave 17; `design/mock/NOTES.md`, "List filter on
//! Scaling, KEDA, Karpenter and Secret sync" and "List filter on VPA"): the shared header field
//! (`crate::shell::FilterSpec`), what each row is matched on, and the two "no match" states.
//!
//! A row is matched only on what it shows ([`crate::shell::matches_any`]): never a Secret key
//! name, a value, a parameter, a state word, or a scaler the row cannot show because its kind was
//! not readable (the engine leaves those out of `ScalingRow::scalers`). Attention lists, tool
//! panels and limit notices are not filtered. On a screen with more than one table each table
//! filters on its own and says "No ... match" in one line; the card shows only when every table
//! is empty. "N of M" counts the rows of every table (display only, rule C5).

use super::Sub;
use super::common::{self, Cell};
use super::words;
use crate::shell::{ContentCtx, FilterSpec, matches_any};
use egui::{RichText, Ui};
use kubecortex_core::esync::{EsRow, ProviderName, StoreRef, StoreRow};
use kubecortex_core::{
    AuthKind, AuthSource, NodeClaim, NodePool, PendingPod, ScaledObject, ScalingRow, TriggerAuth,
    VpaDetail,
};

/// What a screen's field says: the rows' noun ("Filter KEDA objects") and the placeholder.
pub(super) struct Field<'a> {
    pub(super) noun: &'a str,
    pub(super) hint: &'a str,
    /// Whether the namespace is matched (the list spans namespaces), for the spec.
    pub(super) by_namespace: bool,
}

/// Draws the header field for `shown` of `total` rows. `↓` or `Enter` in it steps to the first
/// row shown, as on the Wave 15 lists. An empty
/// list keeps its own state and has no field (Wave 15 rule).
pub(super) fn field(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    sub: &mut Sub,
    f: &Field<'_>,
    (shown, total): (usize, usize),
) {
    if total == 0 {
        return;
    }
    let spec = FilterSpec {
        noun: f.noun,
        shown,
        total,
        by_namespace: f.by_namespace,
        hint: Some(f.hint),
        to_rows: true,
    };
    if ctx.filter_field(ui, &spec) {
        sub.keys.step += 1;
    }
}

/// One table of a screen that matches nothing while another does (the mock's `w17None`).
pub(super) fn none_line(ui: &mut Ui, ctx: &ContentCtx<'_>, plural: &str) {
    let text = format!("No {plural} match \u{201c}{}\u{201d}.", ctx.filter().trim());
    ui.label(RichText::new(text).color(ctx.theme.palette.ink_3));
    ui.add_space(8.0);
}

/// The card when every table is empty, for a list the namespace scope does not narrow (the
/// scaling snapshot reads every namespace): it speaks of the cluster, never of a namespace.
pub(super) fn no_match_unscoped(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    nouns: (&str, &str),
    total: usize,
) {
    let theme = ctx.theme;
    let filter = ctx.filter().trim().to_owned();
    let miss = crate::screens::states::Miss {
        nouns,
        filter: &filter,
        total,
        scope: None,
    };
    if crate::screens::states::list_no_match(ui, &theme, &miss) {
        ctx.clear_filter();
    }
}

/// The name cell with the muted line the mock draws under it (`.sub`: kind and namespace).
pub(super) fn name_sub(name: &str, sub: String) -> Cell {
    Cell::NameSub(name.to_owned(), sub)
}

/// Draws a [`Cell::NameSub`]: the semibold name, then the muted words.
pub(super) fn draw_name_sub(ui: &mut Ui, theme: &crate::theme::Theme, name: &str, sub: &str) {
    let p = theme.palette;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let font = crate::theme::semibold_font(13.0);
        crate::screens::name_cell::name_cell(ui, name, font, p.ink);
        crate::screens::text_cell(ui, RichText::new(sub).size(12.0).color(p.ink_3));
    });
}

/// Scaling: the workload's name, kind and namespace, and each scaler on its row (the pill's
/// words and name). The engine lists only scalers whose kind it could read.
pub(super) fn scaling_row(r: &ScalingRow, filter: &str) -> bool {
    let w = &r.workload;
    let base = [w.name.as_str(), w.kind.kind_name(), w.namespace.as_str()];
    let scalers = r
        .scalers
        .iter()
        .flat_map(|s| [words::scaler(s.kind), s.name.as_str()]);
    matches_any(filter, base.into_iter().chain(scalers))
}

/// The target as its cell reads: "Deployment orders-worker".
pub(super) fn target(kind: &str, name: &str) -> String {
    format!("{kind} {name}")
}

/// KEDA `ScaledObjects`: name, namespace, target and trigger types.
pub(super) fn scaled_object(o: &ScaledObject, filter: &str) -> bool {
    let target = target(&o.target.kind, &o.target.name);
    let base = [o.name.as_str(), o.namespace.as_str(), target.as_str()];
    let triggers = o.triggers.iter().map(|t| t.kind.as_str());
    matches_any(filter, base.into_iter().chain(triggers))
}

/// Where a trigger authentication lives: its namespace, or "cluster-scoped".
pub(super) fn auth_place(a: &TriggerAuth) -> &str {
    match a.kind {
        AuthKind::TriggerAuthentication => a.namespace.as_deref().unwrap_or(""),
        AuthKind::ClusterTriggerAuthentication => "cluster-scoped",
    }
}

/// KEDA trigger authentications: name, namespace (or "cluster-scoped"), kind, and the names of
/// the Secrets it reads. Never a key name, a parameter, or another source.
pub(super) fn trigger_auth(a: &TriggerAuth, filter: &str) -> bool {
    let base = [a.name.as_str(), auth_place(a), a.kind.wire()];
    let secrets = a.sources.iter().filter_map(|s| match s {
        AuthSource::Secret { secret, .. } => Some(secret.as_str()),
        AuthSource::ConfigMap { .. }
        | AuthSource::Env { .. }
        | AuthSource::PodIdentity { .. }
        | AuthSource::Other { .. } => None,
    });
    matches_any(filter, base.into_iter().chain(secrets))
}

/// VPAs: name, namespace and target (owner approval 2026-12-01; never the update mode or the
/// recommendation).
pub(super) fn vpa(v: &VpaDetail, filter: &str) -> bool {
    let target = target(&v.target.kind, &v.target.name);
    matches_any(
        filter,
        [v.name.as_str(), v.namespace.as_str(), target.as_str()],
    )
}

/// Karpenter `NodePools`: the name.
pub(super) fn pool(p: &NodePool, filter: &str) -> bool {
    matches_any(filter, [p.name.as_str()])
}

/// Karpenter pending pods: name and namespace. The mock also matches the pod's `NodeClaim`, which
/// no field gives (`docs/interface-requests.md`); it is not drawn, so it is not matched.
pub(super) fn pending(p: &PendingPod, filter: &str) -> bool {
    matches_any(filter, [p.name.as_str(), p.namespace.as_str()])
}

/// Karpenter `NodeClaims`: name, `NodePool` (its label) and node.
pub(super) fn claim(c: &NodeClaim, filter: &str) -> bool {
    let fields = [
        Some(c.name.as_str()),
        c.nodepool_label.as_deref(),
        c.node_name.as_deref(),
    ];
    matches_any(filter, fields.into_iter().flatten())
}

/// The store an `ExternalSecret` names, when one is named.
fn store_name(s: &StoreRef) -> Option<&str> {
    match s {
        StoreRef::Store { name, .. } => Some(name),
        StoreRef::Unsupported { .. } => None,
    }
}

/// `ExternalSecrets`: name, namespace while the list spans namespaces, store and target Secret.
pub(super) fn external_secret(r: &EsRow, filter: &str, by_namespace: bool) -> bool {
    let fields = [
        Some(r.name.as_str()),
        by_namespace.then_some(r.namespace.as_str()),
        store_name(&r.store),
        Some(r.target.name.as_str()),
    ];
    matches_any(filter, fields.into_iter().flatten())
}

/// Where a store lives: its namespace, or "cluster-scoped".
pub(super) fn store_place(s: &StoreRow) -> &str {
    s.namespace.as_deref().unwrap_or("cluster-scoped")
}

/// The provider as the stores table shows it.
pub(super) fn provider(s: &StoreRow) -> Option<&str> {
    match &s.provider {
        ProviderName::Named(name) => Some(name),
        ProviderName::Unsupported { .. } => None,
    }
}

/// Stores: name, namespace while the list spans namespaces, kind and provider.
pub(super) fn store(s: &StoreRow, filter: &str, by_namespace: bool) -> bool {
    let fields = [
        Some(s.name.as_str()),
        by_namespace.then_some(store_place(s)),
        Some(s.kind.kind_name()),
        provider(s),
    ];
    matches_any(filter, fields.into_iter().flatten())
}

/// The heading of a table that filters on its own, then its table or its "none match" line.
/// Draws nothing when the table has no rows at all.
pub(super) fn sub_table(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (heading, plural): (&str, &str),
    (id, columns): (&'static str, &[crate::screens::table::Column]),
    (rows, total): (&[common::Row], usize),
) {
    if total == 0 {
        return;
    }
    common::heading(ui, &ctx.theme, heading);
    if rows.is_empty() {
        none_line(ui, ctx, plural);
    } else {
        common::table_fit(ui, ctx, (id, columns), rows, None);
        ui.add_space(12.0);
    }
}
