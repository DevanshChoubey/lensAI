//! The namespace scope: the one namespace field (Wave 20, [`ns_field`]) in the top bar, on a screen
//! with no list filter. On a list screen the same field is drawn by the list filter, so the
//! namespace scope and the filter are one control. The context is named by its tab group, so it has
//! no chip of its own (N7).
//!
//! The field only reports a choice; the app owns the scope and the watches that depend on it
//! (rule D4).

pub(super) mod ns_field;
use crate::theme::Theme;
use egui::{Rect, Ui};
use kubecortex_core::{ContextId, NamespaceRow, NamespaceScope, QueryResult};

/// The scope in words: "All namespaces", or every namespace by name ("a, b and c").
pub fn scope_label(scope: &NamespaceScope) -> String {
    match scope {
        NamespaceScope::All => "All namespaces".to_owned(),
        NamespaceScope::One(name) => name.clone(),
        NamespaceScope::Several(set) => join_and(set.names()),
    }
}

/// The scope in the status bar: up to two namespaces by name, then their number (Wave 23, Z1).
pub fn scope_short(scope: &NamespaceScope) -> String {
    match scope.names().len() {
        0..=2 => scope_label(scope),
        n => format!("{n} namespaces"),
    }
}

/// "a", "a and b", "a, b and c".
pub(crate) fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// Asks for `scope` as a pick in the field does: the shell hands it to the app on the next frame,
/// unless another context than `context` is open by then (rule A5).
pub(super) fn pick(ctx: &egui::Context, context: Option<&ContextId>, scope: NamespaceScope) {
    ns_field::stash(ctx, context.cloned(), scope);
}

/// Opens the namespace list (the mock's `data-act="ns"` buttons) and puts the keyboard in the
/// field. The field draws the list and reports the pick as the shell's scope event; a screen only
/// asks, and owns no scope (rule D4).
pub(crate) fn open_picker(ctx: &egui::Context) {
    ns_field::open_and_focus(ctx);
}

/// What the popup lists, as data (pure, so it is tested without a UI).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamespaceChoices {
    /// The list has not arrived yet.
    Loading,
    /// These namespaces, in the order given, with a note when the list is not complete or current.
    Names {
        /// Namespace names.
        names: Vec<String>,
        /// A caveat to show above the list.
        caveat: Option<String>,
    },
    /// The list cannot be shown; only "All namespaces" is offered, with this reason.
    Unavailable(String),
}

/// Works out what the popup lists from the namespaces result.
pub fn namespace_choices(result: Option<&QueryResult<Vec<NamespaceRow>>>) -> NamespaceChoices {
    match result {
        None => NamespaceChoices::Loading,
        Some(QueryResult::Value(snapshot)) => {
            let mut names: Vec<String> = snapshot.value.iter().map(|r| r.name.clone()).collect();
            names.sort();
            let mut caveats = Vec::new();
            if !snapshot.freshness.is_live() {
                caveats.push("Not live: this list may be out of date.".to_owned());
            }
            if let Some(missing) = snapshot.scope.missing() {
                caveats.push(format!("Partial: not listed: {}.", missing.join(", ")));
            }
            NamespaceChoices::Names {
                names,
                caveat: (!caveats.is_empty()).then(|| caveats.join(" ")),
            }
        }
        Some(QueryResult::Unsupported { reason }) => {
            NamespaceChoices::Unavailable(format!("Namespaces cannot be listed: {reason}"))
        }
        Some(QueryResult::Error(error)) => NamespaceChoices::Unavailable(format!(
            "Namespaces cannot be listed ({}): {}",
            error.kind, error.message
        )),
    }
}

/// Starts a frame's namespace field: tells it the scope and the namespaces of `context`, and
/// returns the scope the user picked since the last frame, if any (a pick made in the field,
/// wherever it was drawn, reaches the shell here).
pub(super) fn begin(
    ctx: &egui::Context,
    context: &ContextId,
    scope: &NamespaceScope,
    namespaces: Option<&QueryResult<Vec<NamespaceRow>>>,
) -> Option<NamespaceScope> {
    let picked = ns_field::take_pick(ctx, Some(context));
    let choices = namespace_choices(namespaces);
    // What was picked is what the app has by the end of this frame, so a second pick in this frame
    // builds on it.
    let now = picked.as_ref().unwrap_or(scope);
    ns_field::offer_view(ctx, Some(context), now, &choices);
    picked
}

/// Draws the namespace field at the right end of `free`, for a screen with no list filter.
/// Returns the left edge of what it drew.
pub(super) fn standalone(ui: &mut Ui, theme: &Theme, free: Rect) -> f32 {
    let ctx = ui.ctx().clone();
    let mut text = ns_field::standalone_text(&ctx);
    let id = egui::Id::new("ns-field-text-edit");
    let out = ns_field::show(ui, theme, free, (id, &mut text), None);
    ns_field::store_standalone_text(&ctx, &text);
    out.left
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{
        ContextId, Freshness, NamespacePhase, QueryError, QueryErrorKind, ResultScope, Snapshot,
        Target,
    };
    use std::time::{Duration, UNIX_EPOCH};

    fn ns(name: &str) -> NamespaceRow {
        NamespaceRow {
            name: name.to_owned(),
            phase: NamespacePhase::Active,
            created: None,
        }
    }

    fn value(freshness: Freshness, scope: ResultScope) -> QueryResult<Vec<NamespaceRow>> {
        QueryResult::Value(Snapshot {
            value: vec![ns("payments"), ns("checkout")],
            freshness,
            scope,
        })
    }

    // provenance: derived from design/mock/index.html (contract, F5: scope chip text) and rule A7
    // (sorted output).
    #[test]
    fn label_is_all_or_the_name() {
        assert_eq!(scope_label(&NamespaceScope::All), "All namespaces");
        assert_eq!(
            scope_label(&NamespaceScope::One("checkout".to_owned())),
            "checkout"
        );
    }

    #[test]
    fn live_complete_list_is_sorted_with_no_caveat() {
        let r = value(Freshness::Live, ResultScope::Complete);
        assert_eq!(
            namespace_choices(Some(&r)),
            NamespaceChoices::Names {
                names: vec!["checkout".to_owned(), "payments".to_owned()],
                caveat: None
            }
        );
    }

    // provenance: derived from rules A1 and A2: a stale or partial list says so.
    #[test]
    fn stale_or_partial_lists_carry_a_caveat() {
        let t = UNIX_EPOCH + Duration::from_hours(500_000);
        let r = value(
            Freshness::Stale { since: t },
            ResultScope::Partial {
                missing: vec!["kube-system".to_owned()],
            },
        );
        let NamespaceChoices::Names { caveat, .. } = namespace_choices(Some(&r)) else {
            panic!("expected names");
        };
        let caveat = caveat.unwrap_or_default();
        assert!(caveat.contains("Not live"), "{caveat}");
        assert!(caveat.contains("kube-system"), "{caveat}");
    }

    #[test]
    fn no_result_and_failures_are_not_an_empty_list() {
        assert_eq!(namespace_choices(None), NamespaceChoices::Loading);
        let err = QueryResult::Error(QueryError {
            kind: QueryErrorKind::Forbidden,
            target: Target {
                context: ContextId("kind-dev".to_owned()),
                namespace: None,
                kind: "Namespace".to_owned(),
                name: None,
            },
            message: "denied".to_owned(),
        });
        let NamespaceChoices::Unavailable(why) = namespace_choices(Some(&err)) else {
            panic!("expected unavailable");
        };
        assert!(why.contains("forbidden") && why.contains("denied"), "{why}");
    }
}
