//! The crest ("the tide", Wave 18): the one soft diagonal band that sweeps every skeleton, as a
//! pure function of the clock and a screen position.
//!
//! It is the mock's `.sk` gradient: `linear-gradient(105deg, ...)` over a box 300vw wide and
//! 100vh tall, painted with `background-attachment: fixed` and moved by one root variable, so
//! every skeleton shows the same continuous line. The stops are the mock's (47.4 %, 49.1 %,
//! 49.8 %, 50.3 %, 51.1 %). Nothing here reads a clock: the caller passes `now`.
#![expect(
    clippy::float_arithmetic,
    reason = "animation and gradient geometry, display only (rule A8)"
)]

use egui::{Color32, Pos2, Rect};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// One sweep takes 1.4 s: about 0.7 s crossing the window, about 0.7 s off screen.
pub(crate) const PERIOD_MS: u128 = 1400;
/// The reduced pulse takes 2.8 s from dim to bright and back.
pub(crate) const PULSE_MS: u128 = 2800;
/// The gradient's angle, in degrees clockwise from "up" (CSS).
const ANGLE_DEGREES: f32 = 105.0;
/// The gradient box is this many window widths wide (`300vw`).
const BOX_WIDTHS: f32 = 3.0;

/// The crest's position, 0 to 1 over one period: the mock's `--shx`.
pub(crate) fn phase(now: SystemTime) -> f32 {
    fraction(now, PERIOD_MS)
}

/// How opaque the placeholders are in the reduced pulse: 0.54 to 0.94 over 2.8 s
/// (`0.74 + 0.2 cos`), the mock's `--skop`.
pub(crate) fn pulse_opacity(now: SystemTime) -> f32 {
    0.74 + 0.2 * (fraction(now, PULSE_MS) * std::f32::consts::TAU).cos()
}

/// `now` within a period of `period_ms`, as 0 to 1.
fn fraction(now: SystemTime, period_ms: u128) -> f32 {
    let ms = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis()
        % period_ms;
    // `ms` is below 2800, which an f32 holds exactly.
    #[expect(clippy::cast_precision_loss, reason = "a value below 2800")]
    let ms = ms as f32;
    #[expect(clippy::cast_precision_loss, reason = "a value below 2800")]
    let period = period_ms as f32;
    ms / period
}

/// Where `p` lies along the gradient line, 0 at its start and 1 at its end. The box is
/// `3 * width` wide and `height` tall, placed at `(phase * 2 - 2) * width` from the window's left
/// edge, and the line runs at 105 degrees (CSS: clockwise from up) through the box's centre.
pub(crate) fn gradient_t(p: Pos2, screen: Rect, phase: f32) -> f32 {
    let (w, h) = (screen.width().max(1.0), screen.height().max(1.0));
    let box_w = BOX_WIDTHS * w;
    let left = screen.left() + (phase * 2.0 - 2.0) * w;
    let centre = Pos2::new(left + box_w / 2.0, screen.top() + h / 2.0);
    let (sin, cos) = ANGLE_DEGREES.to_radians().sin_cos();
    // CSS angles run clockwise from "up"; screen y points down.
    let dir = (sin, -cos);
    let length = (box_w * sin).abs() + (h * cos).abs();
    0.5 + ((p.x - centre.x) * dir.0 + (p.y - centre.y) * dir.1) / length
}

/// The overlay colours of one theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tokens {
    /// `--sk-base`: a bar.
    pub base: Color32,
    /// `--sk-base-2`: a pill or second-tone bar.
    pub base_2: Color32,
    /// `--sk-hi`: the crest.
    pub hi: Color32,
    /// `--sk-tint`: the faint raspberry lead in front of the crest.
    pub tint: Color32,
    /// `--sk-edge`: the crest on the header's freshness edge.
    pub edge: Color32,
}

impl Tokens {
    /// The mock's `:root` values (light) and dark overrides.
    pub(crate) fn of(dark: bool) -> Self {
        if dark {
            Self {
                base: Color32::from_rgb(0x1D, 0x21, 0x28),
                base_2: Color32::from_rgb(0x23, 0x28, 0x31),
                hi: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                tint: Color32::from_rgba_unmultiplied(242, 122, 185, 41),
                edge: Color32::from_rgba_unmultiplied(242, 122, 185, 153),
            }
        } else {
            Self {
                base: Color32::from_rgb(0xE9, 0xEC, 0xF0),
                base_2: Color32::from_rgb(0xE1, 0xE5, 0xEA),
                hi: Color32::from_rgb(0xF4, 0xF5, 0xF8),
                tint: Color32::from_rgba_unmultiplied(176, 35, 108, 41),
                edge: Color32::from_rgba_unmultiplied(176, 35, 108, 140),
            }
        }
    }
}

