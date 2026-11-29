//! The logs view of one pod (`SCREENS.logs` and `logLines()` in `design/mock/index.html`): the
//! Follow and Paused segment, the filter, level toggles, container chips and the line list.
//!
//! [`LogsView`] owns the [`LogStream`] of one (context, namespace, pod, container, previous)
//! request. Dropping the view drops the stream, which cancels it on the server (rule D4); the pod
//! detail drops the view when the Logs tab is left, so a context switch or leaving the detail does
//! too. The UI never blocks (rule D1): each frame takes only the lines after the last one it holds
//! (`lines_after`), into a buffer bounded to the stream's capacity (rule D2). Where the stream
//! dropped lines the list shows a marker with the exact count (rule D3). Only the rows in view are
//! laid out (rule D10).
//!
//! Lines are plain text, already stripped of control characters by `lens-core` (rule D5); they are
//! drawn as text and never interpreted. The level colouring, the level toggles and the filter are
//! display hints over that text: every line they hide is counted in the header.

mod buffer;
mod filter;
mod widgets;

use super::pill::{PillTone, pill};
use super::states::{self, Tone};
use crate::theme::{self, Palette, Theme};
use buffer::{Buffer, Row};
use egui::scroll_area::ScrollAreaOutput;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, CornerRadius, FontId, Frame, Label, Layout, Margin, Rect, RichText, ScrollArea, Sense,
    Shape, Stroke, TextWrapMode, Ui, UiBuilder, vec2,
};
use filter::{Filter, Level, LevelHit, Toggle};
use lens_api::{Api, DEFAULT_LOG_CAPACITY, LogRequest, LogStream};
use lens_core::{ObjectRef, QueryError, QueryErrorKind, StreamState};

/// How many of the newest lines a stream starts from (`Tail 2,000` in the mock). Older lines are
/// not fetched, and the header says so.
pub(super) const TAIL_LINES: u32 = 2_000;

/// A row's height: 12 px monospace at the mock's 1.6 line height plus its 1 px padding
/// (`.logs .ln`), in whole pixels so rows do not blur.
const ROW_HEIGHT: f32 = 21.0;

/// Past any scroll extent: asks the list to go to its end.
const TO_END: f32 = 1.0e9;

/// What the view needs from its parent each frame.
pub(super) struct LogsCtx<'a> {
    /// The active theme.
    pub(super) theme: Theme,
    /// The open context's name, for the words of a failure.
    pub(super) context: &'a str,
    /// The pod's containers, for the chips. Empty when the pod could not be read.
    pub(super) containers: &'a [String],
    /// Used to restart the stream when the container or the instance changes.
    pub(super) api: &'a Api,
}

/// Whether the list follows the newest line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Pinned to the bottom.
    Follow,
    /// Showing the rows before `at`; lines keep arriving and are counted in `new_lines`.
    Paused { at: u64, new_lines: u64 },
}

/// The logs of one pod container.
pub(super) struct LogsView {
    request: LogRequest,
    capacity: usize,
    stream: LogStream,
    seen_generation: Option<u64>,
    buffer: Buffer,
    filter: Filter,
    filter_text: String,
    filter_error: Option<String>,
    mode: Mode,
    /// Scroll to the end on the next frame (after leaving Paused).
    jump_to_end: bool,
    /// How many lines the last "Copy visible" copied.
    copied: Option<usize>,
}

impl LogsView {
    /// Starts streaming `container` of `pod` (`None` lets the backend pick), with the default
    /// ring capacity.
    pub(super) fn new(api: &Api, pod: &ObjectRef, container: Option<String>) -> Self {
        Self::with_capacity(api, pod, container, DEFAULT_LOG_CAPACITY)
    }

    /// Like [`LogsView::new`] with a ring and a view buffer of `capacity` lines (tests use a
    /// small one to overflow it).
    pub(super) fn with_capacity(
        api: &Api,
        pod: &ObjectRef,
        container: Option<String>,
        capacity: usize,
    ) -> Self {
        let request = LogRequest {
            context: pod.context.clone(),
            namespace: pod.namespace.clone().unwrap_or_default(),
            pod: pod.name.clone(),
            container,
            previous: false,
            tail_lines: Some(TAIL_LINES),
        };
        Self {
            stream: api.stream_logs_with_capacity(request.clone(), capacity),
            request,
            capacity,
            seen_generation: None,
            buffer: Buffer::new(capacity),
            filter: Filter::new(),
            filter_text: String::new(),
            filter_error: None,
            mode: Mode::Follow,
            jump_to_end: false,
            copied: None,
        }
    }

