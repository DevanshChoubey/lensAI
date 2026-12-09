//! The freshness line: the mock's signature element (`.tide` in `design/mock/index.html`), rule
//! A2 made visible. Live is solid green with a moving dot, stale is dashed amber with the drop
//! time, a snapshot is dotted grey with its time, disconnected or failed is dashed red.
//!
//! [`freshness_text`] works out the words and the state as plain data (tested without a UI);
//! [`freshness_line`] draws them.

use super::parts;
use super::time::{ClockZone, format_hms, format_span, since};
use crate::theme::{self, Palette};
use egui::{
    FontFamily, FontId, Pos2, Response, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType,
    text::LayoutJob,
};
use kubecortex_core::{Freshness, QueryErrorKind, QueryResult, ResultScope};
use std::time::{Duration, SystemTime};

/// After this long with no answer the line says the API server has not answered.
pub const SLOW_CONNECT: Duration = Duration::from_secs(15);

/// Seconds the live dot takes to cross the line (`@keyframes sweep` is 6 s).
const SWEEP_SECONDS: f64 = 6.0;

/// What the line is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// A connected watch.
    Live,
    /// A dropped watch.
    Stale,
    /// Read from several namespaces that differ: one is refused, dropped or still connecting
    /// (Wave 23).
    Part,
    /// One list, no watch.
    Snapshot,
    /// A failed request: disconnected, signed out, forbidden.
    Down,
    /// The backend does not handle the request.
    Unsupported,
    /// Nothing has arrived yet.
    Connecting,
    /// Nothing has arrived for [`SLOW_CONNECT`] or longer.
    ConnectingSlow,
    /// The rows shown are the last read, and the app is reading again (Wave 18, decision 8).
    Rereading,
}

/// Everything the line needs besides the result.
#[derive(Debug, Clone, Copy)]
pub struct FreshnessOpts<'a> {
    /// The current time, from the injected clock (rule C6).
    pub now: SystemTime,
    /// The zone times are shown in.
    pub zone: ClockZone,
    /// What is being watched, for "Live, watching pods".
    pub what: &'a str,
    /// The rows the list counts, plural ("pods"); empty when `what` does not count rows. Only a
    /// list read from several namespaces says it.
    pub rows: &'a str,
    /// When the app started the watch; the "Connecting for 42s" count runs from here.
    pub connecting_since: Option<SystemTime>,
    /// Stop the moving dot (the user's reduced-motion setting; egui has no such query).
    pub reduce_motion: bool,
    /// Whether a partial list is named on the line. A screen that shows its own banner for it
    /// turns this off, so the same words are not said twice.
    pub partial_note: bool,
    /// When the rows on screen were read, while the app reads them again after a refresh or a
    /// reconnect and has no new answer yet. The line then says "Reading again" (Wave 18).
    pub reading_again: Option<SystemTime>,
}

/// The line's words, as data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreshnessText {
    /// The state, which picks line style and colour.
    pub kind: LineKind,
    /// The bold, coloured lead ("Stale since 14:02:10").
    pub lead: String,
    /// The plain text after it.
    pub rest: String,
    /// A warn-coloured note: "Partial: ..." or "No answer from the API server yet".
    pub note: Option<String>,
}

impl FreshnessText {
    /// Lead, rest and note as one string (the accessible name).
    pub fn full(&self) -> String {
        let mut out = self.lead.clone();
        if !self.rest.is_empty() {
            out.push_str(&join_sep(&self.rest));
        }
        if let Some(note) = &self.note {
            out.push(' ');
            out.push_str(note);
        }
        out
    }
}

/// `rest` with the space that separates it from the lead, except before a comma.
fn join_sep(rest: &str) -> String {
    if rest.starts_with(',') {
        rest.to_owned()
    } else {
        format!(" {rest}")
    }
}

/// The words and state for a result (`None` is "connecting"). Pure.
pub fn freshness_text<T>(
    result: Option<&QueryResult<T>>,
    opts: &FreshnessOpts<'_>,
) -> FreshnessText {
    match result {
        None => connecting_text(opts),
        Some(QueryResult::Value(_)) if opts.reading_again.is_some() => reading_again_text(opts),
        Some(QueryResult::Value(snapshot)) => {
            // A snapshot stays one: its time, and Refresh, matter more than which part differs.
            if !matches!(snapshot.freshness, Freshness::Snapshot { .. })
                && let Some(pill) = parts::pill(&snapshot.scope, opts)
            {
                return FreshnessText {
                    kind: LineKind::Part,
                    lead: pill.lead.to_owned(),
                    rest: pill.tail,
                    note: None,
                };
            }
            let mut text = freshness_value_text(snapshot.freshness, opts);
            text.note = opts
                .partial_note
                .then(|| partial_note(&snapshot.scope))
                .flatten();
            text
        }
        Some(QueryResult::Unsupported { reason }) => FreshnessText {
            kind: LineKind::Unsupported,
            lead: "Not supported.".to_owned(),
            rest: reason.clone(),
            note: None,
        },
        Some(QueryResult::Error(error)) => FreshnessText {
            kind: LineKind::Down,
            lead: error_lead(error.kind).to_owned(),
            rest: error_rest(error.kind, &error.message),
            note: None,
        },
    }
}

