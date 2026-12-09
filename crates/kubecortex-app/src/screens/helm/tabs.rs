//! The tabs of the release panel (`.subtabs` and the Values, Diff, History and Notes bodies in
//! `design/mock/index.html`). Long bodies are virtualised (rule D10). Everything drawn comes from
//! the engine's answers; a body whose read has not answered says so.

use super::code::{self, Line, Style};
use super::detail::{Inputs, Loaded, detail_of, gate};
use super::{HelmRequest, Tab};
use crate::app::HelmValuesView;
use crate::screens::Request;
use crate::screens::object_details;
use crate::screens::pill::{PillTone, pill};
use crate::screens::states::{self, Tone};
use crate::screens::table::{self, Column, Sort, TableSpec};
use crate::shell::ContentCtx;
use crate::theme::{self, Theme};
use egui::{
    Button, CornerRadius, Frame, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType, vec2,
};
use egui_phosphor::regular::EYE;
use kubecortex_api::REVEAL_LIFETIME;
use kubecortex_core::{
    ChangeBody, ChangeKind, HelmButton, ManifestLineKind, QueryResult, ReleaseDetail, ReleaseDiff,
    RevisionEntry, age_since,
};

/// The mock's note under the Diff tab.
const DIFF_NOTE: &str = "Rendered manifests, newest revision against the one before it. Secret \
    contents and values whose names look sensitive (password, token, key, secret) are never shown; \
    other values appear as rendered and can still hold anything the chart's author put there.";
/// The mock's note under History.
const HISTORY_NOTE: &str =
    "Helm keeps 10 revisions by default. Older ones are gone and cannot be rolled back to.";
/// The room a note under a body takes: its gap and up to three lines.
const NOTE_HEIGHT: f32 = 64.0;
const NOTE_HEIGHT_SHORT: f32 = 34.0;

const TABS: [Tab; 6] = [
    Tab::Values,
    Tab::Diff,
    Tab::History,
    Tab::Notes,
    Tab::Details,
    Tab::Hooks,
];

/// `.subtabs`: the five tabs, the selected one underlined. The Values tab carries a lock until
/// the values are shown; the Diff tab names its two revisions.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn bar(
    ui: &mut Ui,
    theme: &Theme,
    inputs: &Inputs<'_>,
    (tab, failed): (&mut Tab, Option<usize>),
) {
    let p = theme.palette;
    let previous = match detail_of(inputs) {
        Loaded::Ready(d) => d.previous_revision(),
        Loaded::Reading | Loaded::Unsupported(_) | Loaded::Failed(_) => None,
    };
    let start = ui.cursor().min;
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        for this in TABS {
            let title = match this {
                Tab::Values if inputs.values.is_none() => {
                    format!("Values {}", theme::icons::LOCK_SIMPLE)
                }
                Tab::Values => "Values".to_owned(),
                Tab::Diff => format!(
                    "Diff {} to {}",
                    previous.map_or_else(|| "-".to_owned(), |n| n.to_string()),
                    inputs.row.revision
                ),
                Tab::History => "History".to_owned(),
                Tab::Notes => "Notes".to_owned(),
                Tab::Details => "Details".to_owned(),
                Tab::Hooks => match failed {
                    Some(n) if n > 0 => format!("Hooks ({n} failed)"),
                    Some(_) | None => "Hooks".to_owned(),
                },
            };
            let selected = this == *tab;
            let galley = ui.painter().layout_no_wrap(
                title.clone(),
                if selected {
                    theme::semibold_font(13.0)
                } else {
                    egui::FontId::proportional(13.0)
                },
                if selected { p.ink } else { p.ink_3 },
            );
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(galley.size().x + 16.0, 32.0), Sense::click());
            response.widget_info(|| {
                WidgetInfo::selected(WidgetType::Button, true, selected, format!("{title} tab"))
            });
            let ink = if selected || response.hovered() {
                p.ink
            } else {
                p.ink_3
            };
            ui.painter().galley(
                egui::pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
                galley,
                ink,
            );
            if selected {
                ui.painter().rect_filled(
                    Rect::from_min_size(
                        egui::pos2(rect.left(), rect.bottom() - 2.0),
                        Vec2::new(rect.width(), 2.0),
                    ),
                    0,
                    p.accent,
                );
            }
            if response.clicked() {
                *tab = this;
            }
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    });
    let y = ui.min_rect().bottom();
    ui.painter().hline(
        start.x..=start.x + ui.available_width(),
        y,
        Stroke::new(1.0, p.line),
    );
}