    #[cfg(test)]
    /// The container being streamed; `None` is the backend's pick.
    pub(super) fn container(&self) -> Option<&str> {
        self.request.container.as_deref()
    }

    #[cfg(test)]
    /// Whether the previous (terminated) instance is streamed.
    pub(super) fn previous(&self) -> bool {
        self.request.previous
    }

    #[cfg(test)]
    /// Where the stream is in its life.
    pub(super) fn stream_state(&self) -> StreamState {
        self.stream.state()
    }

    /// Stops the stream and starts another for `container` and `previous`. What was held belongs
    /// to the old stream and is dropped with it.
    fn restart(&mut self, api: &Api, container: Option<String>, previous: bool) {
        self.request.container = container;
        self.request.previous = previous;
        self.stream = api.stream_logs_with_capacity(self.request.clone(), self.capacity);
        self.seen_generation = None;
        self.buffer = Buffer::new(self.capacity);
        self.mode = Mode::Follow;
        self.jump_to_end = false;
        self.copied = None;
    }

    /// Takes the lines that arrived since the last frame. Skips frames where nothing changed.
    fn pull(&mut self) {
        let generation = self.stream.generation();
        if self.seen_generation == Some(generation) {
            return;
        }
        self.seen_generation = Some(generation);
        let (lines, dropped) = self.stream.lines_after(self.buffer.last_seq());
        if lines.is_empty() && dropped == 0 {
            return;
        }
        if let Mode::Paused { new_lines, .. } = &mut self.mode {
            *new_lines = new_lines
                .saturating_add(lines.len() as u64)
                .saturating_add(dropped);
        }
        self.buffer.ingest(&lines, dropped, &self.filter);
    }

    fn pause(&mut self) {
        if self.mode == Mode::Follow {
            self.mode = Mode::Paused {
                at: self.buffer.next_id(),
                new_lines: 0,
            };
        }
    }

    fn follow(&mut self) {
        if self.mode != Mode::Follow {
            self.mode = Mode::Follow;
            self.jump_to_end = true;
        }
    }

    /// The id before which rows are shown: all of them while following.
    fn limit(&self) -> Option<u64> {
        match self.mode {
            Mode::Follow => None,
            Mode::Paused { at, .. } => Some(at),
        }
    }

