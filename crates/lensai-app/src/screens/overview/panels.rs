//! The three table panels: Needs attention (the engine's first five problems), Objects by kind
//! and Recent warnings (the latest five). Rows come from `Api::overview` as given; nothing is
//! counted or ranked here (rule C5). A row links to its target where the app can go there.

use super::layout::{Col, table_row};
use super::words::nav_of;
use crate::screens::events::{Target, link_for_event, link_for_object};
use crate::screens::pill::{PillTone, pill};
use crate::screens::problems::{RowAction, kind_label, row_action, severity_tone, status_word};
use crate::screens::{Request, target_link, text_cell, text_cell_response};
use crate::shell::{ClockZone, format_hms};
use crate::theme::{self, Palette, Theme};
use egui::{RichText, Sense, Ui, WidgetInfo, WidgetType};
use lensai_core::{
    CountState, EventRow, KindCount, Overview, Problem, QueryResult, ResultScope, Tone,
    sanitize_log_text,
};

const ROW: f32 = 46.0;
const SLIM: f32 = 34.0;

fn quiet(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).color(p.ink_3));
}

/// Whether the Overview's result covers everything it was asked for.
fn is_partial(overview: &QueryResult<Overview>) -> bool {
    match overview {
        QueryResult::Value(snapshot) => matches!(snapshot.scope, ResultScope::Partial { .. }),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => true,
    }
}

/// Needs attention: severity, the object (a link) and the engine's sentence.
pub(super) fn attention(
    ui: &mut Ui,
    theme: &Theme,
    overview: Option<(&Overview, bool)>,
    out: &mut Vec<Request>,
) {
    let p = &theme.palette;
    let Some((overview, partial)) = overview else {
        quiet(ui, p, "Loading");
        return;
    };
    if overview.attention.is_empty() {
        quiet(
            ui,
            p,
            if partial {
                "No problems found in what could be read. Part of the cluster could not be, \
                 so this is not an all-clear."
            } else {
                "Nothing is failing or stuck."
            },
        );
        return;
    }
    for problem in &overview.attention {
        problem_row(ui, theme, problem, out);
    }
}

fn problem_row(ui: &mut Ui, theme: &Theme, problem: &Problem, out: &mut Vec<Request>) {
    let p = &theme.palette;
    let cols = [
        Col {
            width: Some(172.0),
            right: false,
        },
        Col {
            width: None,
            right: false,
        },
        Col {
            width: Some(84.0),
            right: true,
        },
    ];
    let object = &problem.object;
    let label = sanitize_log_text(format!("{}/{}", object.kind, object.name));
    let target = link_for_object(object);
    let sub = {
        let place = object.namespace.clone().unwrap_or_default();
        let why = sanitize_log_text(problem.summary.clone());
        if place.is_empty() {
            format!("{}: {why}", kind_label(&problem.kind))
        } else {
            format!("{place}, {}: {why}", kind_label(&problem.kind))
        }
    };
    table_row(ui, p, &cols, ROW, Sense::hover(), |ui, col| {
        if col == 0 {
            pill(
                ui,
                p,
                severity_tone(problem.severity),
                status_word(&problem.kind),
            );
            return;
        }
        if col == 2 {
            row_button(ui, problem, out);
            return;
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            match &target {
                Some(target) => {
                    if target_link(ui, theme, &label, target) {
                        out.push(Request::Open(target.clone()));
                    }
                }
                None => {
                    text_cell_response(ui, RichText::new(&label).color(p.ink))
                        .on_hover_text(&label);
                }
            }
            text_cell_response(ui, RichText::new(&sub).size(12.0).color(p.ink_3))
                .on_hover_text(&sub);
        });
    });
}

/// The row's button: Ask why, Events or Node. Pressing it is the user's action (rule D6).
fn row_button(ui: &mut Ui, problem: &Problem, out: &mut Vec<Request>) {
    let (label, request) = match row_action(&problem.kind) {
        RowAction::AskWhy => ("Ask why", Request::AskWhy(problem.object.clone())),
        RowAction::Events => (
            "Events",
            Request::Open(Target::Screen(crate::shell::NavItem::Events)),
        ),
        RowAction::Node => (
            "Node",
            Request::Open(Target::Screen(crate::shell::NavItem::Nodes)),
        ),
    };
    if ui
        .add(egui::Button::new(label).min_size(egui::vec2(72.0, 0.0)))
        .clicked()
    {
        out.push(request);
    }
}

/// Objects by kind: the engine's count per kind, with Loading and Forbidden said per row. A click
/// on a row opens the kind's list.
pub(super) fn by_kind(
    ui: &mut Ui,
    theme: &Theme,
    overview: Option<&Overview>,
    out: &mut Vec<Request>,
) {
    let p = &theme.palette;
    let Some(overview) = overview else {
        quiet(ui, p, "Loading");
        return;
    };
    let cols = [
        Col {
            width: None,
            right: false,
        },
        Col {
            width: Some(110.0),
            right: true,
        },
        Col {
            width: Some(90.0),
            right: true,
        },
    ];
    table_row(ui, p, &cols, SLIM, Sense::hover(), |ui, col| {
        let title = ["Kind", "Count", "Not ready"]
            .get(col)
            .copied()
            .unwrap_or("");
        ui.label(RichText::new(title).size(12.0).color(p.ink_3));
    });
    for count in &overview.by_kind {
        kind_row(ui, theme, &cols, count, out);
    }
}

