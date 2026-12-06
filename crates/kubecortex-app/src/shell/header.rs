//! The freshness pill in the top bar (Wave 22 Y1, Y2; the words are Wave 14's, the mock's
//! `freshParts`): "Live · 15 pods", "Stale since 14:02:10" with Reconnect, and the banner under the
//! bar that says the rest.
//!
//! The short form is only what is painted. The state's accessible name is still the whole
//! sentence ([`super::FreshnessText::full`]), so a screen reader hears what it heard before. A
//! dropped watch reads as stale with its drop time, never as live (rule A2).
//!
//! [`header_text`] works out the words as plain data (tested without a UI); the rest draws them.

use super::bar;
use super::freshness::{FreshnessOpts, LineKind, freshness_text, line_action, request_refresh};
use super::time::{format_hms, format_span, since};
use crate::theme::{self, Palette};
use egui::{
    Color32, FontFamily, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType,
};
use egui_phosphor::regular::ARROWS_CLOCKWISE;
use kubecortex_core::{Freshness, QueryResult};
use std::time::Duration;

/// The height of the slim row under the bar, and of the pill (`.vh.cmp .vh-top{min-height:30px}`).
pub const ROW_HEIGHT: f32 = 30.0;

/// The state in the header row, as data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderText {
    /// The state, which picks the colours and the bottom edge's style.
    pub kind: LineKind,
    /// The bold, coloured lead: "Live", "Stale since 14:02:10".
    pub lead: String,
    /// The plain words after it: "(4 min) · 15 pods".
    pub tail: String,
    /// The sentence that needs its own line under the row (stale, down, unsupported), or a
    /// warning (a slow connection, a partial list).
    pub note: Option<Note>,
}

/// The line under the header row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Its words.
    pub text: String,
    /// Drawn in the warn colour (a slow connection, a partial list) rather than plain.
    pub warn: bool,
}

impl Note {
    fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warn: false,
        }
    }

    fn warn(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warn: true,
        }
    }
}

/// `words · what`, or the one that is there.
fn with_what(words: &str, what: &str) -> String {
    match (words.is_empty(), what.is_empty()) {
        (_, true) => words.to_owned(),
        (true, false) => format!("· {what}"),
        (false, false) => format!("{words} · {what}"),
    }
}

/// The header's words for a result (`None` is connecting). Pure.
pub fn header_text<T>(result: Option<&QueryResult<T>>, opts: &FreshnessOpts<'_>) -> HeaderText {
    let full = freshness_text(result, opts);
    let what = opts.what;
    // The partial note (when the screen asks for it) and the slow-connection note are warnings.
    let warning = full.note.clone().map(Note::warn);
    if matches!(result, Some(QueryResult::Value(_))) && full.kind == LineKind::Rereading {
        return HeaderText {
            kind: LineKind::Rereading,
            lead: full.lead,
            tail: full.rest,
            note: None,
        };
    }
    if full.kind == LineKind::Part {
        return HeaderText {
            kind: LineKind::Part,
            lead: full.lead,
            tail: full.rest,
            note: None,
        };
    }
    match result {
        Some(QueryResult::Value(snapshot)) => match snapshot.freshness {
            Freshness::Live => HeaderText {
                kind: LineKind::Live,
                lead: "Live".to_owned(),
                tail: with_what("", what),
                note: warning,
            },
            Freshness::Stale { since: dropped } => {
                let mut note = "The watch dropped; rows show the last state seen, not the cluster \
                                now."
                    .to_owned();
                if let Some(partial) = &full.note {
                    note.push(' ');
                    note.push_str(partial);
                }
                HeaderText {
                    kind: LineKind::Stale,
                    lead: format!("Stale since {}", format_hms(dropped, opts.zone)),
                    tail: with_what(
                        &format!("({})", format_span(since(opts.now, dropped))),
                        what,
                    ),
                    note: Some(Note::plain(note)),
                }
            }
            Freshness::Snapshot { at } => HeaderText {
                kind: LineKind::Snapshot,
                lead: format!("Snapshot {}", format_hms(at, opts.zone)),
                tail: with_what(
                    &format!("({} ago, no watch)", format_span(since(opts.now, at))),
                    what,
                ),
                note: warning,
            },
        },
        None => HeaderText {
            kind: full.kind,
            lead: full.lead,
            tail: with_what("", what),
            note: warning,
        },
        Some(QueryResult::Unsupported { reason }) => HeaderText {
            kind: LineKind::Unsupported,
            lead: "Not supported".to_owned(),
            tail: with_what("", what),
            note: Some(Note::plain(reason.clone())),
        },
        Some(QueryResult::Error(_)) => HeaderText {
            kind: LineKind::Down,
            lead: full.lead.trim_end_matches('.').to_owned(),
            tail: with_what("", what),
            note: Some(Note::plain(full.rest)),
        },
    }
}