/// Draws the body of `tab` in the room that is left.
pub(super) fn body(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    inputs: &Inputs<'_>,
    (tab, hooks): (Tab, &super::hooks_tab::HooksTab),
    out: &mut Vec<Request>,
) {
    match tab {
        Tab::Values => values(ui, ctx, inputs, out),
        Tab::Diff => diff(ui, ctx, inputs),
        Tab::History => history(ui, ctx, inputs, out),
        Tab::Notes => notes(ui, ctx, inputs),
        Tab::Details => details(ui, ctx, inputs),
        Tab::Hooks => hooks.show(ui, &ctx.theme, ctx.view.zone),
    }
}

/// A muted paragraph with the panel's padding.
fn padded_text(ui: &mut Ui, theme: &Theme, text: &str) {
    Frame::new()
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).color(theme.palette.ink_3)).wrap());
        });
}

/// What to say for a read that is not ready; a ready one says nothing here.
fn not_ready<T>(ui: &mut Ui, theme: &Theme, loaded: &Loaded<'_, T>, what: &str) -> bool {
    match loaded {
        Loaded::Ready(_) => return false,
        Loaded::Reading => padded_text(ui, theme, &format!("Reading {what} from Helm storage...")),
        Loaded::Unsupported(reason) => padded_text(ui, theme, reason),
        Loaded::Failed(error) => padded_text(
            ui,
            theme,
            &format!("{} Nothing is shown from before.", error.message),
        ),
    }
    true
}

/// A body with a note under it: the body gets the height the note does not need.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn with_note(ui: &mut Ui, theme: &Theme, note: &str, reserve: f32, body: impl FnOnce(&mut Ui)) {
    let height = (ui.available_height() - reserve).max(0.0);
    ui.allocate_ui(vec2(ui.available_width(), height), body);
    Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 8,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(RichText::new(note).size(12.0).color(theme.palette.ink_3)).wrap(),
            );
        });
}

// ---- Values ----

fn values(ui: &mut Ui, ctx: &ContentCtx<'_>, inputs: &Inputs<'_>, out: &mut Vec<Request>) {
    match inputs.values {
        None => hidden(ui, ctx, inputs, out),
        Some(view) => revealed(ui, ctx, view, out),
    }
}

fn hidden(ui: &mut Ui, ctx: &ContentCtx<'_>, inputs: &Inputs<'_>, out: &mut Vec<Request>) {
    let p = ctx.theme.palette;
    let revision = inputs.row.revision;
    let lines = [format!(
        "The values you supplied for revision {revision} are stored in a Secret and can include \
         passwords. They show for {} seconds after you confirm, and are never logged or sent to \
         an AI tool.",
        REVEAL_LIFETIME.as_secs()
    )];
    let again = inputs
        .feed
        .and_then(|f| f.hidden_again)
        .filter(|n| *n == revision);
    Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
        states::card_with(
            ui,
            &ctx.theme,
            Tone::Quiet,
            theme::icons::LOCK_SIMPLE,
            "Values are hidden",
            &lines,
            |ui| {
                if again.is_some() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "Hidden again after {} seconds.",
                            REVEAL_LIFETIME.as_secs()
                        ))
                        .color(p.ink_3),
                    );
                }
                ui.add_space(12.0);
                let button =
                    Button::new(RichText::new(format!("{EYE} Reveal values")).color(p.bad))
                        .fill(p.sheet)
                        .stroke(Stroke::new(1.0, p.bad.gamma_multiply(0.45)))
                        .corner_radius(CornerRadius::same(ctx.theme.radii.m));
                if ui.add(button).clicked() {
                    out.push(Request::Helm(HelmRequest::RevealValues {
                        release: inputs.release.clone(),
                        revision,
                    }));
                }
            },
        );
    });
}

