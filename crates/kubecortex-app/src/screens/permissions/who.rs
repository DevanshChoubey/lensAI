//! Who has access: pick a subject, see its bindings, the rules merged per resource and scope with
//! the bindings that give each, and the broad-access flags.

use super::parts::{flags_panel, line_with_details, rules_table};
use super::{Mode, PaneKey, State, with_pane};
use crate::screens::Feeds;
use crate::screens::checks_ui::{LineTone, line, panel};
use crate::screens::pill::PillTone;
use crate::shell::ContentCtx;
use crate::theme::{self, Palette};
use egui::{Grid, RichText, Ui};
use kubecortex_api::AccessView;
use kubecortex_core::{
    BindingKind, ContextId, QueryErrorKind, QueryResult, RbacBinding, RbacObjects, ResultScope,
    Snapshot, Subject, SubjectKind, UnresolvedWhy,
};

/// The rule to add so the account can read RBAC objects, shown under Details.
const GRANT: &str = "- apiGroups: [\"rbac.authorization.k8s.io\"]\n  resources: [\"rolebindings\", \
    \"clusterrolebindings\", \"roles\", \"clusterroles\"]\n  verbs: [\"get\", \"list\", \"watch\"]";

pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    context: &ContextId,
) {
    let p = ctx.theme.palette;
    state
        .objects
        .ensure(|| feeds.api.permission_objects(context));
    let answer = state.objects.answer.take();
    match &answer {
        None if state.objects.lost => line(
            ui,
            &ctx.theme,
            LineTone::Warn,
            egui_phosphor::regular::WARNING,
            "The read stopped before it answered. F5 reads again.",
        ),
        None => {
            ui.label(RichText::new("Reading bindings and roles\u{2026}").color(p.ink_2));
        }
        Some(QueryResult::Error(e)) if e.kind == QueryErrorKind::Forbidden => {
            forbidden(ui, ctx, state);
        }
        Some(QueryResult::Error(e)) => line(
            ui,
            &ctx.theme,
            LineTone::Warn,
            egui_phosphor::regular::WARNING,
            &format!(
                "Bindings could not be read: {}. F5 reads again.",
                kubecortex_core::sanitize_log_text(e.message.clone())
            ),
        ),
        Some(QueryResult::Unsupported { reason }) => line(
            ui,
            &ctx.theme,
            LineTone::Warn,
            egui_phosphor::regular::WARNING,
            &format!(
                "Who has access is not available here: {}.",
                kubecortex_core::sanitize_log_text(reason.clone())
            ),
        ),
        Some(QueryResult::Value(snapshot)) => body(ui, ctx, state, feeds, snapshot),
    }
    state.objects.answer = answer;
}

/// Bindings: no access. One compact line; Details has the rule that would grant it.
fn forbidden(ui: &mut Ui, ctx: &ContentCtx<'_>, state: &mut State) {
    let p = ctx.theme.palette;
    line_with_details(
        ui,
        &ctx.theme,
        (LineTone::Warn, egui_phosphor::regular::LOCK_SIMPLE),
        "Bindings: no access, so who has access cannot be shown. This is not \"nobody\".",
        (&mut state.details, |ui: &mut Ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Your account may not list rolebindings or clusterrolebindings (the API \
                         server answered 403). A cluster admin can grant read of both with a \
                         ClusterRole:",
                    )
                    .color(p.ink_2),
                )
                .wrap(),
            );
            ui.label(RichText::new(GRANT).monospace().size(12.0).color(p.ink));
        }),
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.link("My permissions").clicked() {
            state.mode = Mode::Me;
        }
        ui.label(
            RichText::new("still works: it asks the API server about your own account only.")
                .color(p.ink_2),
        );
    });
}

fn subject_words(s: &Subject) -> String {
    format!("{} {}", s.kind.title(), s.label())
}

fn picker_note(kind: SubjectKind) -> &'static str {
    match kind {
        SubjectKind::User => {
            "A user's groups come from the identity provider, which the cluster does not ask; \
             they are not added here."
        }
        SubjectKind::Group => "Members of a group are not known to the cluster either.",
        SubjectKind::ServiceAccount => {
            "A ServiceAccount's groups (system:serviceaccounts, its namespace's group) are added \
             by the API server and are not shown as subjects."
        }
    }
}