fn tone(palette: &Palette, kind: LineKind) -> Color32 {
    match kind {
        LineKind::Live => palette.ok,
        LineKind::Stale | LineKind::Part | LineKind::ConnectingSlow => palette.warn,
        LineKind::Down => palette.bad,
        LineKind::Snapshot | LineKind::Unsupported | LineKind::Connecting | LineKind::Rereading => {
            palette.ink_2
        }
    }
}

/// What the pill says after its lead: what is watched, when that is a count ("· 15 pods"). The
/// rest of the sentence is its tooltip and accessible name.
fn pill_tail(text: &HeaderText, compact: bool) -> &str {
    let counted = text
        .tail
        .trim_start_matches(['\u{b7}', ' '])
        .starts_with(|c: char| c.is_ascii_digit());
    if matches!(text.kind, LineKind::Live | LineKind::Part) && counted && !compact {
        &text.tail
    } else {
        ""
    }
}

/// Draws the state at the right end of `free` (the bar's room): the dot, the pill's words and its
/// action. `name` is the accessible name. Returns the left edge of what it drew.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn draw_state(
    ui: &mut Ui,
    palette: &Palette,
    free: Rect,
    text: &HeaderText,
    name: &str,
) -> f32 {
    let compact = bar::compact(ui.ctx());
    let mut row = bar::from_right(ui, free);
    row.spacing_mut().item_spacing.x = 8.0;
    // U14: a failed list's card holds Reconnect, so the bar does not offer it twice.
    if let Some(action) = line_action(text.kind).filter(|_| text.kind != LineKind::Down) {
        let words = if compact {
            ARROWS_CLOCKWISE.to_owned()
        } else {
            action.label.to_owned()
        };
        let words = egui::RichText::new(words).size(12.0).color(palette.ink_2);
        let button = row
            .add(egui::Button::new(words).corner_radius(255))
            .on_hover_text(format!("{}: {}", action.label, action.tip));
        button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, action.label));
        if button.clicked() {
            request_refresh(row.ctx());
        }
    }
    let painter = row.painter();
    let lead = painter.layout_no_wrap(
        text.lead.clone(),
        theme::semibold_font(12.0),
        tone(palette, text.kind),
    );
    let tail = painter.layout_no_wrap(
        pill_tail(text, compact).to_owned(),
        FontId::new(12.0, FontFamily::Proportional),
        palette.ink_3,
    );
    let gap = if tail.text().is_empty() { 0.0 } else { 4.0 };
    let size = Vec2::new(15.0 + lead.size().x + gap + tail.size().x, ROW_HEIGHT);
    let (rect, response) = row.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, name));
    paint_dot(
        &row,
        palette,
        text.kind,
        Pos2::new(rect.left() + 6.0, rect.center().y),
    );
    let mut at = Pos2::new(rect.left() + 15.0, rect.center().y - lead.size().y / 2.0);
    let lead_width = lead.size().x;
    row.painter().galley(at, lead, palette.ink_3);
    at.x += lead_width + gap;
    row.painter().galley(at, tail, palette.ink_3);
    response.on_hover_text(name);
    match text.kind {
        // The counters move with the clock, not with data, and a watch that never answers sends
        // no repaint of its own: tick once a second.
        LineKind::Connecting | LineKind::ConnectingSlow | LineKind::Stale | LineKind::Rereading => {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        LineKind::Live
        | LineKind::Part
        | LineKind::Snapshot
        | LineKind::Down
        | LineKind::Unsupported => {}
    }
    row.min_rect().left()
}

