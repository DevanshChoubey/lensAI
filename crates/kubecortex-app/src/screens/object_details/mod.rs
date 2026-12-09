//! Everything an object has, as folding sections under its pane's facts (Wave 25, `s25` in
//! `design/mock/index.html`). `kubecortex-api` works the sections out (rule C5); this reads them for
//! the object on show and draws them, the same in every pane. A section the user opens or closes
//! stays so on the next object, until the app quits (owner decision 2026-12-05).

mod parts;
mod pods;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_layout;
#[cfg(test)]
mod tests_more;
#[cfg(test)]
mod tests_path;

use super::pill::PillTone;
use crate::shell::{ClockZone, ContentCtx};
use crate::skeleton;
use crate::theme::{self, Palette, Theme};
use egui::{
    Color32, FontId, Frame, Id, Label, Margin, Rect, RichText, Sense, Stroke, Ui, WidgetInfo,
    WidgetType, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use egui_phosphor::regular::{CARET_DOWN, CARET_RIGHT};
use kubecortex_api::{Api, Ticket, TicketPoll};
use kubecortex_core::{
    ContextId, CustomRef, DetailsPart, DetailsSection, DetailsTarget, Freshness, ObjectDetails,
    QueryResult, Tone, age_since,
};
pub(super) use parts::key_width;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

/// How long a read stays on screen before it is read again, while its pane is open.
const READ_AGAIN: Duration = Duration::from_secs(30);

/// The section with a pod's containers.
const CONTAINERS: &str = "Containers";

/// The details of the object on show.
struct Reader {
    target: DetailsTarget,
    asked: SystemTime,
    ticket: Option<Ticket<QueryResult<ObjectDetails>>>,
    /// The latest answer, kept while the next read runs.
    answer: Option<Arc<QueryResult<ObjectDetails>>>,
    lost: bool,
}

/// What is known of an object's details.
#[derive(Debug, Clone)]
pub(super) enum Read {
    /// Nothing yet.
    Reading,
    /// The read stopped before it answered.
    Lost,
    /// The answer.
    Done(Arc<QueryResult<ObjectDetails>>),
}

impl Read {
    /// The details, when they were read.
    pub(super) fn value(&self) -> Option<&ObjectDetails> {
        match self {
            Self::Done(result) => match result.as_ref() {
                QueryResult::Value(snapshot) => Some(&snapshot.value),
                QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
            },
            Self::Reading | Self::Lost => None,
        }
    }

    /// Whether the details have a section with this title, which an older one then repeats.
    pub(super) fn has(&self, title: &str) -> bool {
        self.value()
            .is_some_and(|d| d.sections.iter().any(|s| s.title == title))
    }
}

type Slot = Arc<Mutex<Option<Reader>>>;

fn slot(ctx: &egui::Context) -> Slot {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Slot>(Id::new("object-details"))
            .clone()
    })
}

/// Reads `target` again on the next frame (a pane's Refresh button).
pub(crate) fn read_again(ctx: &egui::Context) {
    if let Some(reader) = slot(ctx)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        reader.asked = SystemTime::UNIX_EPOCH;
    }
}

/// What is known of `target`; starts the read when it is another object or an old one.
pub(super) fn read(
    ctx: &egui::Context,
    api: &Api,
    now: SystemTime,
    target: impl Into<DetailsTarget>,
) -> Read {
    let target = target.into();
    let slot = slot(ctx);
    let mut held = slot.lock().unwrap_or_else(PoisonError::into_inner);
    let same = held.take().filter(|reader| reader.target == target);
    let mut reader = same.unwrap_or_else(|| Reader {
        target: target.clone(),
        asked: SystemTime::UNIX_EPOCH,
        ticket: None,
        answer: None,
        lost: false,
    });
    let old = now
        .duration_since(reader.asked)
        .is_ok_and(|age| age >= READ_AGAIN);
    if reader.ticket.is_none() && old {
        reader.ticket = Some(api.object_details(&target));
        reader.asked = now;
    }
    if let Some(ticket) = reader.ticket.as_mut() {
        match ticket.poll() {
            TicketPoll::Ready(answer) => {
                reader.answer = Some(Arc::new(answer));
                reader.lost = false;
                reader.ticket = None;
            }
            TicketPoll::Pending => {}
            TicketPoll::Lost => {
                // What was read before is not shown as if it were current.
                reader.answer = None;
                reader.lost = true;
                reader.ticket = None;
            }
        }
    }
    let read = match (&reader.answer, reader.lost) {
        (Some(answer), _) => Read::Done(Arc::clone(answer)),
        (None, true) => Read::Lost,
        (None, false) => Read::Reading,
    };
    *held = Some(reader);
    read
}

/// Draws the details in a pane with the shell's context.
pub(super) fn show_in(ui: &mut Ui, ctx: &ContentCtx<'_>, context: &ContextId, read: &Read) {
    show_without(ui, ctx, (context, read), &[]);
}