fn freshness_value_text(freshness: Freshness, opts: &FreshnessOpts<'_>) -> FreshnessText {
    match freshness {
        Freshness::Live => FreshnessText {
            kind: LineKind::Live,
            lead: "Live".to_owned(),
            rest: if opts.what.is_empty() {
                String::new()
            } else {
                format!(", watching {}", opts.what)
            },
            note: None,
        },
        Freshness::Stale { since: dropped } => FreshnessText {
            kind: LineKind::Stale,
            lead: format!("Stale since {}", format_hms(dropped, opts.zone)),
            rest: format!(
                "({}). The watch dropped; rows show the last state seen.",
                format_span(since(opts.now, dropped))
            ),
            note: None,
        },
        Freshness::Snapshot { at } => FreshnessText {
            kind: LineKind::Snapshot,
            lead: "Snapshot".to_owned(),
            rest: format!(
                "taken {}. There is no watch behind it.",
                format_hms(at, opts.zone)
            ),
            note: None,
        },
    }
}

/// "Reading again · 12 pods as read at 14:02:10": what the rows on screen are while a refresh has
/// not answered yet.
fn reading_again_text(opts: &FreshnessOpts<'_>) -> FreshnessText {
    let at = opts
        .reading_again
        .map_or_else(String::new, |at| format_hms(at, opts.zone));
    FreshnessText {
        kind: LineKind::Rereading,
        lead: "Reading again".to_owned(),
        rest: format!("\u{b7} {} as read at {at}", opts.what),
        note: None,
    }
}

fn connecting_text(opts: &FreshnessOpts<'_>) -> FreshnessText {
    let Some(started) = opts.connecting_since else {
        return FreshnessText {
            kind: LineKind::Connecting,
            lead: "Connecting".to_owned(),
            rest: String::new(),
            note: None,
        };
    };
    let waited = since(opts.now, started);
    let slow = waited >= SLOW_CONNECT;
    FreshnessText {
        kind: if slow {
            LineKind::ConnectingSlow
        } else {
            LineKind::Connecting
        },
        lead: format!("Connecting for {}", format_span(waited)),
        rest: String::new(),
        note: slow.then(|| "No answer from the API server yet".to_owned()),
    }
}

fn partial_note(scope: &ResultScope) -> Option<String> {
    match scope {
        // Each namespace that differs is named in the note under the line ([`parts`]).
        ResultScope::Complete | ResultScope::Namespaces { .. } => None,
        ResultScope::Partial { missing } if missing.is_empty() => {
            Some("Partial: part of what was asked is missing.".to_owned())
        }
        ResultScope::Partial { missing } => Some(format!("Partial: {}", missing.join(", "))),
    }
}

fn error_lead(kind: QueryErrorKind) -> &'static str {
    match kind {
        QueryErrorKind::Forbidden => "Forbidden.",
        QueryErrorKind::NotServed => "Not served.",
        QueryErrorKind::ConnectionFailed => "Disconnected.",
        QueryErrorKind::AuthExpired => "Signed out.",
        QueryErrorKind::BadKubeconfig => "Kubeconfig entry unusable.",
        QueryErrorKind::Conflict => "Changed since shown.",
        QueryErrorKind::Refused => "Refused.",
        QueryErrorKind::Unsupported => "Not supported.",
        QueryErrorKind::Other => "Request failed.",
    }
}

fn error_rest(kind: QueryErrorKind, message: &str) -> String {
    match kind {
        QueryErrorKind::AuthExpired => {
            "Nothing from this cluster is shown until you sign in again.".to_owned()
        }
        QueryErrorKind::Forbidden
        | QueryErrorKind::NotServed
        | QueryErrorKind::ConnectionFailed
        | QueryErrorKind::BadKubeconfig
        | QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Unsupported
        | QueryErrorKind::Other => {
            let message = message.trim_end();
            if message.is_empty() {
                "Nothing here is current.".to_owned()
            } else if message.ends_with(['.', '!', '?']) {
                format!("{message} Nothing here is current.")
            } else {
                format!("{message}. Nothing here is current.")
            }
        }
    }
}