/// The part of the gradient that is not transparent: `t` below this has no crest.
pub(crate) const CREST_START: f32 = 0.474;
/// `t` above this has no crest.
pub(crate) const CREST_END: f32 = 0.511;

/// One colour stop, premultiplied, as `[r, g, b, a]`.
type Stop = (f32, [f32; 4]);

fn premultiplied(colour: Color32) -> [f32; 4] {
    let [red, green, blue, alpha] = colour.to_array();
    [
        f32::from(red),
        f32::from(green),
        f32::from(blue),
        f32::from(alpha),
    ]
}

/// Linear interpolation between stops, in premultiplied space (as CSS does).
fn along(stops: &[Stop], t: f32) -> Color32 {
    let mut out = [0.0_f32; 4];
    let first = stops.first();
    let last = stops.last();
    if let (Some(first), Some(last)) = (first, last) {
        if t <= first.0 {
            out = first.1;
        } else if t >= last.0 {
            out = last.1;
        } else {
            for pair in stops.windows(2) {
                if let [(t0, c0), (t1, c1)] = pair
                    && t >= *t0
                    && t <= *t1
                {
                    let f = (t - t0) / (t1 - t0);
                    for (i, slot) in out.iter_mut().enumerate() {
                        let a = c0.get(i).copied().unwrap_or(0.0);
                        let b = c1.get(i).copied().unwrap_or(0.0);
                        *slot = a + (b - a) * f;
                    }
                    break;
                }
            }
        }
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "components are clamped to 0..=255 first"
    )]
    let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(byte(out[0]), byte(out[1]), byte(out[2]), byte(out[3]))
}

/// The overlay colour (premultiplied; transparent off the crest) at gradient position `t`: the
/// mock's `transparent 47.4%, tint 49.1%, hi 49.8%, hi 50.3%, transparent 51.1%`.
pub(crate) fn crest_color(t: f32, tokens: &Tokens) -> Color32 {
    let clear = [0.0; 4];
    along(
        &[
            (CREST_START, clear),
            (0.491, premultiplied(tokens.tint)),
            (0.498, premultiplied(tokens.hi)),
            (0.503, premultiplied(tokens.hi)),
            (CREST_END, clear),
        ],
        t,
    )
}

/// The header's freshness edge in the reduced pulse: the edge colour at the pulse's opacity.
pub(crate) fn edge_pulse(now: SystemTime, tokens: &Tokens) -> Color32 {
    tokens.edge.gamma_multiply(pulse_opacity(now))
}

/// The crest on the header's freshness edge: `transparent 47%, edge 49.7%, edge 50.3%,
/// transparent 52%` (a quiet line that carries the same crest).
pub(crate) fn edge_color(t: f32, tokens: &Tokens) -> Color32 {
    let clear = [0.0; 4];
    along(
        &[
            (0.47, clear),
            (0.497, premultiplied(tokens.edge)),
            (0.503, premultiplied(tokens.edge)),
            (0.52, clear),
        ],
        t,
    )
}