/// The dot before the state (`.fresh .dot`): filled in the state's colour, a dotted ring for a
/// snapshot. It does not move (no animation to stop for reduced motion).
fn paint_dot(ui: &Ui, palette: &Palette, kind: LineKind, centre: Pos2) {
    let painter = ui.painter();
    match kind {
        LineKind::Live => {
            painter.circle_filled(centre, 6.0, palette.ok_soft);
            painter.circle_filled(centre, 3.5, palette.ok);
        }
        LineKind::Stale | LineKind::Part | LineKind::ConnectingSlow => {
            painter.circle_filled(centre, 3.5, palette.warn);
        }
        LineKind::Down => {
            painter.circle_filled(centre, 3.5, palette.bad);
        }
        LineKind::Snapshot => {
            painter.circle_stroke(centre, 3.5, Stroke::new(1.5, palette.ink_3));
        }
        LineKind::Unsupported | LineKind::Connecting | LineKind::Rereading => {
            painter.circle_filled(centre, 3.5, palette.ink_3);
        }
    }
}

/// Draws the note line under the header (`.fresh-note`). Painted, not a widget: its words are
/// already in the state's accessible name, and a second node would say them twice.
pub(super) fn draw_note(ui: &mut Ui, palette: &Palette, note: &Note) {
    let colour = if note.warn {
        palette.warn
    } else {
        palette.ink_2
    };
    let width = ui.available_width();
    let galley = ui.painter().layout(
        note.text.clone(),
        FontId::new(12.0, FontFamily::Proportional),
        colour,
        width,
    );
    ui.add_space(8.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, colour);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::ClockZone;
    use kubecortex_core::{ContextId, QueryError, QueryErrorKind, ResultScope, Snapshot, Target};
    use std::time::{SystemTime, UNIX_EPOCH};

    // provenance for the whole module: derived from the approved mock (design/mock/index.html,
    // `freshParts`: "<b>Live</b> · 18 pods", "<b>Stale since 14:02:10</b> (4 min) · …" with its
    // sentence on a second line, "<b>Snapshot 14:05:22</b> (4 min ago, no watch) · …",
    // "<b>Disconnected</b> … · …" with the reason on a second line). Times are hand-derived:
    // 1_000_000_000 s after the epoch is 2001-09-09 01:46:40 UTC.
    fn t0() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_000_000_000)
    }

    fn opts(now: SystemTime, since: Option<SystemTime>, partial: bool) -> FreshnessOpts<'static> {
        FreshnessOpts {
            now,
            zone: ClockZone::Utc,
            what: "15 pods",
            rows: "pods",
            connecting_since: since,
            reduce_motion: true,
            partial_note: partial,
            reading_again: None,
        }
    }

    fn value(freshness: Freshness, scope: ResultScope) -> QueryResult<Vec<u8>> {
        QueryResult::Value(Snapshot {
            value: Vec::new(),
            freshness,
            scope,
        })
    }

    // provenance: derived from NOTES "Wave 22" Y1 and Y3: "Live · 15 pods"; Overview shows "Live"
    // alone; under 1240 px the pill is "Live". A dropped watch reads "Stale since 14:02:10".
    #[test]
    fn the_pill_adds_only_a_count_and_only_in_a_wide_window() {
        let live = value(Freshness::Live, ResultScope::Complete);
        let pods = header_text(Some(&live), &opts(t0(), None, false));
        assert_eq!(pill_tail(&pods, false), "· 15 pods");
        assert_eq!(pill_tail(&pods, true), "");
        let named = FreshnessOpts {
            what: "pods, deployments, nodes and events",
            ..opts(t0(), None, false)
        };
        assert_eq!(pill_tail(&header_text(Some(&live), &named), false), "");
        let stale = value(Freshness::Stale { since: t0() }, ResultScope::Complete);
        let stale = header_text(Some(&stale), &opts(t0(), None, false));
        assert_eq!(pill_tail(&stale, false), "");
        assert_eq!(stale.lead, "Stale since 01:46:40");
    }

    #[test]
    fn live_is_the_word_and_the_count() {
        let r = value(Freshness::Live, ResultScope::Complete);
        let text = header_text(Some(&r), &opts(t0(), None, false));
        assert_eq!(
            (text.kind, text.lead.as_str(), text.tail.as_str()),
            (LineKind::Live, "Live", "· 15 pods")
        );
        assert_eq!(text.note, None);
    }

    #[test]
    fn stale_keeps_the_drop_time_and_its_sentence_on_a_line_of_its_own() {
        let r = value(Freshness::Stale { since: t0() }, ResultScope::Complete);
        let now = t0() + Duration::from_secs(4 * 60 + 7);
        let text = header_text(Some(&r), &opts(now, None, false));
        assert_eq!(text.kind, LineKind::Stale);
        assert_eq!(text.lead, "Stale since 01:46:40");
        assert_eq!(text.tail, "(4 min) · 15 pods");
        let note = text.note.expect("stale has its sentence");
        assert!(note.text.starts_with("The watch dropped"), "{}", note.text);
        assert!(!note.warn);
    }

    #[test]
    fn a_snapshot_says_when_and_that_no_watch_is_behind_it() {
        let r = value(Freshness::Snapshot { at: t0() }, ResultScope::Complete);
        let now = t0() + Duration::from_mins(4);
        let text = header_text(Some(&r), &opts(now, None, false));
        assert_eq!(text.kind, LineKind::Snapshot);
        assert_eq!(text.lead, "Snapshot 01:46:40");
        assert_eq!(text.tail, "(4 min ago, no watch) · 15 pods");
        assert_eq!(text.note, None);
    }

    #[test]
    fn a_failure_is_its_word_with_the_reason_on_the_second_line() {
        let r = QueryResult::<Vec<u8>>::Error(QueryError {
            kind: QueryErrorKind::ConnectionFailed,
            target: Target {
                context: ContextId("edge-lab".to_owned()),
                namespace: None,
                kind: "Pod".to_owned(),
                name: None,
            },
            message: "TLS handshake timeout".to_owned(),
        });
        let text = header_text(Some(&r), &opts(t0(), None, false));
        assert_eq!(
            (text.kind, text.lead.as_str()),
            (LineKind::Down, "Disconnected")
        );
        assert_eq!(
            text.note.map(|n| n.text).as_deref(),
            Some("TLS handshake timeout. Nothing here is current.")
        );
    }

    #[test]
    fn unsupported_puts_the_reason_on_the_second_line() {
        let r = QueryResult::<Vec<u8>>::Unsupported {
            reason: "metrics server missing".to_owned(),
        };
        let text = header_text(Some(&r), &opts(t0(), None, false));
        assert_eq!(text.kind, LineKind::Unsupported);
        assert_eq!(text.lead, "Not supported");
        assert_eq!(
            text.note.map(|n| n.text).as_deref(),
            Some("metrics server missing")
        );
    }

    #[test]
    fn a_slow_connection_warns_under_the_row() {
        let none: Option<&QueryResult<Vec<u8>>> = None;
        let text = header_text(
            none,
            &opts(t0() + Duration::from_secs(20), Some(t0()), false),
        );
        assert_eq!(text.kind, LineKind::ConnectingSlow);
        assert_eq!(text.lead, "Connecting for 20s");
        assert_eq!(
            text.note,
            Some(Note::warn("No answer from the API server yet"))
        );
    }

    #[test]
    fn a_partial_list_warns_when_the_screen_has_no_banner_of_its_own() {
        let r = value(
            Freshness::Live,
            ResultScope::Partial {
                missing: vec!["kube-system".to_owned()],
            },
        );
        let text = header_text(Some(&r), &opts(t0(), None, true));
        assert_eq!(text.kind, LineKind::Live, "partial does not hide live");
        assert_eq!(text.note, Some(Note::warn("Partial: kube-system")));
    }

    #[test]
    fn no_count_leaves_no_dangling_separator() {
        assert_eq!(with_what("", ""), "");
        assert_eq!(with_what("(4 min)", ""), "(4 min)");
    }
}