/// Where the live dot is, 0 at the left end and 1 at the right, `seconds` into the sweep.
#[expect(
    clippy::float_arithmetic,
    reason = "animation phase, display only (rule A8)"
)]
fn sweep_fraction(seconds: f64, reduce_motion: bool) -> f64 {
    if reduce_motion {
        0.0
    } else {
        (seconds % SWEEP_SECONDS) / SWEEP_SECONDS
    }
}

/// Draws the line under a view's header, and returns its response. Its accessible name is the
/// whole text (`Live, watching pods`, `Stale since 14:02:10 ...`).
pub fn freshness_line<T>(
    ui: &mut Ui,
    palette: &Palette,
    result: Option<&QueryResult<T>>,
    opts: &FreshnessOpts<'_>,
) -> Response {
    let text = freshness_text(result, opts);
    draw(ui, palette, &text, opts.reduce_motion)
}

fn label_job(palette: &Palette, text: &FreshnessText, max_width: f32) -> LayoutJob {
    let tone = tone(palette, text.kind);
    let body = FontId::new(12.0, FontFamily::Proportional);
    let mut job = LayoutJob::default();
    job.wrap.max_width = max_width;
    job.append(
        &text.lead,
        0.0,
        egui::TextFormat::simple(theme::semibold_font(12.0), tone),
    );
    if !text.rest.is_empty() {
        job.append(
            &join_sep(&text.rest),
            0.0,
            egui::TextFormat::simple(body.clone(), palette.ink_3),
        );
    }
    if let Some(note) = &text.note {
        job.append(
            &format!(" {note}"),
            0.0,
            egui::TextFormat::simple(body, palette.warn),
        );
    }
    job
}

fn tone(palette: &Palette, kind: LineKind) -> egui::Color32 {
    match kind {
        LineKind::Live => palette.ok,
        LineKind::Stale | LineKind::Part | LineKind::ConnectingSlow => palette.warn,
        LineKind::Down => palette.bad,
        LineKind::Snapshot | LineKind::Unsupported | LineKind::Connecting | LineKind::Rereading => {
            palette.ink_3
        }
    }
}

/// The labelled action that ends the line (UXR-F1, the mock's `tide-act`): its words and tooltip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineAction {
    /// The button's words, which are also its accessible name.
    pub label: &'static str,
    /// What it does, on hover.
    pub tip: &'static str,
}

/// The action a line of this kind ends in, as the mock's `tideHtml` draws it. A live line, one
/// still connecting and an unsupported one have none: there is nothing to do yet, or nothing a
/// retry can change. `kubecortex-api` reports no attempt count or next-try time, so none is shown.
pub fn line_action(kind: LineKind) -> Option<LineAction> {
    match kind {
        LineKind::Snapshot => Some(LineAction {
            label: "Refresh (F5)",
            tip: "Read this list again (F5)",
        }),
        LineKind::Stale => Some(LineAction {
            label: "Reconnect now",
            tip: "Try the watch again now (F5)",
        }),
        LineKind::Down => Some(LineAction {
            label: "Reconnect",
            tip: "Connect to the API server again (F5)",
        }),
        LineKind::Live
        | LineKind::Part
        | LineKind::Unsupported
        | LineKind::Connecting
        | LineKind::ConnectingSlow
        | LineKind::Rereading => None,
    }
}

/// Where a click on a line's action waits for the app.
const REFRESH_REQUEST: &str = "freshness-refresh-request";

/// Whether a freshness line's action was clicked since the last call; the app takes it once a
/// frame and refreshes or reconnects as `F5` does.
pub fn take_refresh_request(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new(REFRESH_REQUEST)))
        .unwrap_or(false)
}

/// Records a click on a line's action, for [`take_refresh_request`].
pub(super) fn request_refresh(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(REFRESH_REQUEST), true));
}

