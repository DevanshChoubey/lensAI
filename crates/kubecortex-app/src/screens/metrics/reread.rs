//! The charts of a Metrics tab while the same range is read again (Wave 18,
//! `design/mock/NOTES.md` decisions 10 and 11, `w18Reread` in the mock): the drawn charts stay as
//! they were, and one marker under the History header says a read is in flight and how old the
//! shown data is. If the re-read is lost the charts still stay, under a notice that says so.

use crate::screens::assistant::{NoticeTone, notice};
use crate::screens::settings::widgets::{self, Tone};
use crate::shell::{ClockZone, SLOW_CONNECT, format_hms};
use crate::theme::{self, Theme};
use egui::text::LayoutJob;
use egui::{FontFamily, FontId, Rect, Sense, TextFormat, Ui, WidgetInfo, WidgetType, vec2};
use std::time::{Duration, SystemTime};

/// The marker region's accessible name.
const REGION: &str = "Reading history again";
/// The line under the marker.
const KEPT: &str = "Charts stay as last read until the new answer arrives.";

/// What the marker needs.
pub(crate) struct Rereading<'a> {
    /// The theme.
    pub(crate) theme: &'a Theme,
    /// The zone the read time is shown in.
    pub(crate) zone: ClockZone,
    /// The frame's time, by the injected clock.
    pub(crate) now: SystemTime,
    /// When the data on screen was read.
    pub(crate) read_at: SystemTime,
    /// When the re-read was asked; the count runs from here.
    pub(crate) since: SystemTime,
}

/// The marker's words: the lead, the plain tail and, from [`SLOW_CONNECT`], the slow note.
pub(crate) fn marker_words(
    read_at: SystemTime,
    zone: ClockZone,
    waited: Duration,
) -> (String, String, Option<&'static str>) {
    (
        "Reading again".to_owned(),
        format!(
            " \u{b7} history as read at {} \u{b7} {} s",
            format_hms(read_at, zone),
            waited.as_secs()
        ),
        (waited >= SLOW_CONNECT).then_some(". No answer from the API server yet"),
    )
}

/// Draws the marker under the range picker, and asks for a repaint about once a second (the
/// count moves with the clock, not with data).
pub(crate) fn marker(ui: &mut Ui, again: &Rereading<'_>) {
    let waited = again.now.duration_since(again.since).unwrap_or_default();
    let (lead, tail, slow) = marker_words(again.read_at, again.zone, waited);
    let p = &again.theme.palette;
    let tone = if slow.is_some() { p.warn } else { p.ink_3 };
    let body = FontId::new(12.0, FontFamily::Proportional);
    let mut job = LayoutJob::default();
    job.append(
        &lead,
        0.0,
        TextFormat::simple(theme::semibold_font(12.0), tone),
    );
    job.append(&tail, 0.0, TextFormat::simple(body.clone(), p.ink_3));
    if let Some(note) = slow {
        job.append(note, 0.0, TextFormat::simple(body.clone(), p.warn));
    }
    let top = ui.cursor().min;
    ui.spacing_mut().item_spacing.y = 3.0;
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(vec2(8.0, 12.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.0, tone);
        ui.label(job);
    });
    ui.label(egui::RichText::new(KEPT).size(12.0).color(p.ink_3));
    let rect = Rect::from_min_max(top, ui.cursor().min.max(top + vec2(1.0, 1.0)));
    let region = ui.interact(rect, ui.id().with("reread-region"), Sense::hover());
    region.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, REGION));
    ui.add_space(10.0);
    ui.ctx().request_repaint_after(Duration::from_secs(1));
}

/// The notice for a re-read that was lost, above the charts as they were read. True when its
/// Read again was pressed.
pub(crate) fn lost(ui: &mut Ui, theme: &Theme, zone: ClockZone, read_at: SystemTime) -> bool {
    let mut again = false;
    notice(
        ui,
        theme,
        NoticeTone::Bad,
        "History was not read again",
        &format!(
            "The request stopped before Prometheus answered. The charts below are as read at {}, not now.",
            format_hms(read_at, zone)
        ),
        |ui| {
            again = widgets::button(ui, theme, "Read again", None, Tone::Plain, None).clicked();
        },
    );
    ui.add_space(10.0);
    again
}