/// The same, without the sections titled in `skip`, which the pane draws itself.
pub(super) fn show_without(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    (context, read): (&ContextId, &Read),
    skip: &[&str],
) {
    show(ui, look_of(ctx, context, skip), 16, read);
}

/// Draws a pod's details in its own pane, which draws the containers, with their logs
/// ([`container`]).
pub(super) fn show_pod(
    ui: &mut Ui,
    theme: &Theme,
    (now, zone): (SystemTime, ClockZone),
    (context, read): (&ContextId, &Read),
) {
    let look = Look {
        theme,
        now,
        zone,
        context,
        skip: &[CONTAINERS],
        code: false,
    };
    show(ui, look, 0, read);
}

fn look_of<'a>(ctx: &'a ContentCtx<'_>, context: &'a ContextId, skip: &'a [&'a str]) -> Look<'a> {
    Look {
        theme: &ctx.theme,
        now: ctx.view.now,
        zone: ctx.view.zone,
        context,
        skip,
        code: false,
    }
}

/// Reads and draws the details of an object of a custom kind at the end of its pane.
pub(super) fn show_custom(ui: &mut Ui, ctx: &ContentCtx<'_>, api: &Api, of: CustomRef) {
    let context = of.context.clone();
    let read = read(ui.ctx(), api, ctx.view.now, DetailsTarget::Custom(of));
    show_in(ui, ctx, &context, &read);
}

/// Draws details that came with another read.
pub(super) fn show_sections(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    context: &ContextId,
    details: &ObjectDetails,
) {
    value(ui, look_of(ctx, context, &[]), 16, (details, None));
}

/// Draws what the spec says of one of a pod's containers.
pub(super) fn container(
    ui: &mut Ui,
    theme: &Theme,
    (now, zone): (SystemTime, ClockZone),
    (context, read): (&ContextId, &Read),
    name: &str,
) {
    let look = Look {
        theme,
        now,
        zone,
        context,
        skip: &[],
        code: true,
    };
    let sections = read.value().map_or(&[][..], |d| &d.sections);
    for part in sections
        .iter()
        .filter(|s| s.title == CONTAINERS)
        .flat_map(|s| &s.parts)
    {
        if let DetailsPart::Container(spec) = part
            && spec.name == name
        {
            parts::show(ui, look, &spec.parts);
        }
    }
}

/// What the parts need to draw themselves.
#[derive(Clone, Copy)]
struct Look<'a> {
    theme: &'a Theme,
    now: SystemTime,
    zone: ClockZone,
    /// The context of the object on show.
    context: &'a ContextId,
    /// Titles of the sections the pane draws itself.
    skip: &'a [&'a str],
    /// Inside a container, where keys are code.
    code: bool,
}

/// Draws an object's details, or why there are none. `margin` is the room either side of the
/// text.
fn show(ui: &mut Ui, look: Look<'_>, margin: i8, read: &Read) {
    let theme = look.theme;
    let reason = match read {
        Read::Reading => return reading(ui, look, margin),
        Read::Lost => "The read stopped before it answered.".to_owned(),
        Read::Done(result) => match result.as_ref() {
            QueryResult::Value(snapshot) => {
                let at = match snapshot.freshness {
                    Freshness::Snapshot { at } => Some(at),
                    Freshness::Live | Freshness::Stale { .. } => None,
                };
                return value(ui, look, margin, (&snapshot.value, at));
            }
            QueryResult::Unsupported { reason } => reason.clone(),
            QueryResult::Error(error) if error.message.is_empty() => "The read failed.".to_owned(),
            QueryResult::Error(error) => error.message.clone(),
        },
    };
    Frame::new()
        .inner_margin(Margin::symmetric(margin, 14))
        .show(ui, |ui| {
            let title = "Labels, settings and the rest could not be read";
            super::states::warn_banner(ui, theme, title, |ui| {
                ui.add(Label::new(RichText::new(reason).color(theme.palette.ink)).wrap());
            });
        });
}

fn value(
    ui: &mut Ui,
    look: Look<'_>,
    margin: i8,
    (details, at): (&ObjectDetails, Option<SystemTime>),
) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let here = |s: &&DetailsSection| !look.skip.contains(&s.title.as_str());
        for (index, section) in details.sections.iter().filter(here).enumerate() {
            ui.push_id(index, |ui| fold(ui, look, margin, section, false));
        }
        let mut words = Vec::new();
        if !details.not_set.is_empty() {
            words.push(format!("Not set: {}.", details.not_set.join(", ")));
        }
        words.extend(at.map(|at| format!("Read {} ago.", age_since(at, look.now))));
        line(ui, look.theme, margin, &words.join(" "));
    });
}

fn line(ui: &mut Ui, theme: &Theme, margin: i8, words: &str) {
    Frame::new()
        .inner_margin(Margin::symmetric(margin, 14))
        .show(ui, |ui| {
            let text = RichText::new(words).size(12.0).color(theme.palette.ink_3);
            ui.add(Label::new(text).wrap());
        });
}

