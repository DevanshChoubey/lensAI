//! Skeleton shimmer (Wave 18, `docs/plans/wave-18.md`): how the app draws a view that has had no
//! answer yet. One shared module for every screen.
//!
//! - Bars only (rule A1): a skeleton never holds a name, a number, a status colour or a chart
//!   line, and it appears only where nothing has been read. A view that has data keeps it.
//! - One crest ([`crest`]) sweeps all of them: its position is a pure function of one injected
//!   clock and the screen position, so every bar shows one continuous line.
//! - [`label`] says what is being read and for how long: hidden for the first 2 s (its line is
//!   reserved so nothing jumps), shown after, amber from [`SLOW_CONNECT`].
//! - [`begin_frame`] stores the frame's clock and motion choice in the egui context (as
//!   `table::set_density` does for density); every part reads them from there. A part that is
//!   drawn asks for the next repaint ([`note_visible`]); a frame with no skeleton asks for none.

pub(crate) mod crest;
mod shapes;

#[expect(
    unused_imports,
    reason = "chart skeletons come after Prometheus phase 2 (docs/plans/wave-18.md)"
)]
pub(crate) use shapes::area;
pub(crate) use shapes::{
    Tone as BarTone, bar, bar_in, cell, cell_shape, lines, log_lines, number, pill, ring,
};

use crate::shell::SLOW_CONNECT;
use crate::theme::Theme;
use egui::{Context, Id, Rect, RichText, Sense, Ui, WidgetInfo, WidgetType, vec2};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The label stays hidden for this long, so a read that answers at once never flashes it.
pub(crate) const LABEL_AFTER: Duration = Duration::from_secs(2);
/// The crest repaints at about 30 fps.
pub(crate) const FULL_REPAINT: Duration = Duration::from_millis(33);
/// The reduced pulse repaints at 10 fps.
pub(crate) const PULSE_REPAINT: Duration = Duration::from_millis(100);
/// The height reserved for the label's line.
const LABEL_HEIGHT: f32 = 18.0;

/// What the placeholders do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motion {
    /// The crest sweeps.
    Full,
    /// Reduce motion: no sweep, a slow opacity pulse.
    Pulse,
}

/// The state of one frame, kept in the egui context.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Env {
    /// The injected clock's time (rule C6).
    pub now: SystemTime,
    /// Sweep or pulse.
    pub motion: Motion,
    /// The repaint a skeleton drawn this frame asked for; `None` while none was drawn.
    pub repaint: Option<Duration>,
}

impl Default for Env {
    fn default() -> Self {
        Self {
            now: UNIX_EPOCH,
            motion: Motion::Full,
            repaint: None,
        }
    }
}

fn env_id() -> Id {
    Id::new("skeleton-env")
}

/// Starts a frame: stores the clock and whether motion is reduced, and forgets the last frame's
/// repaint request. Called once per frame by the shell.
pub(crate) fn begin_frame(ctx: &Context, now: SystemTime, reduced: bool) {
    let env = Env {
        now,
        motion: if reduced { Motion::Pulse } else { Motion::Full },
        repaint: None,
    };
    ctx.data_mut(|d| d.insert_temp(env_id(), env));
}

/// This frame's state; the default (epoch, full motion) before [`begin_frame`] ran.
pub(crate) fn env(ctx: &Context) -> Env {
    ctx.data(|d| d.get_temp::<Env>(env_id()))
        .unwrap_or_default()
}

/// The repaint delay a skeleton asked for this frame, `None` when none was drawn (and so none
/// was requested). For tests and for the app's own checks.
#[cfg(test)]
pub(crate) fn requested_repaint(ctx: &Context) -> Option<Duration> {
    env(ctx).repaint
}