/// Draws the line's action button at the right end of `rect`; returns the width it took.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn action_button(ui: &mut Ui, palette: &Palette, rect: egui::Rect, action: LineAction) -> f32 {
    let font = FontId::new(12.0, FontFamily::Proportional);
    let words = ui
        .painter()
        .layout_no_wrap(action.label.to_owned(), font.clone(), palette.ink_2);
    let padding = ui.spacing().button_padding.x * 2.0;
    let size = Vec2::new(words.size().x + padding + 2.0, 20.0);
    let at = egui::Rect::from_min_size(Pos2::new(rect.right() - size.x, rect.top() - 4.0), size);
    let button = egui::Button::new(
        egui::RichText::new(action.label)
            .font(font)
            .color(palette.ink_2),
    );
    let response = ui.put(at, button).on_hover_text(action.tip);
    if response.clicked() {
        request_refresh(ui.ctx());
    }
    size.x + 8.0
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn draw(ui: &mut Ui, palette: &Palette, text: &FreshnessText, reduce_motion: bool) -> Response {
    let width = ui.available_width();
    let galley = ui
        .painter()
        .layout_job(label_job(palette, text, (width * 0.6).max(120.0)));
    let height = galley.size().y.max(8.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let name = text.full();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &name));
    let action_w = line_action(text.kind).map_or(0.0, |a| action_button(ui, palette, rect, a));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let label_w = galley.size().x;
    let label_pos = Pos2::new(rect.right() - action_w - label_w, rect.top());
    let line_end = (label_pos.x - 10.0).max(rect.left());
    let y = rect.top() + 6.0;
    let (from, to) = (Pos2::new(rect.left(), y), Pos2::new(line_end, y));
    paint_line(ui, palette, text.kind, [from, to]);
    match text.kind {
        LineKind::Live => paint_dot(ui, palette, [from, to], reduce_motion),
        // The counters in these lines move with the clock, not with data, and a watch that never
        // answers sends no repaint of its own: tick once a second.
        LineKind::Connecting | LineKind::ConnectingSlow | LineKind::Stale => {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        LineKind::Part
        | LineKind::Snapshot
        | LineKind::Down
        | LineKind::Unsupported
        | LineKind::Rereading => {}
    }
    ui.painter().galley(label_pos, galley, palette.ink_3);
    response
}