    /// Draws the view into `ui`: controls, toolbar, the one-line summary, then the list or the
    /// state the stream is in.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &LogsCtx<'_>) {
        self.pull();
        let state = self.stream.state();
        let p = cx.theme.palette;
        let margin = Margin::symmetric(24, 0);
        Frame::new().inner_margin(margin).show(ui, |ui| {
            self.controls(ui, cx, &state);
            ui.add_space(10.0);
            self.toolbar(ui, cx);
            ui.add_space(8.0);
            self.summary(ui, &p, &state);
            ui.add_space(8.0);
        });
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, p.line),
        );
        self.body(ui, cx, &state);
    }

    /// The Follow and Paused segment, Previous instance, Copy visible and Export, and the
    /// stream's state at the right.
    fn controls(&mut self, ui: &mut Ui, cx: &LogsCtx<'_>, state: &StreamState) {
        let p = cx.theme.palette;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let following = self.mode == Mode::Follow;
            match widgets::segment(
                ui,
                &cx.theme,
                &[("Follow", following), ("Paused", !following)],
            ) {
                Some(0) => self.follow(),
                Some(1) => self.pause(),
                _ => {}
            }
            if widgets::button(ui, &p, "Previous instance", self.request.previous, true)
                .on_hover_text("Show the log of the container's previous run")
                .clicked()
            {
                let (container, previous) =
                    (self.request.container.clone(), !self.request.previous);
                self.restart(cx.api, container, previous);
            }
            let copy = widgets::button(ui, &p, "Copy visible", false, self.buffer.line_count() > 0)
                .on_hover_text("Copy the lines shown, after the filters, to the clipboard");
            if copy.clicked() {
                let (text, count) = self.visible_text();
                ui.ctx().copy_text(text);
                self.copied = Some(count);
            }
            widgets::button(ui, &p, "Export", false, false).on_hover_text("Export arrives later");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                state_pill(ui, &p, state);
            });
        });
    }

    /// The filter box, the level toggles and the container chips.
    fn toolbar(&mut self, ui: &mut Ui, cx: &LogsCtx<'_>) {
        let p = cx.theme.palette;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if widgets::search(
                ui,
                &cx.theme,
                &mut self.filter_text,
                "Filter lines (text or /regex/)",
            ) {
                self.filter_error = self.filter.set_text(&self.filter_text).err();
                self.refilter();
            }
            let items = Toggle::ALL.map(|t| (t.title(), self.filter.shows(t)));
            if let Some(index) = widgets::segment(ui, &cx.theme, &items)
                && let Some(toggle) = Toggle::ALL.get(index)
            {
                self.filter.set_shows(*toggle, !self.filter.shows(*toggle));
                self.refilter();
            }
            for name in cx.containers {
                let on = self.request.container.as_deref() == Some(name.as_str());
                if widgets::chip(ui, &p, name, on).clicked() && !on {
                    self.restart(cx.api, Some(name.clone()), self.request.previous);
                }
            }
        });
    }

    fn refilter(&mut self) {
        self.buffer.refilter(&self.filter);
        self.copied = None;
    }

    /// The one-line summary under the toolbar: how many lines are held, dropped and hidden, why a
    /// filter is not applied, and how to get back to the newest line. Nothing that is missing
    /// from the list goes unsaid.
    fn summary(&mut self, ui: &mut Ui, p: &Palette, state: &StreamState) {
        let mut parts = Vec::new();
        parts.push(format!("{} lines", count(self.buffer.line_count() as u64)));
        if self.buffer.dropped() > 0 {
            parts.push(format!("{} dropped", count(self.buffer.dropped())));
        }
        if self.buffer.hidden() > 0 {
            parts.push(format!(
                "{} hidden by filters",
                count(self.buffer.hidden() as u64)
            ));
        }
        match state {
            StreamState::Ended => parts.push("stream ended, lines kept".to_owned()),
            StreamState::Connecting | StreamState::Open | StreamState::Failed(_) => {}
        }
        let mut notes = vec![format!(
            "Started from the last {} lines.",
            count(u64::from(TAIL_LINES))
        )];
        if self.buffer.trimmed() > 0 {
            notes.push(format!(
                "{} oldest left the view.",
                count(self.buffer.trimmed())
            ));
        }
        let notes = notes.join(" ");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(parts.join(", ")).size(12.0).color(p.ink_3))
                .on_hover_text(notes);
            if let Some(count) = self.copied {
                ui.label(
                    RichText::new(format!("Copied {} to the clipboard", lines_of(count)))
                        .size(12.0)
                        .color(p.ink_2),
                );
            }
            if let Some(why) = &self.filter_error {
                ui.label(
                    RichText::new(format!(
                        "Not a valid regex ({why}): it hides nothing until it is fixed"
                    ))
                    .size(12.0)
                    .color(p.bad),
                );
            }
            if let Mode::Paused { new_lines, .. } = self.mode
                && new_lines > 0
                && widgets::chip(
                    ui,
                    p,
                    &format!(
                        "{} new {}",
                        count(new_lines),
                        if new_lines == 1 { "line" } else { "lines" }
                    ),
                    true,
                )
                .clicked()
            {
                self.follow();
            }
        });
    }

    /// The list, or the state that stands in for it.
    fn body(&mut self, ui: &mut Ui, cx: &LogsCtx<'_>, state: &StreamState) {
        let theme = &cx.theme;
        let p = theme.palette;
        let empty = self.buffer.line_count() == 0 && !self.buffer.has_marker();
        match state {
            StreamState::Failed(error) if empty => {
                pad(ui, |ui| failed_card(ui, theme, cx.context, error));
                return;
            }
            StreamState::Failed(error) => {
                pad(ui, |ui| failure_banner(ui, theme, cx.context, error));
            }
            StreamState::Connecting | StreamState::Open | StreamState::Ended => {}
        }
        if empty {
            pad(ui, |ui| empty_card(ui, theme, state));
            return;
        }
        if self.buffer.visible_len(self.limit()) == 0 {
            pad(ui, |ui| {
                states::card(
                    ui,
                    theme,
                    Tone::Quiet,
                    theme::icons::MAGNIFYING_GLASS,
                    "No lines match the filters",
                    &[format!(
                        "{} hidden by filters. Clear the filter or turn the levels back on to see them.",
                        count(self.buffer.hidden() as u64)
                    )],
                );
            });
            return;
        }
        self.list(ui, &p);
    }

    /// The virtualised list. Following pins it to the bottom; scrolling up pauses.
    fn list(&mut self, ui: &mut Ui, p: &Palette) {
        let following = self.mode == Mode::Follow;
        let total = self.buffer.visible_len(self.limit());
        let mut area = ScrollArea::vertical()
            .id_salt("pod-logs-list")
            .auto_shrink([false, false])
            .stick_to_bottom(following);
        if std::mem::take(&mut self.jump_to_end) {
            area = area.vertical_scroll_offset(TO_END);
        }
        let buffer = &self.buffer;
        let out = area.show_rows(ui, ROW_HEIGHT, total, |ui, range| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for index in range {
                if let Some(row) = buffer.visible_row(index) {
                    draw_row(ui, p, row);
                }
            }
        });
        if following && !at_end(&out) {
            self.pause();
        }
    }

    /// The text of the rows shown, one per line, and how many lines that is. A marker is written
    /// out so a copy does not hide the gap.
    fn visible_text(&self) -> (String, usize) {
        let mut text = String::new();
        let mut lines = 0;
        for index in 0..self.buffer.visible_len(self.limit()) {
            match self.buffer.visible_row(index) {
                Some(Row::Line { line, .. }) => {
                    text.push_str(&line.text);
                    lines += 1;
                }
                Some(Row::Dropped(n)) => text.push_str(&dropped_words(*n)),
                None => continue,
            }
            text.push('\n');
        }
        (text, lines)
    }
}

