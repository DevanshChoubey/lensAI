//! The scope chips under a view's title (the mock's `scopeHtml`): the active context's name in its
//! colour, and the namespace scope chip that opens a list of namespaces.
//!
//! The chip only reports a choice; the app owns the scope and the watches that depend on it
//! (rule D4).

use super::ContextView;
use crate::theme::{Palette, icons};
use egui::{Id, Popup, PopupCloseBehavior, RichText, Sense, Stroke, Ui, Vec2};
use lensai_core::{NamespaceRow, NamespaceScope, QueryResult, ResultScope};

/// The chip's text: "All namespaces" or the namespace's name.
pub fn scope_label(scope: &NamespaceScope) -> &str {
    match scope {
        NamespaceScope::All => "All namespaces",
        NamespaceScope::One(name) => name,
    }
}

/// The popup's id: the chip toggles it, and a screen's "Choose namespaces" button opens it.
const POPUP_ID: &str = "scope-chip";

/// Where the popup's filter keeps its text while the popup is open.
const FILTER_TEXT: &str = "scope-chip-filter";

/// Opens the namespace list the scope chip opens (the mock's `data-act="ns"` buttons). The
/// chip draws the popup and reports the pick as it does for a click on the chip; a screen only
/// asks, and owns no scope (rule D4).
pub(crate) fn open_picker(ctx: &egui::Context) {
    Popup::open_id(ctx, Id::new(POPUP_ID));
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

/// Draws the context chip and the namespace chip. Returns the scope the user picked, if any.
pub(super) fn scope_chips(
    ui: &mut Ui,
    palette: &Palette,
    context: Option<&ContextView>,
    scope: &NamespaceScope,
    namespaces: Option<&QueryResult<Vec<NamespaceRow>>>,
) -> Option<NamespaceScope> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if let Some(c) = context {
            chip_frame(ui, palette, false, |ui| {
                let (sw, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().rect_filled(sw, 2, c.color);
                let name = c.name_cut(super::CONTEXT_CHIP_CHARS);
                ui.label(RichText::new(name).size(12.0).color(palette.ink_2));
            })
            .on_hover_text(format!("Active context: {}", c.full));
        }
        let on = match scope {
            NamespaceScope::All => false,
            NamespaceScope::One(_) => true,
        };
        let id = Id::new(POPUP_ID);
        let button = chip_frame(ui, palette, on, |ui| {
            let ink = if on { palette.accent } else { palette.ink_2 };
            let icon = if on { palette.accent } else { palette.ink_3 };
            ui.label(RichText::new(icons::FOLDERS).size(13.0).color(icon));
            ui.label(RichText::new(scope_label(scope)).size(12.0).color(ink));
            ui.label(RichText::new(icons::CARET_DOWN).size(13.0).color(icon));
        });
        let button = button.interact(Sense::click());
        button.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                true,
                format!("Namespace scope: {}", scope_label(scope)),
            )
        });
        let button = button.on_hover_text("Namespace scope");
        // A click in the filter field must not close the list: only a pick or a click outside.
        Popup::from_toggle_button_response(&button)
            .id(id)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(220.0);
                picked = popup_body(ui, palette, scope, &namespace_choices(namespaces));
            });
        if picked.is_some() {
            Popup::close_id(ui.ctx(), id);
        }
        if !Popup::is_id_open(ui.ctx(), id) {
            // The next opening starts with an empty filter.
            ui.ctx()
                .data_mut(|d| d.remove_temp::<String>(Id::new(FILTER_TEXT)));
        }
    });
    picked
}

fn chip_frame<R>(
    ui: &mut Ui,
    p: &Palette,
    on: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::Response {
    let (fill, stroke) = if on {
        (p.accent_soft, p.accent_line)
    } else {
        (p.sheet, p.line)
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(255)
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.horizontal(|ui| add(ui));
        })
        .response
}

/// The popup's filter field (the mock's `#nsq`); returns its text. It takes the keyboard when the
/// popup opens, so typing narrows the list at once.
fn filter_field(ui: &mut Ui, p: &Palette) -> String {
    let key = Id::new(FILTER_TEXT);
    let opened = ui.ctx().data(|d| d.get_temp::<String>(key)).is_none();
    let mut text = ui
        .ctx()
        .data(|d| d.get_temp::<String>(key))
        .unwrap_or_default();
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(key.with("field"))
            .hint_text(RichText::new("Filter namespaces").color(p.ink_3))
            .desired_width(f32::INFINITY),
    );
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label("Filter the namespace list");
    });
    if opened {
        response.request_focus();
    }
    ui.ctx().data_mut(|d| d.insert_temp(key, text.clone()));
    text
}

fn popup_body(
    ui: &mut Ui,
    p: &Palette,
    scope: &NamespaceScope,
    choices: &NamespaceChoices,
) -> Option<NamespaceScope> {
    let mut picked = None;
    ui.label(RichText::new("Namespace scope").size(12.0).color(p.ink_3));
    if ui
        .selectable_label(
            match scope {
                NamespaceScope::All => true,
                NamespaceScope::One(_) => false,
            },
            "All namespaces",
        )
        .clicked()
    {
        picked = Some(NamespaceScope::All);
    }
    match choices {
        NamespaceChoices::Loading => {
            ui.label(RichText::new("Loading namespaces...").color(p.ink_3));
        }
        NamespaceChoices::Unavailable(why) => {
            ui.label(RichText::new(why).color(p.warn));
        }
        NamespaceChoices::Names { names, caveat } => {
            if let Some(caveat) = caveat {
                ui.label(RichText::new(caveat).size(12.0).color(p.warn));
            }
            let needle = filter_field(ui, p).trim().to_lowercase();
            let names: Vec<&String> = names
                .iter()
                .filter(|n| needle.is_empty() || n.to_lowercase().contains(&needle))
                .collect();
            if names.is_empty() {
                ui.label(
                    RichText::new("No namespaces match")
                        .size(12.0)
                        .color(p.ink_3),
                );
            }
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    for name in names {
                        let selected = match scope {
                            NamespaceScope::All => false,
                            NamespaceScope::One(n) => n == name,
                        };
                        if ui.selectable_label(selected, name.as_str()).clicked() {
                            picked = Some(NamespaceScope::One(name.clone()));
                        }
                    }
                });
        }
    }
    picked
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