/// The line of a `.tide` row in the look of `kind` (also the SRE agent's status line, Wave 34).
pub(crate) fn paint_line(ui: &Ui, palette: &Palette, kind: LineKind, ends: [Pos2; 2]) {
    let (color, dash, gap) = match kind {
        LineKind::Live => (palette.ok.gamma_multiply(0.55), 0.0, 0.0),
        LineKind::Stale | LineKind::Part | LineKind::ConnectingSlow => (palette.warn, 6.0, 4.0),
        LineKind::Down => (palette.bad, 6.0, 4.0),
        LineKind::Snapshot | LineKind::Unsupported | LineKind::Connecting | LineKind::Rereading => {
            (palette.ink_3, 2.0, 3.0)
        }
    };
    let stroke = Stroke::new(2.0, color);
    if dash == 0.0 {
        ui.painter().line_segment(ends, stroke);
    } else {
        ui.painter()
            .add(Shape::dashed_line(&ends, stroke, dash, gap));
    }
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_dot(ui: &Ui, palette: &Palette, ends: [Pos2; 2], reduce_motion: bool) {
    let [from, to] = ends;
    let travel = (to.x - from.x - 6.0).max(0.0);
    let phase = ui.input(|i| i.time);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a fraction in 0..1 fits f32"
    )]
    let fraction = sweep_fraction(phase, reduce_motion) as f32;
    let centre = Pos2::new(from.x + 3.0 + travel * fraction, from.y);
    ui.painter().circle_filled(centre, 6.0, palette.ok_soft);
    ui.painter().circle_filled(centre, 3.0, palette.ok);
    if !reduce_motion {
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{ContextId, QueryError, Snapshot, Target};
    use std::time::UNIX_EPOCH;

    /// 2001-09-09 01:46:40 UTC (derived by hand: `1_000_000_000` s after the epoch).
    fn t0() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_000_000_000)
    }

    fn opts(now: SystemTime, since: Option<SystemTime>) -> FreshnessOpts<'static> {
        FreshnessOpts {
            now,
            zone: ClockZone::Utc,
            what: "pods",
            rows: "pods",
            connecting_since: since,
            reduce_motion: true,
            partial_note: true,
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

    fn error(kind: QueryErrorKind, message: &str) -> QueryResult<Vec<u8>> {
        QueryResult::Error(QueryError {
            kind,
            target: Target {
                context: ContextId("edge-lab".to_owned()),
                namespace: None,
                kind: "Pod".to_owned(),
                name: None,
            },
            message: message.to_owned(),
        })
    }

    // provenance for the whole module: derived from design/mock/index.html (contract, F5), `tideHtml`
    // and `.tide.*` CSS, and rule A2. The four states and their words are the mock's.
    #[test]
    fn live_says_what_it_watches() {
        let r = value(Freshness::Live, ResultScope::Complete);
        let text = freshness_text(Some(&r), &opts(t0(), None));
        assert_eq!(text.kind, LineKind::Live);
        assert_eq!(text.full(), "Live, watching pods");
    }

    #[test]
    fn stale_shows_the_drop_time_and_age() {
        let r = value(Freshness::Stale { since: t0() }, ResultScope::Complete);
        let now = t0() + Duration::from_secs(4 * 60 + 7);
        let text = freshness_text(Some(&r), &opts(now, None));
        assert_eq!(text.kind, LineKind::Stale);
        assert_eq!(text.lead, "Stale since 01:46:40");
        assert!(text.rest.starts_with("(4 min)"), "{}", text.rest);
    }

    #[test]
    fn snapshot_shows_when_it_was_taken() {
        let r = value(Freshness::Snapshot { at: t0() }, ResultScope::Complete);
        let text = freshness_text(Some(&r), &opts(t0(), None));
        assert_eq!(text.kind, LineKind::Snapshot);
        assert!(
            text.full().starts_with("Snapshot taken 01:46:40"),
            "{}",
            text.full()
        );
    }

    #[test]
    fn failures_are_red_and_say_what_failed() {
        let down = error(QueryErrorKind::ConnectionFailed, "connection refused");
        let text = freshness_text(Some(&down), &opts(t0(), None));
        assert_eq!(text.kind, LineKind::Down);
        assert_eq!(text.lead, "Disconnected.");
        assert!(text.rest.contains("connection refused"));
        assert!(text.rest.contains("Nothing here is current."));
        // provenance: derived: two sentences, so the backend's message ends with a full stop.
        assert!(
            text.rest
                .contains("connection refused. Nothing here is current.")
        );

        let auth = error(QueryErrorKind::AuthExpired, "token expired");
        let text = freshness_text(Some(&auth), &opts(t0(), None));
        assert_eq!(text.lead, "Signed out.");
        assert!(text.rest.contains("until you sign in again"));
    }

    #[test]
    fn partial_results_name_what_is_missing() {
        let r = value(
            Freshness::Live,
            ResultScope::Partial {
                missing: vec!["kube-system".to_owned(), "monitoring".to_owned()],
            },
        );
        let text = freshness_text(Some(&r), &opts(t0(), None));
        assert_eq!(
            text.kind,
            LineKind::Live,
            "partial does not hide that it is live"
        );
        assert_eq!(
            text.note.as_deref(),
            Some("Partial: kube-system, monitoring")
        );
    }

    #[test]
    fn unsupported_gives_the_reason() {
        let r = QueryResult::<Vec<u8>>::Unsupported {
            reason: "metrics server missing".to_owned(),
        };
        let text = freshness_text(Some(&r), &opts(t0(), None));
        assert_eq!(text.kind, LineKind::Unsupported);
        assert!(text.rest.contains("metrics server missing"));
    }

    // provenance: derived from the coordinator's requirement for a watch that never answers (a
    // known KubeCortex gap): "Connecting for 42s", and after 15 s "No answer from the API server
    // yet" in the warn colour.
    #[test]
    fn connecting_counts_up_and_goes_slow_at_15_seconds() {
        let none: Option<&QueryResult<Vec<u8>>> = None;
        let at =
            |secs: u64| freshness_text(none, &opts(t0() + Duration::from_secs(secs), Some(t0())));

        let fresh = at(3);
        assert_eq!(
            (fresh.kind, fresh.lead.as_str()),
            (LineKind::Connecting, "Connecting for 3s")
        );
        assert_eq!(fresh.note, None);

        let edge = at(14);
        assert_eq!(edge.kind, LineKind::Connecting);
        assert_eq!(edge.note, None);

        let slow = at(15);
        assert_eq!(slow.kind, LineKind::ConnectingSlow);
        assert_eq!(
            slow.note.as_deref(),
            Some("No answer from the API server yet")
        );

        let long = at(42);
        assert_eq!(long.lead, "Connecting for 42s");
        assert_eq!(long.kind, LineKind::ConnectingSlow);
    }

    #[test]
    fn connecting_without_a_start_time_just_says_so() {
        let none: Option<&QueryResult<Vec<u8>>> = None;
        let text = freshness_text(none, &opts(t0(), None));
        assert_eq!(text.full(), "Connecting");
        assert_eq!(text.kind, LineKind::Connecting);
    }

    #[test]
    fn the_dot_stands_still_under_reduced_motion_and_sweeps_otherwise() {
        assert!((sweep_fraction(3.0, true)).abs() < f64::EPSILON);
        assert!((sweep_fraction(3.0, false) - 0.5).abs() < 1e-9);
        assert!((sweep_fraction(6.0, false)).abs() < 1e-9);
    }
}