/// Whether the list shows its last row.
#[expect(
    clippy::float_arithmetic,
    reason = "scroll geometry in points (rule A8)"
)]
fn at_end(out: &ScrollAreaOutput<()>) -> bool {
    out.state.offset.y + out.inner_rect.height() >= out.content_size.y - 2.0
}

/// Insets a state card like the controls above it.
fn pad(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(24, 12))
        .show(ui, content);
}

/// `1,284`: digits in groups of three.
fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn lines_of(n: usize) -> String {
    lines_of_u64(n as u64)
}

/// `1 line`, `34 lines`.
fn lines_of_u64(n: u64) -> String {
    if n == 1 {
        "1 line".to_owned()
    } else {
        format!("{} lines", count(n))
    }
}

/// The marker's words (`.drop` in the mock).
fn dropped_words(n: u64) -> String {
    let what = if n == 1 {
        "1 line dropped here".to_owned()
    } else {
        format!("{} lines dropped here", count(n))
    };
    format!("{what}: the stream outran the view. Pause, or narrow the filter, to keep every line.")
}

/// The stream's state as a pill: exhaustive over [`StreamState`] (rule A3).
fn state_pill(ui: &mut Ui, p: &Palette, state: &StreamState) {
    let (tone, text) = match state {
        StreamState::Connecting => (PillTone::Warn, "Connecting"),
        StreamState::Open => (PillTone::Ok, "Streaming"),
        StreamState::Ended => (PillTone::Idle, "Stream ended"),
        StreamState::Failed(_) => (PillTone::Bad, "Stream failed"),
    };
    pill(ui, p, tone, text);
}

/// A level's colour (`.lv.*`).
fn level_color(level: Level, p: &Palette) -> egui::Color32 {
    match level {
        Level::Fatal | Level::Error => p.bad,
        Level::Warn => p.warn,
        Level::Info | Level::Debug => p.ink_3,
    }
}

/// Side margin of rows, matching the toolbar above the list.
const SIDE: f32 = 24.0;
/// Width of the level column, as in the mock.
const LEVEL_COLUMN: f32 = 64.0;