fn revealed(ui: &mut Ui, ctx: &ContentCtx<'_>, view: HelmValuesView<'_>, out: &mut Vec<Request>) {
    let p = ctx.theme.palette;
    let rect = Frame::new()
        .inner_margin(Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                pill(ui, &p, PillTone::Warn, "Revealed");
                ui.label(
                    RichText::new(format!(
                        "Values supplied for revision {}. Hidden in {} s.",
                        view.revision,
                        view.seconds_left()
                    ))
                    .color(p.ink_3),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(Button::new("Hide")).clicked() {
                        out.push(Request::Helm(HelmRequest::HideValues));
                    }
                });
            });
        })
        .response
        .rect;
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
    ui.add_space(8.0);
    // The value is drawn from the borrowed bytes and goes nowhere else (rule D7): UTF-8 if it is
    // valid, otherwise "binary, N bytes", never a lossy guess.
    if let Ok(text) = std::str::from_utf8(view.value.expose()) {
        let lines: Vec<Line<'_>> = text.lines().map(|l| Line::of(Style::Yaml, l)).collect();
        code::show(ui, &ctx.theme, "helm-values", &lines);
    } else {
        let line = Line::built(Style::Dim, format!("binary, {} bytes", view.value.len()));
        code::show(ui, &ctx.theme, "helm-values", &[line]);
    }
}

// ---- Diff ----

fn diff(ui: &mut Ui, ctx: &ContentCtx<'_>, inputs: &Inputs<'_>) {
    let theme = &ctx.theme;
    let detail = detail_of(inputs);
    if not_ready(ui, theme, &detail, "this release") {
        return;
    }
    let Loaded::Ready(d) = detail else {
        return;
    };
    let Some(previous) = d.previous_revision() else {
        padded_text(
            ui,
            theme,
            "This release has no earlier revision to compare with.",
        );
        return;
    };
    let diff = match inputs.feed.and_then(|f| f.diff) {
        Some(QueryResult::Value(s))
            if s.value.from == previous && s.value.to == inputs.row.revision =>
        {
            Loaded::Ready(&s.value)
        }
        Some(QueryResult::Value(_)) | None => Loaded::Reading,
        Some(QueryResult::Unsupported { reason }) => Loaded::Unsupported(reason),
        Some(QueryResult::Error(e)) => Loaded::Failed(e),
    };
    if not_ready(ui, theme, &diff, "the manifests") {
        return;
    }
    let Loaded::Ready(diff) = diff else {
        return;
    };
    let headings = headings(diff);
    let lines = diff_lines(diff, &headings);
    with_note(ui, theme, DIFF_NOTE, NOTE_HEIGHT, |ui| {
        code::show(ui, theme, "helm-diff", &lines);
    });
}

/// The built text of each object's heading line, in order. The lines borrow them.
fn headings(diff: &ReleaseDiff) -> Vec<String> {
    diff.objects
        .iter()
        .map(|o| {
            let id = match &o.namespace {
                Some(ns) => format!("{} {ns}/{}", o.kind, o.name),
                None => format!("{} {}", o.kind, o.name),
            };
            match (o.change, &o.body) {
                (ChangeKind::Added, _) => format!("{id}: added"),
                (ChangeKind::Removed, _) => format!("{id}: removed"),
                (ChangeKind::Unchanged, _) => format!("{id}: unchanged"),
                (
                    ChangeKind::Changed,
                    ChangeBody::SecretKeys {
                        added,
                        removed,
                        changed,
                    },
                ) => {
                    format!("{id}: {}", secret_keys(added, removed, changed))
                }
                (ChangeKind::Changed, ChangeBody::Lines(_) | ChangeBody::None) => id,
            }
        })
        .collect()
}