fn kind_row(ui: &mut Ui, theme: &Theme, cols: &[Col], count: &KindCount, out: &mut Vec<Request>) {
    let p = &theme.palette;
    let item = nav_of(count.kind).filter(|item| item.is_built());
    let title = item.map_or_else(|| count.kind.to_string(), |item| item.title().to_owned());
    let sense = if item.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = table_row(ui, p, cols, SLIM, sense, |ui, col| match col {
        0 => text_cell(ui, RichText::new(title.as_str()).color(p.ink)),
        1 => count_cell(ui, theme, count),
        _ => not_ready_cell(ui, p, count),
    });
    if let Some(item) = item {
        // The row is one button; its name carries the figures, for assistive technology.
        let name = format!(
            "Open {}. Count {}. Not ready {}.",
            item.title(),
            count_words(count),
            count
                .not_ready
                .map_or_else(|| "n/a".to_owned(), |n| n.to_string()),
        );
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            out.push(Request::Open(Target::Screen(item)));
        }
    }
}

/// The count as words: a number, a lower bound, or why there is none.
fn count_words(count: &KindCount) -> String {
    match (count.state, count.count) {
        (CountState::Counted, Some(n)) => n.to_string(),
        (CountState::Partial, Some(n)) => format!("{n}+"),
        (CountState::Loading, _) => "loading".to_owned(),
        (CountState::Forbidden, _) => "forbidden".to_owned(),
        (CountState::Failed, _) | (CountState::Counted | CountState::Partial, None) => {
            "unavailable".to_owned()
        }
    }
}

fn count_cell(ui: &mut Ui, theme: &Theme, count: &KindCount) {
    let p = &theme.palette;
    let words = count_words(count);
    match count.state {
        CountState::Counted | CountState::Partial if count.count.is_some() => {
            let response = text_cell_response(ui, RichText::new(&words).color(p.ink));
            if count.state == CountState::Partial {
                response.on_hover_text("Only part of the list was readable: at least this many.");
            }
        }
        CountState::Loading => text_cell(ui, RichText::new("Loading").color(p.ink_3)),
        CountState::Forbidden => {
            pill(ui, p, PillTone::Warn, "forbidden").on_hover_text(
                "Your credentials cannot list these. This is an RBAC refusal, not zero.",
            );
        }
        CountState::Counted | CountState::Partial | CountState::Failed => {
            pill(ui, p, PillTone::Bad, "unavailable")
                .on_hover_text("The list could not be read. This is not zero.");
        }
    }
}

/// The not-ready figure is the engine's, drawn as given, with the engine's tone: a red pill above
/// 0 and the mock's muted 0 otherwise. A kind that has no readiness shows a dash with the reason
/// on hover.
fn not_ready_cell(ui: &mut Ui, p: &Palette, count: &KindCount) {
    match (count.not_ready, count.not_ready_tone) {
        (Some(n), Tone::Bad) => {
            pill(ui, p, PillTone::Bad, &n.to_string());
        }
        (Some(n), Tone::Warn) => {
            pill(ui, p, PillTone::Warn, &n.to_string());
        }
        (Some(n), Tone::Ok) => text_cell(ui, RichText::new(n.to_string()).color(p.ink)),
        (Some(n), Tone::Idle) => text_cell(ui, RichText::new(n.to_string()).color(p.ink_3)),
        (None, _) => {
            text_cell_response(ui, RichText::new("-").color(p.ink_3))
                .on_hover_text("This kind has no readiness, or its count is not known.");
        }
    }
}

/// Recent warnings: time, reason, the involved object (a link) and how often.
pub(super) fn warnings(
    ui: &mut Ui,
    theme: &Theme,
    zone: ClockZone,
    overview: Option<(&Overview, bool)>,
    out: &mut Vec<Request>,
) {
    let p = &theme.palette;
    let Some((overview, partial)) = overview else {
        quiet(ui, p, "Loading");
        return;
    };
    if overview.warnings.is_empty() {
        quiet(
            ui,
            p,
            if partial {
                "No warning events in what could be read. Events may be missing."
            } else {
                "No warning events."
            },
        );
        return;
    }
    let cols = [
        Col {
            width: Some(80.0),
            right: false,
        },
        Col {
            width: None,
            right: false,
        },
        Col {
            width: Some(60.0),
            right: true,
        },
    ];
    for event in &overview.warnings {
        warning_row(ui, theme, zone, &cols, event, out);
    }
}

fn warning_row(
    ui: &mut Ui,
    theme: &Theme,
    zone: ClockZone,
    cols: &[Col],
    event: &EventRow,
    out: &mut Vec<Request>,
) {
    let p = &theme.palette;
    let (kind, name) = &event.involved;
    let target = link_for_event(kind, &event.namespace, name);
    let object = sanitize_log_text(format!("{kind}/{name}"));
    let reason = sanitize_log_text(event.reason.clone());
    table_row(ui, p, cols, ROW, Sense::hover(), |ui, col| match col {
        0 => {
            let time = event
                .last_seen
                .map_or_else(|| "unknown".to_owned(), |t| format_hms(t, zone));
            text_cell(ui, RichText::new(time).color(p.ink_3));
        }
        1 => {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                text_cell(
                    ui,
                    RichText::new(&reason)
                        .font(theme::semibold_font(13.0))
                        .color(p.ink),
                );
                match &target {
                    Some(target) => {
                        if target_link(ui, theme, &object, target) {
                            out.push(Request::Open(target.clone()));
                        }
                    }
                    None => text_cell(ui, RichText::new(&object).size(12.0).color(p.ink_3)),
                }
            });
        }
        _ => text_cell(
            ui,
            RichText::new(format!("\u{d7}{}", event.count)).color(p.ink_3),
        ),
    });
}

/// Whether to say the result is partial in the empty lines: see [`is_partial`].
pub(super) fn partial_of(result: Option<&QueryResult<Overview>>) -> Option<(&Overview, bool)> {
    match result {
        Some(QueryResult::Value(snapshot)) => Some((&snapshot.value, is_partial(result?))),
        Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => None,
    }
}
