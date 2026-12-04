//! The scope chips under a view's title (the mock's `scopeHtml`): the active context's name in its
//! colour, and, on a screen with no list filter, the one namespace field (Wave 20, [`ns_field`]).
//! On a list screen the same field is drawn by the list filter, so the namespace chip and the
//! filter are one control.
//!
//! The field only reports a choice; the app owns the scope and the watches that depend on it
//! (rule D4).

use super::ContextView;

pub(super) mod ns_field;
use crate::theme::Palette;
use egui::{RichText, Sense, Stroke, Ui, Vec2};
use lensai_core::{NamespaceRow, NamespaceScope, QueryResult, ResultScope};

/// The chip's text: "All namespaces" or the namespace's name.
pub fn scope_label(scope: &NamespaceScope) -> &str {
    match scope {
        NamespaceScope::All => "All namespaces",
        NamespaceScope::One(name) => name,
    }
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
            if let ResultScope::Partial { missing } = &snapshot.scope {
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

/// Draws the context chip and, on a screen with no list filter, the namespace field. Returns the
/// scope the user picked since the last frame, if any (a pick made in the field, wherever it was
/// drawn, reaches the shell here).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn scope_chips(
    ui: &mut Ui,
    palette: &Palette,
    context: Option<&ContextView>,
    scope: &NamespaceScope,
    namespaces: Option<&QueryResult<Vec<NamespaceRow>>>,
) -> Option<NamespaceScope> {
    let ctx = ui.ctx().clone();
    let picked = ns_field::take_pick(&ctx, context.map(|c| &c.id));
    let choices = namespace_choices(namespaces);
    ns_field::offer_view(&ctx, context.map(|c| &c.id), scope, &choices);
    // The screen drawn under the last header had a list filter: it draws the field this time too.
    let has_filter = ns_field::take_filter_seen(&ctx);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if let Some(c) = context {
            chip_frame(ui, palette, |ui| {
                let (sw, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().rect_filled(sw, 2, c.color);
                let name = c.name_cut(super::CONTEXT_CHIP_CHARS);
                ui.label(RichText::new(name).size(12.0).color(palette.ink_2));
            })
            .on_hover_text(format!("Active context: {}", c.full));
        }
        if !has_filter {
            ns_field::mark_standalone(&ctx);
            let width =
                (ui.available_width() - 320.0).clamp(ns_field::MIN_WIDTH, ns_field::MAX_WIDTH);
            let mut text = ns_field::standalone_text(&ctx);
            ns_field::show(
                ui,
                &ns_field::Look {
                    palette,
                    radius: 7,
                    width,
                    focus_text: false,
                    plain: false,
                },
                (egui::Id::new("ns-field-text-edit"), &mut text),
                None,
            );
            ns_field::store_standalone_text(&ctx, &text);
        }
    });
    picked
}

fn chip_frame<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> egui::Response {
    egui::Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(255)
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.horizontal(|ui| add(ui));
        })
        .response
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensai_core::{
        ContextId, Freshness, NamespacePhase, QueryError, QueryErrorKind, Snapshot, Target,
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