/// "keys changed: tls.crt, tls.key (values are never shown)".
fn secret_keys(added: &[String], removed: &[String], changed: &[String]) -> String {
    let parts: Vec<String> = [
        ("keys added", added),
        ("keys removed", removed),
        ("keys changed", changed),
    ]
    .iter()
    .filter(|(_, keys)| !keys.is_empty())
    .map(|(what, keys)| format!("{what}: {}", keys.join(", ")))
    .collect();
    format!("{} (values are never shown)", parts.join("; "))
}

/// The lines of the diff, borrowing the engine's text and `headings`.
fn diff_lines<'a>(diff: &'a ReleaseDiff, headings: &'a [String]) -> Vec<Line<'a>> {
    let mut lines = vec![Line::built(Style::Dim, diff.heading())];
    for (object, heading) in diff.objects.iter().zip(headings) {
        let style = match (object.change, &object.body) {
            (ChangeKind::Added, _) => Style::Added,
            (ChangeKind::Removed, _) => Style::Removed,
            (ChangeKind::Changed, ChangeBody::SecretKeys { .. }) => Style::Dim,
            (ChangeKind::Unchanged | ChangeKind::Changed, _) => Style::Plain,
        };
        lines.push(Line::marked(style, "  ", heading));
        if let ChangeBody::Lines(body) = &object.body {
            for line in body {
                lines.push(match line.kind {
                    ManifestLineKind::Same => Line::marked(Style::Plain, "  ", &line.text),
                    ManifestLineKind::Added => Line::marked(Style::Added, "+ ", &line.text),
                    ManifestLineKind::Removed => Line::marked(Style::Removed, "- ", &line.text),
                    ManifestLineKind::Redacted => Line::marked(Style::Dim, "  ", &line.text),
                });
            }
        }
    }
    lines
}

// ---- Notes ----

fn notes(ui: &mut Ui, ctx: &ContentCtx<'_>, inputs: &Inputs<'_>) {
    let detail = detail_of(inputs);
    if not_ready(ui, &ctx.theme, &detail, "this release") {
        return;
    }
    let Loaded::Ready(d) = detail else {
        return;
    };
    if d.notes.trim().is_empty() {
        padded_text(ui, &ctx.theme, "This release has no notes.");
        return;
    }
    let lines: Vec<Line<'_>> = d.notes.lines().map(|l| Line::of(Style::Plain, l)).collect();
    code::show(ui, &ctx.theme, "helm-notes", &lines);
}

/// What else Helm stores: the chart, its dates and labels.
fn details(ui: &mut Ui, ctx: &ContentCtx<'_>, inputs: &Inputs<'_>) {
    let detail = detail_of(inputs);
    if not_ready(ui, &ctx.theme, &detail, "this release") {
        return;
    }
    let Loaded::Ready(d) = detail else {
        return;
    };
    egui::ScrollArea::vertical()
        .id_salt("helm-details")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let context = &inputs.release.context;
            object_details::show_sections(ui, ctx, context, &d.details);
        });
}

// ---- History ----

fn history_columns() -> Vec<Column> {
    let fixed = |title, width, right| Column {
        title,
        width: Some(width),
        min_width: 60.0,
        right,
        enabled: true,
        optional: false,
    };
    vec![
        fixed("Rev", 56.0, true),
        Column {
            title: "Chart version",
            width: None,
            min_width: 120.0,
            right: false,
            enabled: true,
            optional: false,
        },
        fixed("Status", 120.0, false),
        fixed("", 126.0, true),
    ]
}