fn body(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    snapshot: &Snapshot<RbacObjects>,
) {
    let objects = &snapshot.value;
    let subjects = objects.subjects();
    let chosen = state
        .subject
        .clone()
        .filter(|s| subjects.contains(s))
        .or_else(|| subjects.first().cloned());
    let Some(subject) = chosen else {
        line(
            ui,
            &ctx.theme,
            LineTone::Info,
            egui_phosphor::regular::INFO,
            "No binding names a subject and no ServiceAccount was listed, so there is nobody to \
             ask about.",
        );
        return;
    };
    state.subject = Some(subject.clone());
    let view = feeds.api.access_of(objects, &subject);
    let read_at = match snapshot.freshness {
        kubecortex_core::Freshness::Snapshot { at } => Some(at),
        kubecortex_core::Freshness::Live | kubecortex_core::Freshness::Stale { .. } => None,
    };
    with_pane(
        ui,
        ctx,
        state,
        |ui, state| {
            main(
                ui,
                ctx,
                state,
                (&subjects, &subject),
                (objects, &snapshot.scope, read_at),
                &view,
            );
        },
        |ui, key| super::pane::show(ui, ctx, objects, key),
    );
}

fn main(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    (subjects, subject): (&[Subject], &Subject),
    (objects, scope, read_at): (&RbacObjects, &ResultScope, Option<std::time::SystemTime>),
    view: &AccessView,
) {
    let (theme, p) = (ctx.theme, ctx.theme.palette);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Subject").color(p.ink_2));
                egui::ComboBox::from_id_salt("perms-subject")
                    .selected_text(subject_words(subject))
                    .width(320.0)
                    .show_ui(ui, |ui| {
                        for s in subjects {
                            if ui
                                .selectable_label(s == subject, subject_words(s))
                                .clicked()
                            {
                                state.subject = Some(s.clone());
                                state.pane.close();
                            }
                        }
                    });
                ui.label(RichText::new(picker_note(subject.kind)).color(p.ink_2));
            });
            if let ResultScope::Partial { missing } = scope {
                partial_line(ui, ctx, state, objects, missing);
            }
            computed_line(ui, ctx, objects, view, read_at);
            if view.effective.unresolved.is_empty() || !view.flags.is_empty() {
                flags_panel(
                    ui,
                    &theme,
                    &view.flags,
                    "No wildcard verbs or resources, and no cluster-wide read of Secrets, \
                     pods/exec, escalate, bind, impersonate or nodes/proxy in these rules.",
                );
            } else {
                line(
                    ui,
                    &theme,
                    LineTone::Warn,
                    egui_phosphor::regular::QUESTION,
                    "Broad access was not worked out: the roles these bindings name could not be \
                     read.",
                );
            }
            bindings(ui, ctx, state, objects, view);
            panel(
                ui,
                &theme,
                (egui_phosphor::regular::LIST_BULLETS, "Effective rules"),
                None,
                |ui| {
                    ui.label(
                        RichText::new(
                            "Merged per resource and scope: the verbs of every binding that \
                             reaches it.",
                        )
                        .size(12.0)
                        .color(p.ink_3),
                    );
                    if view.effective.rules.is_empty() && view.effective.urls.is_empty() {
                        ui.label(RichText::new(no_rules(view)).color(p.ink_2));
                    } else {
                        rules_table(
                            ui,
                            ctx,
                            "perms-rules",
                            &view.effective.rules,
                            &view.effective.urls,
                            true,
                        );
                    }
                },
            );
        });
}

/// What an empty rules table means: no binding, or bindings whose roles gave nothing.
fn no_rules(view: &AccessView) -> String {
    if view.effective.bindings.is_empty() {
        return "No RoleBinding or ClusterRoleBinding names this subject, so the RBAC objects \
                give it no rules."
            .to_owned();
    }
    if view
        .effective
        .unresolved
        .iter()
        .any(|u| u.why == UnresolvedWhy::NotRead)
    {
        return "The roles these bindings name could not be read, so their rules are not known."
            .to_owned();
    }
    "The roles these bindings name have no rules.".to_owned()
}

fn partial_line(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    objects: &RbacObjects,
    missing: &[String],
) {
    let p = ctx.theme.palette;
    let lists: Vec<&str> = objects.unread.iter().map(|k| k.resource()).collect();
    line_with_details(
        ui,
        &ctx.theme,
        (LineTone::Warn, egui_phosphor::regular::LOCK_SIMPLE),
        &format!(
            "Not every list could be read ({}), so what follows is partial.",
            lists.join(", ")
        ),
        (&mut state.details, |ui: &mut Ui| {
            for m in missing {
                ui.label(
                    RichText::new(kubecortex_core::sanitize_log_text(m.clone()))
                        .monospace()
                        .size(12.0)
                        .color(p.ink_2),
                );
            }
        }),
    );
}

