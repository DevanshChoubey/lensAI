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
//! Lines are plain text, already stripped of control characters by `kubecortex-core` (rule D5); they are
//! drawn as text and never interpreted. The level colouring, the level toggles and the filter are
//! display hints over that text: every line they hide is counted in the header.

mod buffer;
mod cards;
mod filter;
mod look;
mod page;
mod rows;
pub(crate) mod widgets;
mod workload;

use super::states::{self, Tone};
use crate::theme::{self, Palette, Theme};
use buffer::{Buffer, Row};
use cards::{empty_card, failed_card, failure_banner, state_pill};
use egui::scroll_area::ScrollAreaOutput;
use egui::{Align, Frame, Layout, Margin, RichText, ScrollArea, Stroke, Ui, vec2};
use filter::{Filter, Toggle};
use kubecortex_api::{Api, DEFAULT_LOG_CAPACITY, LogRead, LogRequest, LogStream, WorkloadLogs};
use kubecortex_core::{ObjectRef, StreamState};
pub(crate) use page::LogsPage;
use rows::{ROW_HEIGHT, draw_row};

/// How many of the newest lines a stream starts from (`Tail 2,000` in the mock). Older lines are
/// not fetched, and the header says so.
pub(super) const TAIL_LINES: u32 = 2_000;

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

/// Where the lines come from.
enum Source {
    Pod(LogStream),
    Workload(WorkloadLogs),
}

impl Source {
    fn lines(&self) -> &LogStream {
        match self {
            Self::Pod(stream) => stream,
            Self::Workload(logs) => &logs.stream,
        }
    }
}

