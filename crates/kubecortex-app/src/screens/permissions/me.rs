//! My permissions: what the API server says the signed-in user may do in one namespace
//! (`SelfSubjectRulesReview`), and who it says the user is (`SelfSubjectReview`). The review has
//! no scope and no source binding, so the table has neither; it can be incomplete, and says so.

use super::parts::{flags_panel, line_with_details, rules_table};
use super::{Read, State};
use crate::screens::Feeds;
use crate::screens::checks_ui::{LineTone, line, panel};
use crate::screens::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use crate::theme::Theme;
use egui::{RichText, Ui};
use kubecortex_api::ReviewView;
use kubecortex_core::{
    ContextId, Identity, QueryError, QueryErrorKind, QueryResult, RulesReview, sanitize_log_text,
};

/// The namespaces to pick from: what the shell listed, else the one the scope names.
fn choices(ctx: &ContentCtx<'_>) -> Vec<String> {
    let listed: Vec<String> = match ctx.view.namespaces {
        Some(QueryResult::Value(s)) => s.value.iter().map(|n| n.name.clone()).collect(),
        Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => Vec::new(),
    };
    if listed.is_empty() {
        vec!["default".to_owned()]
    } else {
        listed
    }
}

pub(super) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    context: &ContextId,
) {
    let p = ctx.theme.palette;
    let names = choices(ctx);
    let ns = state
        .namespace
        .clone()
        .filter(|n| names.contains(n))
        .or_else(|| names.first().cloned())
        .unwrap_or_else(|| "default".to_owned());
    state.namespace = Some(ns.clone());
    state.identity.ensure(|| feeds.api.my_identity(context));
    state
        .reviews
        .entry(ns.clone())
        .or_default()
        .ensure(|| feeds.api.my_rules(context, &ns));
    let identity = state.identity.answer.take();
    let review = state.reviews.get_mut(&ns).and_then(|r| r.answer.take());
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Namespace").color(p.ink_2));
        egui::ComboBox::from_id_salt("perms-namespace")
            .selected_text(&ns)
            .show_ui(ui, |ui| {
                for n in &names {
                    if ui.selectable_label(*n == ns, n).clicked() {
                        state.namespace = Some(n.clone());
                    }
                }
            });
        identity_text(ui, ctx, &state.identity, identity.as_ref());
        if let Some(QueryResult::Value(s)) = &review {
            if s.value.incomplete {
                pill(ui, &p, PillTone::Warn, "Incomplete");
            } else {
                pill(ui, &p, PillTone::Ok, "Complete");
            }
        }
    });
    let read = state.reviews.get(&ns);
    answer(
        ui,
        ctx,
        (&mut state.details, read),
        review.as_ref(),
        feeds,
        &ns,
    );
    if let Some(r) = state.reviews.get_mut(&ns) {
        r.answer = review;
    }
    state.identity.answer = identity;
}

/// "as dev@example.com, groups ..., on staging-eu", or why the identity is not shown.
fn identity_text(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    read: &Read<Identity>,
    answer: Option<&QueryResult<Identity>>,
) {
    let p = ctx.theme.palette;
    let place = ctx.context().map_or("this context", |c| c.name.as_str());
    let text = match answer {
        Some(QueryResult::Value(s)) => {
            let groups = if s.value.groups.is_empty() {
                "no groups".to_owned()
            } else {
                format!("groups {}", s.value.groups.join(", "))
            };
            format!("as {}, {groups} on {place}", s.value.username)
        }
        Some(QueryResult::Error(QueryError {
            kind: QueryErrorKind::NotServed,
            ..
        })) => "Who you are is not shown: the API server does not serve SelfSubjectReview \
                (Kubernetes 1.28 or newer)."
            .to_owned(),
        Some(QueryResult::Error(e)) => format!(
            "Who you are could not be read: {}.",
            sanitize_log_text(e.message.clone())
        ),
        Some(QueryResult::Unsupported { reason }) => format!(
            "Who you are is not shown: {}.",
            sanitize_log_text(reason.clone())
        ),
        None if read.lost => "Who you are: the read stopped before it answered.".to_owned(),
        None => "Asking the API server who you are\u{2026}".to_owned(),
    };
    ui.label(RichText::new(text).monospace().size(12.5).color(p.ink_2));
}