/// The skeleton's section rows: the share of the row its title and its gist take (none on some), as
/// in the approved mock's "Still reading" state (`put25`).
const SKELETON_ROWS: [(f32, f32); 5] = [
    (0.22, 0.12),
    (0.30, 0.0),
    (0.18, 0.16),
    (0.26, 0.0),
    (0.20, 0.10),
];

/// While the object is read: section rows as skeletons, the shape of what comes (the W25 state
/// "Still reading" and the Wave 18 first read). Bars only, so no section is named before it is
/// read (rule A1). The rows are one loading region; after 2 s the label under them says for how
/// long.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn reading(ui: &mut Ui, look: Look<'_>, margin: i8) {
    let p = look.theme.palette;
    let region = skeleton::Region {
        what: "the details",
        from: &look.context.0,
        since: None,
    };
    let side = f32::from(margin);
    let top = ui.cursor().min;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        for (title, gist) in SKELETON_ROWS {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
            let row = rect.shrink2(vec2(side, 0.0));
            let y = row.center().y;
            let caret = Rect::from_center_size(pos2(row.left() + 6.0, y), vec2(12.0, 12.0));
            skeleton::paint(ui, caret, 3.0, skeleton::BarTone::Two, 1.0);
            let name = Rect::from_min_size(
                pos2(row.left() + 20.0, y - 4.5),
                vec2((row.width() * title).max(24.0), 9.0),
            );
            skeleton::paint(ui, name, 4.5, skeleton::BarTone::One, 1.0);
            if gist > 0.0 {
                let width = (row.width() * gist).max(24.0);
                let at = Rect::from_min_size(pos2(row.right() - width, y - 4.5), vec2(width, 9.0));
                skeleton::paint(ui, at, 4.5, skeleton::BarTone::One, 1.0);
            }
            ui.painter()
                .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
            ui.add_space(1.0);
        }
    });
    let rows = Rect::from_min_max(top, ui.cursor().min.max(top + vec2(1.0, 1.0)));
    let rows = rows.with_max_x(ui.max_rect().right());
    skeleton::name_region(ui, rows, &region);
    Frame::new()
        .inner_margin(Margin::symmetric(margin, 8))
        .show(ui, |ui| {
            skeleton::label(ui, look.theme, &region);
        });
}

fn open_id(title: &str) -> Id {
    Id::new(("object-details-open", title))
}

fn ink(p: &Palette, tone: Option<Tone>) -> Color32 {
    match tone {
        Some(Tone::Bad) => p.bad,
        Some(Tone::Warn) => p.warn,
        Some(Tone::Ok | Tone::Idle) | None => p.ink_3,
    }
}

/// A section: its heading folds it, and the word at the right says what it holds.
fn fold(ui: &mut Ui, look: Look<'_>, margin: i8, section: &DetailsSection, inner: bool) {
    let p = look.theme.palette;
    let id = open_id(&section.title);
    let mut open = ui.data(|d| d.get_temp(id)).unwrap_or(section.open);
    let height = if inner { 30.0 } else { 40.0 };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if response.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::CollapsingHeader, true, open, &section.title)
    });
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 0.0, p.sheet_2);
    }
    let side = f32::from(margin);
    heading(
        ui,
        &p,
        rect.shrink2(vec2(side, 0.0)),
        section,
        (open, inner),
    );
    if open {
        Frame::new()
            .inner_margin(Margin {
                left: if inner { margin + 20 } else { margin },
                right: margin,
                top: 2,
                bottom: if inner { 8 } else { 14 },
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                parts::show(ui, look, &section.parts);
            });
    }
    if !inner {
        let y = ui.cursor().top();
        ui.painter()
            .hline(rect.x_range(), y, Stroke::new(1.0, p.line));
        ui.add_space(1.0);
    }
}

/// The caret, the title and the gist, on one line. Painted: the row itself is the control, and a
/// screen reader reads its name once.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn heading(
    ui: &Ui,
    p: &Palette,
    rect: Rect,
    section: &DetailsSection,
    (open, inner): (bool, bool),
) {
    let paint = |x: f32, text: &str, font: FontId, color: Color32, room: f32| {
        let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = TextWrapping::truncate_at_width(room.max(0.0));
        let galley = ui.painter().layout_job(job);
        let size = galley.size();
        let x = if x < 0.0 {
            rect.right() - size.x
        } else {
            rect.left() + x
        };
        let at = pos2(x, rect.center().y - size.y / 2.0);
        ui.painter().galley(at, galley, color);
        size.x
    };
    let caret = if open { CARET_DOWN } else { CARET_RIGHT };
    paint(0.0, caret, FontId::proportional(12.0), p.ink_3, 20.0);
    let font = if inner {
        FontId::proportional(13.0)
    } else {
        theme::semibold_font(13.0)
    };
    let title = paint(20.0, &section.title, font, p.ink_2, rect.width() - 20.0);
    let room = rect.width() - 20.0 - title - 12.0;
    if !section.gist.is_empty() {
        let gist = FontId::proportional(12.0);
        paint(-1.0, &section.gist, gist, ink(p, section.tone), room);
    }
}

fn pill_tone(tone: Tone) -> PillTone {
    PillTone::of(tone)
}