/// The outline of a rounded rectangle as points, for a dashed border.
#[expect(clippy::float_arithmetic, reason = "arc geometry in points (rule A8)")]
fn rounded_path(r: Rect, radius: f32) -> Vec<egui::Pos2> {
    const STEPS: u16 = 6;
    let corners = [
        (r.right_top() + vec2(-radius, radius), -90.0_f32),
        (r.right_bottom() + vec2(-radius, -radius), 0.0),
        (r.left_bottom() + vec2(radius, -radius), 90.0),
        (r.left_top() + vec2(radius, radius), 180.0),
    ];
    let mut path = Vec::new();
    for (centre, start) in corners {
        for step in 0..=STEPS {
            let angle = (start + 90.0 * f32::from(step) / f32::from(STEPS)).to_radians();
            path.push(centre + vec2(angle.cos(), angle.sin()) * radius);
        }
    }
    if let Some(first) = path.first().copied() {
        path.push(first);
    }
    path
}

/// One row: a line, or the dropped marker.
fn draw_row(ui: &mut Ui, p: &Palette, row: &Row) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let inset = Rect::from_min_max(rect.min + vec2(SIDE, 0.0), rect.max - vec2(SIDE, 0.0));
    match row {
        Row::Dropped(n) => {
            let marker = inset.shrink2(vec2(0.0, 2.0));
            ui.painter()
                .rect_filled(marker, CornerRadius::same(6), p.warn_soft);
            ui.painter().add(Shape::dashed_line(
                &rounded_path(marker, 6.0),
                Stroke::new(1.0, p.warn),
                4.0,
                3.0,
            ));
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(marker.shrink2(vec2(12.0, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.add(
                        Label::new(RichText::new(dropped_words(*n)).size(12.0).color(p.warn))
                            .selectable(false)
                            .truncate(),
                    );
                },
            );
        }
        Row::Line { line, level } => {
            let tint = match level.as_ref().map(|hit| hit.level) {
                Some(Level::Fatal) => Some(p.bad_soft),
                Some(Level::Error) => Some(p.bad_soft.gamma_multiply(0.5)),
                Some(Level::Warn | Level::Info | Level::Debug) | None => None,
            };
            if let Some(tint) = tint {
                ui.painter().rect_filled(inset, 0, tint);
            } else if response.hovered() {
                ui.painter().rect_filled(inset, 0, p.sheet_2);
            }
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(inset.shrink2(vec2(6.0, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    let job = line_job(ui, &line.text, level.as_ref(), p);
                    ui.add(
                        Label::new(job)
                            .selectable(false)
                            .wrap_mode(TextWrapMode::Truncate),
                    );
                },
            );
        }
    }
}

/// A char count as points-per-glyph multiplier (lines are short; saturates).
fn chars(s: &str) -> f32 {
    f32::from(u16::try_from(s.chars().count()).unwrap_or(u16::MAX))
}

/// The line as styled text: anything before the level word dim (a timestamp), the level word in
/// its colour in a fixed-width column, the message after it in ink. The job's text is the line,
/// unchanged: the column is leading space on the message section, not characters. A line with no
/// level leaves the column empty and starts at the message's x.
#[expect(
    clippy::float_arithmetic,
    reason = "column geometry in points (rule A8)"
)]
fn line_job(ui: &Ui, text: &str, level: Option<&LevelHit>, p: &Palette) -> LayoutJob {
    let font = FontId::monospace(12.0);
    let format = |color| TextFormat {
        font_id: font.clone(),
        color,
        ..TextFormat::default()
    };
    let memory = egui::Id::new("pod-logs-message-x");
    let mut job = LayoutJob::default();
    let parts = level.and_then(|hit| {
        Some((
            text.get(..hit.range.start)?,
            text.get(hit.range.clone())?,
            text.get(hit.range.end..)?,
            hit.level,
        ))
    });
    if let Some((before, word, after, level)) = parts {
        let glyph = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
        let word_width = glyph * chars(word);
        ui.data_mut(|d| {
            d.insert_temp(memory, glyph * chars(before) + LEVEL_COLUMN);
        });
        job.append(before, 0.0, format(p.ink_3));
        job.append(word, 0.0, format(level_color(level, p)));
        // The message starts at the same x on every row: the spaces that already separate it from
        // the level word count towards the column.
        let gap = chars(
            after
                .get(..after.len() - after.trim_start().len())
                .unwrap_or(""),
        );
        let lead = (LEVEL_COLUMN - word_width - glyph * gap).max(0.0);
        job.append(after, lead, format(p.ink));
    } else {
        let offset = ui.data(|d| d.get_temp::<f32>(memory)).unwrap_or(0.0);
        job.append(text, offset, format(p.ink));
    }
    job
}