fn computed_line(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    objects: &RbacObjects,
    view: &AccessView,
    read_at: Option<std::time::SystemTime>,
) {
    let aggregated = view.effective.bindings.iter().find_map(|b| {
        kubecortex_core::find_role(objects, &b.role, b.namespace.as_deref())
            .filter(|r| r.aggregation.is_some())
            .map(|r| r.name.clone())
    });
    let when = read_at.map_or(String::new(), |at| {
        format!(", read {}", crate::shell::format_hms(at, ctx.view.zone))
    });
    // The mock's sentence: "...can add more; edit is aggregated (see its pane). Whether...".
    // With no aggregated role the first sentence ends at "more".
    let agg = aggregated.map_or(". ".to_owned(), |n| {
        format!("; {n} is aggregated (see its pane). ")
    });
    line(
        ui,
        &ctx.theme,
        LineTone::Info,
        egui_phosphor::regular::INFO,
        &format!(
            "Computed from RoleBindings, ClusterRoleBindings and the roles they name{when}. A \
             webhook or node authorizer can add more{agg}Whether the account may do one thing \
             is exact only when asked of the API server (My permissions)."
        ),
    );
}

fn bindings(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    objects: &RbacObjects,
    view: &AccessView,
) {
    let (theme, p) = (ctx.theme, ctx.theme.palette);
    let count = view.effective.bindings.len().to_string();
    panel(
        ui,
        &theme,
        (egui_phosphor::regular::LINK, "Bindings"),
        Some((PillTone::Idle, &count)),
        |ui| {
            if view.effective.bindings.is_empty() {
                ui.label(RichText::new("No binding names this subject.").color(p.ink_2));
                return;
            }
            // Beside a pane the Role column is hidden and said so, as the mock does; the pane
            // of a binding names its role.
            let role_shown = ui.available_width() >= ROLE_MIN_WIDTH;
            Grid::new("perms-bindings")
                .num_columns(if role_shown { 4 } else { 3 })
                .spacing([24.0, 8.0])
                .show(ui, |ui| {
                    for head in ["Binding", "Kind", "Namespace"] {
                        ui.label(RichText::new(head).size(12.0).color(p.ink_3));
                    }
                    if role_shown {
                        ui.label(RichText::new("Role").size(12.0).color(p.ink_3));
                    }
                    ui.end_row();
                    for b in &view.effective.bindings {
                        let key = PaneKey::Binding(b.kind, b.namespace.clone(), b.name.clone());
                        let selected = state.pane.key() == Some(&key);
                        if ui
                            .selectable_label(
                                selected,
                                RichText::new(&b.name).font(theme::semibold_font(13.0)),
                            )
                            .clicked()
                        {
                            state.pane.select(key);
                            crate::screens::side_pane::picked(ui.ctx());
                        }
                        ui.label(b.kind.title());
                        match (&b.namespace, b.kind) {
                            (Some(ns), _) => ui.label(ns),
                            (None, BindingKind::ClusterRoleBinding | BindingKind::RoleBinding) => {
                                ui.label(RichText::new("cluster-wide").color(p.ink_3))
                            }
                        };
                        if role_shown {
                            role_cell(ui, &p, objects, b);
                        }
                        ui.end_row();
                    }
                });
            if !role_shown {
                ui.label(RichText::new("1 column hidden").size(12.0).color(p.ink_3));
            }
            unresolved(ui, &p, view);
        },
    );
}

/// The narrowest panel that still shows the Role column (points).
const ROLE_MIN_WIDTH: f32 = 640.0;

/// `ClusterRole edit`, with an Aggregated chip when the role takes its rules from others.
fn role_cell(ui: &mut Ui, p: &Palette, objects: &RbacObjects, b: &RbacBinding) {
    ui.horizontal(|ui| {
        ui.label(format!("{} {}", b.role.kind.title(), b.role.name));
        let aggregated = kubecortex_core::find_role(objects, &b.role, b.namespace.as_deref())
            .is_some_and(|r| r.aggregation.is_some());
        if aggregated {
            crate::screens::pill::pill(ui, p, PillTone::Idle, "Aggregated");
        }
    });
}

/// The bindings whose role could not be resolved, and why.
fn unresolved(ui: &mut Ui, p: &Palette, view: &AccessView) {
    for u in &view.effective.unresolved {
        let why = match u.why {
            UnresolvedWhy::NotRead => "could not be read",
            UnresolvedWhy::DoesNotExist => "does not exist, so it grants nothing",
        };
        ui.label(
            RichText::new(format!(
                "{}: {} {} {why}.",
                u.binding,
                u.role.kind.title(),
                u.role.name
            ))
            .size(12.0)
            .color(p.ink_3),
        );
    }
}