#[cfg(test)]
/// The crest's colour at the screen point `p` for the clock `now`: the one value every skeleton
/// asks, so the sweep is one continuous line through all of them.
pub(crate) fn crest_at(p: Pos2, screen: Rect, now: SystemTime, tokens: &Tokens) -> Color32 {
    crest_color(gradient_t(p, screen, phase(now)), tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 500.0))
    }

    /// 1.4 s periods: `at(ms)` is `ms` after the epoch.
    fn at(ms: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(ms)
    }

    // provenance for this module: derived from design/mock/index.html "W18 skeleton shimmer":
    // `.sk` is `linear-gradient(105deg, ..., transparent 47.4%, tint 49.1%, hi 49.8%, hi 50.3%,
    // transparent 51.1%)` with `background-size:300vw 100vh`, `background-attachment:fixed` and
    // `background-position:calc((var(--shx) * 200 - 200) * 1vw) 0`; `--shx` is the clock modulo
    // 1400 ms over 1400 ms (`w18Tick`). The numbers below are worked by hand from those.

    #[test]
    fn the_phase_is_the_clock_modulo_the_period() {
        assert!((phase(at(0))).abs() < 1e-6);
        assert!((phase(at(700)) - 0.5).abs() < 1e-6);
        // 1400 ms later is the same place.
        assert!((phase(at(1400 + 350)) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn the_centre_of_the_box_lies_on_the_crest() {
        // phase 0.5: the box starts at (0.5 * 2 - 2) * 1000 = -1000, is 3000 wide, so its
        // centre is x = 500; vertically it is 250. A centre point is at t = 0.5.
        let t = gradient_t(Pos2::new(500.0, 250.0), screen(), 0.5);
        assert!((t - 0.5).abs() < 1e-6, "{t}");
        let tokens = Tokens::of(false);
        assert_eq!(crest_color(t, &tokens), tokens.hi);
    }

    #[test]
    fn a_point_a_hundredth_of_the_line_behind_the_crest_gets_the_tint() {
        // The line is 3000 * sin(105deg) + 500 * |cos(105deg)| = 3000 * 0.96593 + 500 * 0.25882
        // = 2897.78 + 129.41 = 3027.19 long. t = 0.491 is 0.009 * 3027.19 = 27.24 before the
        // centre along (sin 105deg, -cos 105deg) = (0.96593, 0.25882).
        let p = Pos2::new(500.0 - 27.24 * 0.96593, 250.0 - 27.24 * 0.25882);
        let t = gradient_t(p, screen(), 0.5);
        assert!((t - 0.491).abs() < 1e-4, "{t}");
        let tokens = Tokens::of(false);
        // The tint is the stop at 49.1 %: rgba(176, 35, 108, .16), alpha 41 of 255.
        assert_eq!(
            crest_color(t, &tokens),
            Color32::from_rgba_unmultiplied(176, 35, 108, 41)
        );
    }

    #[test]
    fn far_from_the_crest_there_is_nothing() {
        let tokens = Tokens::of(false);
        let t = gradient_t(Pos2::new(0.0, 250.0), screen(), 0.5);
        // dot = -500 * 0.96593 = -482.97; 0.5 - 482.97 / 3027.19 = 0.3405.
        assert!((t - 0.3405).abs() < 1e-3, "{t}");
        assert_eq!(crest_color(t, &tokens), Color32::TRANSPARENT);
        assert_eq!(crest_color(0.9, &tokens), Color32::TRANSPARENT);
    }

    #[test]
    fn every_skeleton_asks_the_same_screen_space_function() {
        // Two skeletons at different places (a sidebar pill and a table bar) at the same clock
        // agree with the one function: the same screen point gets the same colour, whoever asks,
        // and points on the crest's own line (the perpendicular of the gradient direction, so
        // 15 degrees off vertical) get the same position along it.
        let tokens = Tokens::of(false);
        let now = at(10_000 + 637);
        let a = crest_at(Pos2::new(120.0, 80.0), screen(), now, &tokens);
        let b = crest_at(Pos2::new(120.0, 80.0), screen(), now, &tokens);
        assert_eq!(a, b);
        let p = Pos2::new(430.0, 100.0);
        let along_line = Pos2::new(p.x - 0.25882 * 100.0, p.y + 0.96593 * 100.0);
        let ph = phase(now);
        assert!((gradient_t(p, screen(), ph) - gradient_t(along_line, screen(), ph)).abs() < 1e-4);
    }

    #[test]
    fn the_crest_crosses_the_window_in_half_a_period() {
        // The crest centre (t = 0.5) on the window's middle line is at x = (2 * phase - 0.5) *
        // width (hand-derived above): at the window's left edge when phase = 0.25, at its right
        // edge when phase = 0.75. Half a period, 0.7 s of a 1.4 s sweep.
        let tokens = Tokens::of(false);
        let y = 250.0;
        let left = crest_color(gradient_t(Pos2::new(0.0, y), screen(), 0.25), &tokens);
        let right = crest_color(gradient_t(Pos2::new(1000.0, y), screen(), 0.75), &tokens);
        assert_eq!(left, tokens.hi);
        assert_eq!(right, tokens.hi);
        // Just before the sweep enters and after it leaves, the window shows no crest.
        assert_eq!(
            crest_color(gradient_t(Pos2::new(500.0, y), screen(), 0.05), &tokens),
            Color32::TRANSPARENT
        );
        assert_eq!(
            crest_color(gradient_t(Pos2::new(500.0, y), screen(), 0.95), &tokens),
            Color32::TRANSPARENT
        );
    }

    #[test]
    fn the_pulse_runs_between_054_and_094() {
        // 0.74 + 0.2 cos(2 pi x): 0.94 at x = 0, 0.54 at x = 0.5 (1400 ms into 2800 ms).
        assert!((pulse_opacity(at(0)) - 0.94).abs() < 1e-5);
        assert!((pulse_opacity(at(1400)) - 0.54).abs() < 1e-5);
        assert!((pulse_opacity(at(2800)) - 0.94).abs() < 1e-5);
    }
}