fn answer(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (details, read): (&mut bool, Option<&Read<RulesReview>>),
    review: Option<&QueryResult<RulesReview>>,
    feeds: &Feeds<'_>,
    ns: &str,
) {
    let (theme, p) = (ctx.theme, ctx.theme.palette);
    match review {
        None if read.is_some_and(|r| r.lost) => line(
            ui,
            &theme,
            LineTone::Warn,
            egui_phosphor::regular::WARNING,
            "The read stopped before it answered. F5 reads again.",
        ),
        None => {
            ui.label(RichText::new("Asking the API server\u{2026}").color(p.ink_2));
        }
        Some(QueryResult::Error(e)) => line(
            ui,
            &theme,
            LineTone::Warn,
            egui_phosphor::regular::WARNING,
            &format!(
                "The API server's answer for {ns} could not be read: {}.",
                sanitize_log_text(e.message.clone())
            ),
        ),
        Some(QueryResult::Unsupported { reason }) => line(
            ui,
            &theme,
            LineTone::Warn,
            egui_phosphor::regular::WARNING,
            &format!(
                "My permissions is not available here: {}.",
                sanitize_log_text(reason.clone())
            ),
        ),
        Some(QueryResult::Value(s)) => {
            let at = match s.freshness {
                kubecortex_core::Freshness::Snapshot { at } => {
                    format!(", {}", crate::shell::format_hms(at, ctx.view.zone))
                }
                kubecortex_core::Freshness::Live | kubecortex_core::Freshness::Stale { .. } => {
                    String::new()
                }
            };
            let view = feeds.api.review_view(&s.value);
            body(ui, ctx, (details, &s.value), &view, (ns, &at));
        }
    }
}

fn body(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (details, review): (&mut bool, &RulesReview),
    view: &ReviewView,
    (ns, at): (&str, &str),
) {
    let (theme, p) = (ctx.theme, ctx.theme.palette);
    ui.spacing_mut().item_spacing.y = 10.0;
    line(
        ui,
        &theme,
        LineTone::Info,
        egui_phosphor::regular::INFO,
        &format!(
            "Asked the API server what this account may do in {ns} (SelfSubjectRulesReview{at}). \
             It answers for one namespace at a time and can be incomplete: webhook and some other \
             authorizers cannot list their rules. It does not say which binding gives a rule, or \
             whether a rule is cluster-wide."
        ),
    );
    review_notes(ui, &theme, details, review);
    let none = format!(
        "No wildcard verbs or resources, and no pods/exec, escalate, bind or impersonate in {ns}. \
         A cluster-wide read of Secrets and nodes/proxy are cluster-scoped grants that one \
         namespace's answer cannot show.{}",
        if review.incomplete {
            " The answer is incomplete, so this is only about the rules that were listed."
        } else {
            ""
        }
    );
    flags_panel(ui, &theme, &view.flags, &none);
    let chip = review
        .incomplete
        .then_some((PillTone::Warn, "may be missing some"));
    panel(
        ui,
        &theme,
        (
            egui_phosphor::regular::LIST_BULLETS,
            &format!("Rules in {ns}"),
        ),
        chip,
        |ui| {
            if view.rules.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "The API server returned no resource rules for this account in {ns}. \
                         That is the answer it gave, not a failed read."
                    ))
                    .color(p.ink_2),
                );
            } else {
                rules_table(ui, ctx, "perms-me-rules", &view.rules, &[], false);
            }
        },
    );
    urls(ui, ctx, view);
}

/// The non-resource URLs, one muted line per set of verbs.
fn urls(ui: &mut Ui, ctx: &ContentCtx<'_>, view: &ReviewView) {
    let p = ctx.theme.palette;
    let mut sets: Vec<(&[String], Vec<&str>)> = Vec::new();
    for u in &view.urls {
        match sets.iter_mut().find(|(v, _)| *v == u.verbs.as_slice()) {
            Some((_, urls)) => urls.push(&u.url),
            None => sets.push((&u.verbs, vec![&u.url])),
        }
    }
    for (verbs, urls) in sets {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "Non-resource URLs: {} ({})",
                    urls.join(", "),
                    verbs.join(", ")
                ))
                .size(12.0)
                .color(p.ink_3),
            )
            .wrap(),
        );
    }
}

/// The incomplete line with its details, or the evaluation error, as the review reported them.
fn review_notes(ui: &mut Ui, theme: &Theme, details: &mut bool, review: &RulesReview) {
    let p = theme.palette;
    if review.incomplete {
        line_with_details(
            ui,
            theme,
            (LineTone::Warn, egui_phosphor::regular::QUESTION),
            "The API server marked this answer incomplete: an authorizer could not list its \
             rules, so rows may be missing. A missing row does not mean denied.",
            (details, |ui: &mut Ui| {
                if let Some(e) = &review.evaluation_error {
                    ui.label(
                        RichText::new(format!("evaluationError: {}", sanitize_log_text(e.clone())))
                            .monospace()
                            .size(12.0)
                            .color(p.ink),
                    );
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Ask the API server about one specific action to get an exact answer \
                             (the same SelfSubjectAccessReview KubeCortex AI uses before it \
                             offers Reveal).",
                        )
                        .color(p.ink_2),
                    )
                    .wrap(),
                );
            }),
        );
    } else if let Some(e) = &review.evaluation_error {
        line(
            ui,
            theme,
            LineTone::Warn,
            egui_phosphor::regular::WARNING,
            &format!(
                "The API server reported an evaluation error: {}",
                sanitize_log_text(e.clone())
            ),
        );
    }
}