/// Marks that a skeleton is visible this frame and asks for the next repaint: 33 ms in full
/// motion, 100 ms in the pulse. Asked once per frame, whatever the number of bars.
pub(crate) fn note_visible(ctx: &Context) {
    let mut current = env(ctx);
    if current.repaint.is_some() {
        return;
    }
    let delay = match current.motion {
        Motion::Full => FULL_REPAINT,
        Motion::Pulse => PULSE_REPAINT,
    };
    current.repaint = Some(delay);
    ctx.data_mut(|d| d.insert_temp(env_id(), current));
    ctx.request_repaint_after(delay);
}

/// The operating system's reduce-motion setting, where the platform reports it. egui 0.36,
/// egui-winit 0.36 and winit 0.30 report none, on any platform (`docs/plans/wave-18.md`, "Follow
/// system, per platform"), so this is always `None`: Follow system then behaves as Full motion
/// and Settings says so.
pub(crate) fn system_reduce_motion() -> Option<bool> {
    None
}

/// What the label says and how it looks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LabelState {
    /// Under 2 s: the line is reserved and nothing is shown.
    Hidden,
    /// Shown, in the quiet colour: "Reading pods from lab… 4 s".
    Reading {
        /// Whole seconds waited.
        seconds: u64,
    },
    /// From [`SLOW_CONNECT`]: amber, with the slow note.
    Slow {
        /// Whole seconds waited.
        seconds: u64,
    },
}

/// The label's state after `elapsed` (pure).
pub(crate) fn label_state(elapsed: Duration) -> LabelState {
    let seconds = elapsed.as_secs();
    if elapsed >= SLOW_CONNECT {
        LabelState::Slow { seconds }
    } else if elapsed >= LABEL_AFTER {
        LabelState::Reading { seconds }
    } else {
        LabelState::Hidden
    }
}

/// The label's words, or `None` while it is hidden: "Reading pods from lab… 4 s", and from 15 s
/// "…. No answer from the API server yet" (the wording the freshness line already uses).
pub(crate) fn label_text(what: &str, from: &str, state: &LabelState) -> Option<String> {
    match state {
        LabelState::Hidden => None,
        LabelState::Reading { seconds } => {
            Some(format!("Reading {what} from {from}\u{2026} {seconds} s"))
        }
        LabelState::Slow { seconds } => Some(format!(
            "Reading {what} from {from}\u{2026} {seconds} s. No answer from the API server yet"
        )),
    }
}

/// One loading region: what is being read, from where, and since when.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Region<'a> {
    /// What is being read, in the label's words: "pods", "the pod".
    pub what: &'a str,
    /// Where from: the context's name, or "Helm storage".
    pub from: &'a str,
    /// When the request started, if the screen knows; otherwise the first frame this region was
    /// drawn counts.
    pub since: Option<SystemTime>,
}

impl Region<'_> {
    /// The region's accessible name, there from the first frame (the label is not).
    pub(crate) fn name(&self) -> String {
        format!("Loading {} from {}", self.what, self.from)
    }

    /// How long it has been loading, by the injected clock.
    fn elapsed(&self, ctx: &Context) -> Duration {
        let now = env(ctx).now;
        let started = self.since.unwrap_or_else(|| first_seen(ctx, self, now));
        now.duration_since(started).unwrap_or(Duration::ZERO)
    }
}

/// The first frame a region without a known start was drawn in; forgotten when it stops being
/// drawn for a few passes, so a later load starts at 0 again.
fn first_seen(ctx: &Context, region: &Region<'_>, now: SystemTime) -> SystemTime {
    let id = Id::new(("skeleton-first-seen", region.what, region.from));
    let pass = ctx.cumulative_pass_nr();
    let (started, _) = ctx
        .data(|d| d.get_temp::<(SystemTime, u64)>(id))
        .filter(|(_, last)| pass.saturating_sub(*last) <= 3)
        .unwrap_or((now, pass));
    ctx.data_mut(|d| d.insert_temp(id, (started, pass)));
    started
}