fn history(ui: &mut Ui, ctx: &ContentCtx<'_>, inputs: &Inputs<'_>, out: &mut Vec<Request>) {
    let theme = &ctx.theme;
    let detail = detail_of(inputs);
    if not_ready(ui, theme, &detail, "this release") {
        return;
    }
    let Loaded::Ready(d) = detail else {
        return;
    };
    let block = gate(inputs, HelmButton::Rollback);
    with_note(ui, theme, HISTORY_NOTE, NOTE_HEIGHT_SHORT, |ui| {
        let columns = history_columns();
        let spec = TableSpec {
            id: "helm-history",
            columns: &columns,
            sort: Sort {
                column: usize::MAX,
                descending: false,
            },
            row_count: d.history.len(),
        };
        table::show(ui, theme, &spec, &|_| false, &mut |ui, row, col| {
            if let Some(entry) = d.history.get(row) {
                history_cell(ui, ctx, (d, entry), (col, block.as_deref()), inputs, out);
            }
        });
    });
}

fn history_cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (detail, entry): (&ReleaseDetail, &RevisionEntry),
    (col, block): (usize, Option<&str>),
    inputs: &Inputs<'_>,
    out: &mut Vec<Request>,
) {
    let p = ctx.theme.palette;
    let secret = detail.secret_name(entry.revision);
    match col {
        0 => {
            ui.label(RichText::new(entry.revision.to_string()).color(p.ink));
        }
        1 if !entry.readable => {
            ui.add(
                egui::Label::new(
                    RichText::new("did not decode; chart and status unknown")
                        .size(12.0)
                        .color(p.ink_3),
                )
                .truncate(),
            )
            .on_hover_text(format!("The Secret {secret} did not decode."));
        }
        1 => chart_cell(ui, ctx, entry),
        2 => {
            let (tone, label) = match (&entry.status, entry.readable) {
                (Some(status), true) => (PillTone::of(status.tone()), status.label().to_owned()),
                (None, true) => (PillTone::Idle, "unknown".to_owned()),
                (_, false) => (PillTone::Warn, "Could not be read".to_owned()),
            };
            pill(ui, &p, tone, &label);
        }
        _ => rollback_cell(ui, ctx, (detail, entry), block, inputs, out),
    }
}

fn chart_cell(ui: &mut Ui, ctx: &ContentCtx<'_>, entry: &RevisionEntry) {
    let p = ctx.theme.palette;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let version = entry.chart_version.as_deref().unwrap_or("unknown");
        ui.add(egui::Label::new(RichText::new(version).color(p.ink)).truncate());
        let age = entry
            .updated
            .map(|at| format!("{} ago", age_since(at, ctx.view.now)));
        let sub = match (&entry.description, age) {
            (Some(d), Some(a)) => format!("{d}, {a}"),
            (Some(d), None) => d.clone(),
            (None, Some(a)) => a,
            (None, None) => "unknown".to_owned(),
        };
        ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(p.ink_3)).truncate());
    });
}

fn rollback_cell(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (detail, entry): (&ReleaseDetail, &RevisionEntry),
    block: Option<&str>,
    inputs: &Inputs<'_>,
    out: &mut Vec<Request>,
) {
    let p = ctx.theme.palette;
    let reason = block
        .map(str::to_owned)
        .or_else(|| detail.rollback_refusal(entry.revision));
    let button =
        Button::new(RichText::new(format!("Roll back to {}", entry.revision)).color(p.bad))
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.bad.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(ctx.theme.radii.m));
    let response = ui.add_enabled(reason.is_none(), button);
    match reason {
        Some(reason) => {
            response.on_disabled_hover_text(reason);
        }
        None if response.clicked() => out.push(Request::Helm(HelmRequest::Rollback {
            release: inputs.release.clone(),
            to: entry.revision,
        })),
        None => {}
    }
}