/// A stream that failed before any line arrived: what failed, and what the user can do. Exhaustive
/// over [`QueryErrorKind`] (rule A3).
fn failed_card(ui: &mut Ui, theme: &Theme, context: &str, error: &QueryError) {
    let (tone, icon, title, tail) = match error.kind {
        QueryErrorKind::Forbidden => (
            Tone::Warn,
            theme::icons::LOCK_SIMPLE,
            "You cannot read these logs".to_owned(),
            format!(
                "Your credentials for {context} are not allowed to read this pod's log. This is an RBAC refusal, not an empty log. Ask a cluster admin for the pods/log: get permission, or switch context."
            ),
        ),
        QueryErrorKind::AuthExpired => (
            Tone::Bad,
            theme::icons::WARNING,
            format!("Sign in to {context} again"),
            "No log lines are shown, because the stream could not be opened.".to_owned(),
        ),
        QueryErrorKind::ConnectionFailed => (
            Tone::Bad,
            theme::icons::WARNING,
            format!("Cannot reach {context}"),
            "No log lines are shown, because the stream could not be opened.".to_owned(),
        ),
        QueryErrorKind::NotServed => (
            Tone::Bad,
            theme::icons::WARNING,
            "This cluster does not serve this pod's logs".to_owned(),
            "The log endpoint is not available, which is not the same as an empty log.".to_owned(),
        ),
        QueryErrorKind::BadKubeconfig => (
            Tone::Bad,
            theme::icons::WARNING,
            format!("The kubeconfig entry for {context} cannot be used"),
            "Fix the entry, then open the context again.".to_owned(),
        ),
        QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Unsupported
        | QueryErrorKind::Other => (
            Tone::Bad,
            theme::icons::WARNING,
            "The log stream failed".to_owned(),
            "No log lines are shown, because the stream could not be opened.".to_owned(),
        ),
    };
    let mut lines = Vec::new();
    if !error.message.is_empty() {
        lines.push(error.message.clone());
    }
    lines.push(tail);
    states::card(ui, theme, tone, icon, &title, &lines);
}

/// A stream that failed after lines arrived: the lines stay, and a banner says it stopped.
fn failure_banner(ui: &mut Ui, theme: &Theme, context: &str, error: &QueryError) {
    let p = &theme.palette;
    let what = match error.kind {
        QueryErrorKind::Forbidden => format!("{context} refused the log stream"),
        QueryErrorKind::AuthExpired => format!("The session on {context} expired"),
        QueryErrorKind::ConnectionFailed => format!("The connection to {context} broke"),
        QueryErrorKind::NotServed => format!("{context} stopped serving the log"),
        QueryErrorKind::BadKubeconfig => format!("The kubeconfig entry for {context} failed"),
        QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Unsupported
        | QueryErrorKind::Other => "The log stream failed".to_owned(),
    };
    Frame::new()
        .fill(p.bad_soft)
        .stroke(Stroke::new(1.0, p.bad.gamma_multiply(0.25)))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!(
                    "{what}: {}. The lines below are all that arrived; no more will.",
                    if error.message.is_empty() {
                        "no reason given"
                    } else {
                        error.message.as_str()
                    }
                ))
                .color(p.ink),
            );
        });
}

/// No line yet, and why that is not an empty log.
fn empty_card(ui: &mut Ui, theme: &Theme, state: &StreamState) {
    match state {
        StreamState::Connecting => states::card(
            ui,
            theme,
            Tone::Info,
            theme::icons::PLUGS_CONNECTED,
            "Connecting to the log",
            &["No line has arrived yet. The log is not empty; it is not here yet.".to_owned()],
        ),
        StreamState::Open => states::card(
            ui,
            theme,
            Tone::Quiet,
            theme::icons::SCROLL,
            "No lines yet",
            &["The stream is open and the container has written nothing so far.".to_owned()],
        ),
        StreamState::Ended => states::card(
            ui,
            theme,
            Tone::Quiet,
            theme::icons::SCROLL,
            "Stream ended with no lines",
            &["The server closed the log and the container had written nothing.".to_owned()],
        ),
        StreamState::Failed(_) => {}
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_detail;