/// Draws the label's line (always reserved), and the text when it is due. The line is a node only while
/// the label shows; [`name_region`] names the region from the first frame.
pub(crate) fn label(ui: &mut Ui, theme: &Theme, region: &Region<'_>) -> LabelState {
    let ctx = ui.ctx().clone();
    let state = label_state(region.elapsed(&ctx));
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), LABEL_HEIGHT), Sense::hover());
    let text = label_text(region.what, region.from, &state);
    if let Some(text) = text {
        // Before the label is due, the region's own node carries the name ([`name_region`]).
        let name = text.clone();
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &name));
        let p = &theme.palette;
        let (dot, ink) = match state {
            LabelState::Slow { .. } => (p.warn, p.warn),
            LabelState::Hidden | LabelState::Reading { .. } => {
                (p.accent.gamma_multiply(0.55), p.ink_3)
            }
        };
        ui.painter()
            .circle_filled(rect.left_center() + vec2(3.0, 0.0), 3.0, dot);
        let font = egui::FontId::proportional(12.0);
        ui.painter().text(
            rect.left_center() + vec2(13.0, 0.0),
            egui::Align2::LEFT_CENTER,
            text,
            font,
            ink,
        );
    }
    note_visible(&ctx);
    state
}

/// Names a drawn region for assistive technology: a status node with the region's name, over
/// `rect`. Hover only, so it never takes a click from what is under it.
pub(crate) fn name_region(ui: &Ui, rect: Rect, region: &Region<'_>) {
    let id = ui.id().with(("skeleton-region", region.what, region.from));
    let response = ui.interact(rect, id, Sense::hover());
    let name = region.name();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &name));
}

/// A loading region of text lines: the label, then `count` bars like lines of text (`indent` for
/// code), named as the region. `since` is when the read started, if the screen knows.
pub(crate) fn block(
    ui: &mut Ui,
    theme: &Theme,
    region: &Region<'_>,
    (count, indent): (usize, bool),
) {
    let top = ui.cursor().min;
    label(ui, theme, region);
    ui.add_space(8.0);
    lines(ui, count, indent, 0);
    let rect = Rect::from_min_max(top, ui.cursor().min.max(top + vec2(1.0, 1.0)));
    name_region(ui, rect, region);
}

/// A small caption in the quiet colour, for the part of a skeleton that is the screen's own words.
pub(crate) fn caption(ui: &mut Ui, theme: &Theme, words: &str) {
    ui.label(RichText::new(words).size(12.0).color(theme.palette.ink_3));
}

/// The crest on the header's freshness edge while it is connecting or reading again (owner
/// decision 2): a quiet line segment drawn over the dashed edge from `left` to `right` at `y`,
/// from the same screen-space function as every bar. In the reduced mode the whole line breathes
/// with the slow pulse instead (owner decision 3), and asks for the pulse's repaints.
#[expect(
    clippy::float_arithmetic,
    reason = "points on the screen for the crest (rule A8)"
)]
pub(crate) fn edge_sweep(ui: &Ui, left: f32, right: f32, y: f32) {
    let environment = env(ui.ctx());
    let tokens = crest::Tokens::of(ui.visuals().dark_mode);
    if environment.motion == Motion::Pulse {
        // Reduced motion: the whole edge breathes with the placeholders (owner decision 3),
        // drawn as one line, no crest travels along it.
        ui.painter().rect_filled(
            Rect::from_min_max(egui::pos2(left, y - 1.0), egui::pos2(right, y + 1.0)),
            0.0,
            crest::edge_pulse(environment.now, &tokens),
        );
        note_visible(ui.ctx());
        return;
    }
    let screen = ui.ctx().content_rect();
    let phase = crest::phase(environment.now);
    let step = 3.0_f32;
    let mut x = left;
    while x < right {
        let t = crest::gradient_t(egui::pos2(x + step / 2.0, y), screen, phase);
        let colour = crest::edge_color(t, &tokens);
        if colour != egui::Color32::TRANSPARENT {
            let width = step.min(right - x);
            ui.painter().rect_filled(
                Rect::from_min_size(egui::pos2(x, y - 1.0), vec2(width, 2.0)),
                0.0,
                colour,
            );
        }
        x += step;
    }
    note_visible(ui.ctx());
}

#[cfg(test)]
mod tests;
