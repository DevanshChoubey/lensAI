//! The side pane of Who has access: a binding (its role and subjects) or a role (its rules, and
//! for an aggregated `ClusterRole` the labelled `ClusterRoles` it takes them from).

use super::PaneKey;
use super::parts::rules_table;
use crate::screens::checks_ui::{LineTone, line};
use crate::shell::ContentCtx;
use crate::theme;
use egui::{RichText, ScrollArea, Ui};
use kubecortex_core::{RbacBinding, RbacObjects, RoleDef, aggregated_from, find_role, role_rules};

/// Draws the pane for `key` in a scroll area with the pane's margin; returns the pane to switch to when a link in it was clicked.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    objects: &RbacObjects,
    key: &PaneKey,
) -> Option<PaneKey> {
    let mut next = None;
    ScrollArea::vertical()
        .id_salt("perms-pane")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(16, 0))
                .show(ui, |ui| next = body(ui, ctx, objects, key));
        });
    next
}

/// The binding or role `key` names, or a line saying it is not in what was read.
fn body(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    objects: &RbacObjects,
    key: &PaneKey,
) -> Option<PaneKey> {
    let mut next = None;
    ui.spacing_mut().item_spacing.y = 8.0;
    match key {
        PaneKey::Binding(kind, ns, name) => {
            let found = objects
                .bindings
                .iter()
                .find(|b| b.kind == *kind && b.namespace == *ns && b.name == *name);
            match found {
                Some(b) => next = binding(ui, ctx, objects, b),
                None => gone(ui, ctx, kind.title(), name),
            }
        }
        PaneKey::Role(role, ns) => match find_role(objects, role, ns.as_deref()) {
            Some(def) => role_body(ui, ctx, objects, def),
            None => gone(ui, ctx, role.kind.title(), &role.name),
        },
    }
    next
}

fn gone(ui: &mut Ui, ctx: &ContentCtx<'_>, kind: &str, name: &str) {
    line(
        ui,
        &ctx.theme,
        LineTone::Info,
        egui_phosphor::regular::INFO,
        &format!(
            "{kind} {name} is not in what was read: it does not exist, or the list that holds it \
             could not be read."
        ),
    );
}

fn head(ui: &mut Ui, ctx: &ContentCtx<'_>, (kind, scope): (&str, &str), name: &str) {
    let p = ctx.theme.palette;
    ui.add_space(30.0);
    ui.label(
        RichText::new(format!("{kind}, {scope}"))
            .size(12.0)
            .color(p.ink_3),
    );
    ui.label(
        RichText::new(name)
            .font(theme::semibold_font(15.0))
            .color(p.ink),
    );
}

fn fact(ui: &mut Ui, ctx: &ContentCtx<'_>, name: &str, value: &str) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).color(p.ink_3));
        ui.label(RichText::new(value).color(p.ink));
    });
}

fn binding(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    objects: &RbacObjects,
    b: &RbacBinding,
) -> Option<PaneKey> {
    let scope = b.namespace.as_deref().unwrap_or("cluster-wide");
    head(ui, ctx, (b.kind.title(), scope), &b.name);
    fact(ui, ctx, "Kind", b.kind.title());
    fact(ui, ctx, "Namespace", scope);
    let mut next = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Role").color(ctx.theme.palette.ink_3));
        if ui
            .link(format!("{} {}", b.role.kind.title(), b.role.name))
            .clicked()
        {
            next = Some(PaneKey::Role(b.role.clone(), b.namespace.clone()));
        }
    });
    let subjects: Vec<String> = b
        .subjects
        .iter()
        .map(|s| format!("{} {}", s.kind.title(), s.label()))
        .collect();
    ui.label(RichText::new("Subjects").color(ctx.theme.palette.ink_3));
    for s in subjects {
        ui.label(RichText::new(s).monospace().color(ctx.theme.palette.ink));
    }
    if let Some(def) = find_role(objects, &b.role, b.namespace.as_deref()) {
        rules_of(ui, ctx, def);
    }
    next
}

fn role_body(ui: &mut Ui, ctx: &ContentCtx<'_>, objects: &RbacObjects, def: &RoleDef) {
    let p = ctx.theme.palette;
    let scope = def.namespace.as_deref().unwrap_or("cluster-scoped");
    head(ui, ctx, (def.kind.title(), scope), &def.name);
    if let Some(selectors) = &def.aggregation {
        let from = aggregated_from(def, objects);
        ui.label(
            RichText::new(format!("Aggregated from {} ClusterRoles", from.len()))
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
        let labelled: Vec<String> = selectors
            .iter()
            .flat_map(|s| s.labels.iter().map(|(k, v)| format!("{k}={v}")))
            .collect();
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "Its aggregationRule selects ClusterRoles labelled {}. The control plane \
                     copies their rules into this role's rules, which is what is enforced and \
                     what is shown below. Add or remove a labelled role and the rules here \
                     change.",
                    if labelled.is_empty() {
                        "by its selectors".to_owned()
                    } else {
                        labelled.join(", ")
                    }
                ))
                .color(p.ink_2),
            )
            .wrap(),
        );
        for f in from {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&f.name).font(theme::semibold_font(13.0)));
                ui.label(RichText::new(format!("labelled {}", f.labels.join(", "))).color(p.ink_3));
            });
        }
    }
    rules_of(ui, ctx, def);
}

fn rules_of(ui: &mut Ui, ctx: &ContentCtx<'_>, def: &RoleDef) {
    let p = ctx.theme.palette;
    let (rules, urls) = role_rules(def);
    ui.add_space(6.0);
    ui.label(
        RichText::new(format!("Rules of {} {}", def.kind.title(), def.name))
            .font(theme::semibold_font(13.0))
            .color(p.ink),
    );
    if rules.is_empty() && urls.is_empty() {
        ui.label(RichText::new("This role has no rules.").color(p.ink_2));
        return;
    }
    rules_table(ui, ctx, "perms-pane-rules", &rules, &urls, false);
}