/// The logs of one pod container, or of a whole workload.
pub(super) struct LogsView {
    request: LogRequest,
    capacity: usize,
    stream: Source,
    /// The workload, when it is not one container's log.
    workload: Option<workload::Workload>,
    /// The row whose JSON is opened under it.
    open: Option<u64>,
    seen_generation: Option<u64>,
    /// The stream's state as of the read that gave the buffer its lines, so the end is never
    /// drawn before the lines sent before it (rule A2).
    state: StreamState,
    buffer: Buffer,
    filter: Filter,
    filter_text: String,
    filter_error: Option<String>,
    mode: Mode,
    /// Scroll to the end on the next frame (after leaving Paused).
    jump_to_end: bool,
    /// How many lines the last "Copy visible" copied.
    copied: Option<usize>,
    /// Whether long lines wrap (the mock's Wrap chip, on by default) or are cut at the edge.
    wrap: bool,
    /// When the stream was asked for, for the loading label's "N s".
    asked: std::time::SystemTime,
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
        let mut view = Self::with_source(api, pod, container, |request| {
            Source::Pod(api.stream_logs_with_capacity(request.clone(), capacity))
        });
        view.capacity = capacity;
        view.buffer = Buffer::new(capacity);
        view
    }

    fn with_source(
        api: &Api,
        pod: &ObjectRef,
        container: Option<String>,
        source: impl FnOnce(&LogRequest) -> Source,
    ) -> Self {
        let request = LogRequest {
            context: pod.context.clone(),
            namespace: pod.namespace.clone().unwrap_or_default(),
            pod: pod.name.clone(),
            container,
            previous: false,
            tail_lines: Some(TAIL_LINES),
            timestamps: false,
        };
        let stream = source(&request);
        Self {
            state: stream.lines().state(),
            stream,
            workload: None,
            open: None,
            request,
            capacity: DEFAULT_LOG_CAPACITY,
            seen_generation: None,
            buffer: Buffer::new(DEFAULT_LOG_CAPACITY),
            filter: Filter::new(),
            filter_text: String::new(),
            filter_error: None,
            mode: Mode::Follow,
            jump_to_end: false,
            copied: None,
            wrap: true,
            asked: api.now(),
        }
    }

    #[cfg(test)]
    /// Whether long lines wrap.
    pub(super) fn wraps(&self) -> bool {
        self.wrap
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
    /// Where the stream was in its life at the last frame.
    pub(super) fn stream_state(&self) -> StreamState {
        self.state.clone()
    }

    #[cfg(test)]
    /// Where the stream is in its life now, whatever frames were drawn.
    pub(super) fn live_stream_state(&self) -> StreamState {
        self.stream.lines().state()
    }

    /// Stops the stream and starts another for `container` and `previous`. What was held belongs
    /// to the old stream and is dropped with it.
    fn restart(&mut self, api: &Api, container: Option<String>, previous: bool) {
        self.request.container = container;
        self.request.previous = previous;
        let stream = api.stream_logs_with_capacity(self.request.clone(), self.capacity);
        self.begin(api, Source::Pod(stream));
    }

    /// Reads `source` from its start. What is on screen was the old one's.
    fn begin(&mut self, api: &Api, source: Source) {
        let look = self.buffer.look().clone();
        self.state = source.lines().state();
        self.stream = source;
        self.open = None;
        self.seen_generation = None;
        self.buffer = Buffer::new(self.capacity);
        self.buffer.set_look(look, &self.filter);
        self.mode = Mode::Follow;
        self.jump_to_end = false;
        self.copied = None;
        self.asked = api.now();
    }

    /// Takes the lines that arrived since the last frame. Skips frames where nothing changed.
    fn pull(&mut self) {
        let generation = self.stream.lines().generation();
        if self.seen_generation == Some(generation) {
            return;
        }
        self.seen_generation = Some(generation);
        // Lines and state in one read: a line and the end arriving between two reads would show
        // "Stream ended" a frame before that line.
        let LogRead {
            lines,
            dropped,
            state,
        } = self.stream.lines().read_after(self.buffer.last_seq());
        self.state = state;
        self.follow_sources();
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
        if self.workload.is_some() {
            // Pods come and go without a line.
            self.follow_sources();
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
        if !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| i.key_pressed(egui::Key::W) && i.modifiers.is_none())
        {
            self.wrap = !self.wrap;
        }
        if !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| i.key_pressed(egui::Key::J) && i.modifiers.is_none())
        {
            self.toggle_json();
        }
        let state = self.state.clone();
        let p = cx.theme.palette;
        let margin = Margin::symmetric(24, 0);
        Frame::new().inner_margin(margin).show(ui, |ui| {
            self.toolbar(ui, cx, &state);
            ui.add_space(8.0);
            self.summary(ui, &p, &state);
            ui.add_space(8.0);
        });
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, p.line),
        );
        self.workload_note(ui, cx);
        self.body(ui, cx, &state);
    }

    /// Shows JSON lines as they came, or as a message and fields.
    fn toggle_json(&mut self) {
        let mut look = self.buffer.look().clone();
        look.json = !look.json;
        self.buffer.set_look(look, &self.filter);
        self.open = None;
    }

    /// The stream's state at the left; at the right Export, Copy visible, Previous instance and
    /// the Follow and Paused segment (U15: they are part of the toolbar, not a header row).
    fn actions(&mut self, ui: &mut Ui, cx: &LogsCtx<'_>, state: &StreamState) {
        let p = cx.theme.palette;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if !self.workload_pill(ui, &p) {
                state_pill(ui, &p, state);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                widgets::button(ui, &p, "Export", false, false)
                    .on_hover_text("Export arrives later");
                let copy =
                    widgets::button(ui, &p, "Copy visible", false, self.buffer.line_count() > 0)
                        .on_hover_text("Copy the lines shown, after the filters, to the clipboard");
                if copy.clicked() {
                    let (text, count) = self.visible_text();
                    ui.ctx().copy_text(text);
                    self.copied = Some(count);
                }
                if self.workload.is_none()
                    && widgets::button(ui, &p, "Previous instance", self.request.previous, true)
                        .on_hover_text("Show the log of the container's previous run")
                        .clicked()
                {
                    let (container, previous) =
                        (self.request.container.clone(), !self.request.previous);
                    self.restart(cx.api, container, previous);
                }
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
            });
        });
    }

    /// The filter box, the level toggles and the container chips.
    fn toolbar(&mut self, ui: &mut Ui, cx: &LogsCtx<'_>, state: &StreamState) {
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
            let dots = [p.info, p.ok, p.warn, p.ink_3];
            for (index, name) in cx.containers.iter().enumerate() {
                let on = self.request.container.as_deref() == Some(name.as_str());
                let dot = dots.get(index % dots.len()).copied().unwrap_or(p.ink_3);
                if widgets::dot_chip(ui, &p, name, on, dot).clicked() && !on {
                    self.restart(cx.api, Some(name.clone()), self.request.previous);
                }
            }
            self.workload_chips(ui, cx);
            if widgets::chip(ui, &p, "JSON", self.buffer.look().json)
                .on_hover_text("Show JSON lines as a message and fields (J)")
                .clicked()
            {
                self.toggle_json();
            }
            if widgets::chip(ui, &p, "Wrap", self.wrap)
                .on_hover_text("Wrap long lines (W)")
                .clicked()
            {
                self.wrap = !self.wrap;
            }
        });
        ui.add_space(6.0);
        self.actions(ui, cx, state);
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
        let (tail, each) = match self.workload {
            Some(_) => (kubecortex_api::WORKLOAD_TAIL, " of each container"),
            None => (TAIL_LINES, ""),
        };
        let mut notes = vec![format!(
            "Started from the last {} lines{each}.",
            count(u64::from(tail))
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
        if empty && self.workload_card(ui, cx) {
            return;
        }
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
            let asked = self.asked;
            pad(ui, |ui| empty_card(ui, theme, state, (cx.context, asked)));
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
        let mut clicked = None;
        let out = if self.wrap || self.open.is_some() {
            let how = (self.wrap, self.open);
            let (out, row) = wrapped_list(ui, area, (buffer, total), how, p);
            clicked = row;
            out
        } else {
            area.show_rows(ui, ROW_HEIGHT, total, |ui, range| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                for index in range {
                    if let Some(row) = buffer.visible_row(index)
                        && draw_row(ui, p, row).clicked()
                    {
                        clicked = buffer.visible_id(index);
                    }
                }
            })
        };
        if clicked.is_some() {
            // A row is read while it stays where it is.
            self.pause();
            self.open = clicked.filter(|row| self.open != Some(*row));
        }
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
                    text.push_str(&self.buffer.look().copied(line));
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

/// The list with wrapping rows. Rows differ in height, so `show_rows` cannot be used: the scroll
/// extent is the sum of each row's estimated height, the first row in view is found by adding
/// estimates up to the viewport, and only the rows in view are laid out (rule D10).
#[expect(
    clippy::float_arithmetic,
    reason = "scroll geometry in points (rule A8)"
)]
fn wrapped_list(
    ui: &mut Ui,
    area: ScrollArea,
    (buffer, total): (&Buffer, usize),
    (wrap, open): (bool, Option<u64>),
    p: &Palette,
) -> (ScrollAreaOutput<()>, Option<u64>) {
    let width = ui.available_width();
    let glyph = rows::glyph_width(ui);
    let mut clicked = None;
    // The row that is opened, and its JSON over several lines.
    let opened = open.and_then(|id| {
        let index = buffer.visible_index(id)?;
        let text = kubecortex_core::pretty_json(buffer.visible_row(index)?.json()?);
        Some((index, text))
    });
    let height_of = |index: usize| {
        let under = opened.as_ref().filter(|(at, _)| *at == index);
        let under = under.map_or(0.0, |(_, text)| {
            let lines = u16::try_from(text.lines().count()).unwrap_or(u16::MAX);
            f32::from(lines) * rows::LINE_HEIGHT + 24.0
        });
        under
            + buffer.visible_row(index).map_or(ROW_HEIGHT, |row| {
                if !wrap {
                    return ROW_HEIGHT;
                }
                let lines = rows::estimated_lines(row, width, glyph);
                f32::from(u16::try_from(lines).unwrap_or(u16::MAX)) * rows::LINE_HEIGHT
                    + (ROW_HEIGHT - rows::LINE_HEIGHT)
            })
    };
    let out = area.show_viewport(ui, |ui, viewport| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        // One pass: the total height, and where the first row in view starts.
        let (mut y, mut first, mut first_y) = (0.0_f32, None, 0.0_f32);
        for index in 0..total {
            let h = height_of(index);
            if first.is_none() && y + h > viewport.min.y {
                first = Some(index);
                first_y = y;
            }
            y += h;
        }
        let sum = y;
        let start = first.unwrap_or(total);
        ui.add_space(first_y);
        let (mut drawn_to, mut estimated_to) = (first_y, first_y);
        for index in start..total {
            if drawn_to > viewport.max.y {
                break;
            }
            estimated_to += height_of(index);
            if let Some(row) = buffer.visible_row(index) {
                let from = ui.cursor().top();
                let response = if wrap {
                    rows::draw_wrapped_row(ui, p, row)
                } else {
                    draw_row(ui, p, row)
                };
                if response.clicked() {
                    clicked = buffer.visible_id(index);
                }
                if let Some((_, text)) = opened.as_ref().filter(|(at, _)| *at == index) {
                    rows::draw_open(ui, p, text);
                }
                drawn_to += ui.cursor().top() - from;
            }
        }
        ui.add_space((sum - estimated_to).max(0.0));
    });
    (out, clicked)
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

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_detail;
#[cfg(test)]
mod tests_race;
#[cfg(test)]
mod tests_w18;
