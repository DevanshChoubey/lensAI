//! The SRE agent screen's parts (Wave 34): the `.tide` lines, the chips, the issue rows and the
//! group headings, drawn as the mock's `sreStatusLine`, `sreTriageLine`, `sreRow` and `SCREENS.sre`
//! draw them (`design/mock/index.html`). They draw what they are handed and count nothing.

#![expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]

use super::model::Group;
use super::words::Line;
use crate::shell::LineKind;
use crate::theme::{self, Palette, Theme};
use egui::text::LayoutJob;
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, Rect, RichText, Sense, Ui, Vec2,
    WidgetInfo, WidgetType, pos2, vec2,
};
use kubecortex_core::sre::Severity;

/// A chip's colours: ink, soft fill, and whether its dot is hollow (`.st.idle`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Chip {
    ink: Color32,
    soft: Color32,
    hollow: bool,
}

/// The severity pill (`SRE_SEV`: high bad, medium warn, low info; info is neutral).
pub(crate) fn severity_chip(p: &Palette, severity: Severity) -> Chip {
    match severity {
        Severity::High => Chip::solid(p.bad, p.bad_soft),
        Severity::Medium => Chip::solid(p.warn, p.warn_soft),
        Severity::Low => Chip::solid(p.info, p.info_soft),
        Severity::Info => Chip::idle(p),
    }
}

/// The verdict chip (`SRE_V`: needs attention bad, can wait info, noise and not triaged neutral).
pub(crate) fn verdict_chip(p: &Palette, group: Group) -> Chip {
    match group {
        Group::NeedsAttention => Chip::solid(p.bad, p.bad_soft),
        Group::CanWait => Chip::solid(p.info, p.info_soft),
        Group::NotTriaged | Group::Noise => Chip::idle(p),
    }
}

impl Chip {
    fn solid(ink: Color32, soft: Color32) -> Self {
        Self {
            ink,
            soft,
            hollow: false,
        }
    }

    /// The chip of a freshness or outbox tone: green, amber, or the neutral one.
    pub(crate) fn of_tone(p: &Palette, tone: super::issue_words::Tone) -> Self {
        match tone {
            super::issue_words::Tone::Ok => Self::solid(p.ok, p.ok_soft),
            super::issue_words::Tone::Warn => Self::solid(p.warn, p.warn_soft),
            super::issue_words::Tone::Info => Self::solid(p.info, p.info_soft),
            super::issue_words::Tone::Idle => Self::idle(p),
        }
    }

    /// The neutral chip (`.st.idle`).
    pub(crate) fn idle(p: &Palette) -> Self {
        Self {
            ink: p.ink_2,
            soft: p.sheet_3,
            hollow: true,
        }
    }

    /// The "new" mark (`.badge.acc`), no dot.
    fn accent(p: &Palette) -> Self {
        Self {
            ink: p.accent,
            soft: p.accent_soft,
            hollow: false,
        }
    }

    /// The chip's size for `text`.
    fn size(self, ui: &Ui, text: &str) -> Vec2 {
        let galley =
            ui.painter()
                .layout_no_wrap(text.to_owned(), theme::medium_font(12.0), self.ink);
        vec2(galley.size().x + 7.0 + 6.0 + 6.0 + 8.0, 20.0)
    }

    /// Paints the chip with its left edge at `left`, centred on `y`; returns its width.
    fn paint(self, ui: &Ui, text: &str, left: f32, y: f32, dot: bool) -> f32 {
        let painter = ui.painter();
        let galley = painter.layout_no_wrap(text.to_owned(), theme::medium_font(12.0), self.ink);
        let dot_w = if dot { 12.0 } else { 0.0 };
        let size = vec2(galley.size().x + 7.0 + dot_w + 8.0, 20.0);
        let rect = Rect::from_min_size(pos2(left, y - size.y / 2.0), size);
        painter.rect_filled(rect, CornerRadius::same(10), self.soft);
        if dot {
            let centre = pos2(rect.left() + 10.0, y);
            if self.hollow {
                painter.circle_stroke(centre, 2.5, egui::Stroke::new(1.5, self.ink));
            } else {
                painter.circle_filled(centre, 3.0, self.ink);
            }
        }
        let at = pos2(rect.left() + 7.0 + dot_w, y - galley.size().y / 2.0);
        painter.galley(at, galley, self.ink);
        size.x
    }

    /// The chip as a widget of its own (the pane's head), named by its text.
    pub(crate) fn show(self, ui: &mut Ui, text: &str) -> egui::Response {
        let size = self.size(ui, text);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
        self.paint(ui, text, rect.left(), rect.center().y, true);
        response
    }

    /// The "new" mark as a widget.
    pub(crate) fn new_mark(ui: &mut Ui, p: &Palette) -> egui::Response {
        let chip = Self::accent(p);
        let size = chip.size(ui, "new") - vec2(12.0, 0.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, "new"));
        chip.paint(ui, "new", rect.left(), rect.center().y, false);
        response.on_hover_text("New since you last looked")
    }
}

fn lead_ink(p: &Palette, kind: LineKind) -> Color32 {
    match kind {
        LineKind::Live => p.ok,
        LineKind::Stale | LineKind::Part | LineKind::ConnectingSlow => p.warn,
        LineKind::Down => p.bad,
        LineKind::Snapshot | LineKind::Unsupported | LineKind::Connecting | LineKind::Rereading => {
            p.ink
        }
    }
}

/// A `.tide` line: the rule across, then the words, then `extra` (the coverage figure), then the
/// buttons at the right end. Returns the index of the clicked button.
pub(crate) fn tide(
    ui: &mut Ui,
    theme: &Theme,
    line: &Line,
    extra: Option<&str>,
    buttons: &[String],
) -> Option<usize> {
    let p = &theme.palette;
    let width = ui.available_width();
    let mut job = LayoutJob::default();
    job.wrap.max_width = (width * 0.7).max(160.0);
    let body = FontId::proportional(12.0);
    job.append(
        &line.lead,
        0.0,
        egui::TextFormat::simple(theme::semibold_font(12.0), lead_ink(p, line.kind)),
    );
    job.append(
        &line.rest,
        0.0,
        egui::TextFormat::simple(body.clone(), p.ink_3),
    );
    if let Some(extra) = extra {
        job.append(
            &format!("   {extra}"),
            0.0,
            egui::TextFormat::simple(body, p.ink_2),
        );
    }
    let galley = ui.painter().layout_job(job);
    let mut clicked = None;
    ui.allocate_ui_with_layout(
        vec2(width, galley.size().y.max(22.0)),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (index, word) in buttons.iter().enumerate().rev() {
                let button = egui::Button::new(RichText::new(word).size(12.0).color(p.ink_2));
                if ui.add(button).clicked() {
                    clicked = Some(index);
                }
            }
            let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
            let name = match extra {
                Some(extra) => format!("{} {extra}", line.full()),
                None => line.full(),
            };
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &name));
            ui.painter().galley(rect.min, galley, p.ink_3);
            let room = ui.available_rect_before_wrap();
            let y = rect.center().y;
            if room.width() > 12.0 {
                let ends = [pos2(room.left(), y), pos2(room.right() - 2.0, y)];
                crate::shell::paint_tide_line(ui, p, line.kind, ends);
            }
        },
    );
    clicked
}

/// A group heading of the Open tab (`tr.grp`): "Needs attention, 3".
pub(crate) fn group_heading(ui: &mut Ui, theme: &Theme, text: &str) {
    let p = &theme.palette;
    ui.add_space(6.0);
    Frame::new()
        .fill(p.sheet_2)
        .inner_margin(Margin::symmetric(12, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(text)
                    .font(theme::semibold_font(12.0))
                    .color(p.ink_2),
            );
        });
}

/// The columns' header (`thead`): Severity, Issue, Verdict, Age at the rows' positions.
pub(crate) fn columns(ui: &mut Ui, theme: &Theme) {
    let p = &theme.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let cols = Columns::of(rect);
    let font = FontId::proportional(12.0);
    let y = rect.center().y;
    let painter = ui.painter();
    for (x, align, word) in [
        (cols.severity, egui::Align2::LEFT_CENTER, "Severity"),
        (cols.issue, egui::Align2::LEFT_CENTER, "Issue"),
        (cols.verdict, egui::Align2::LEFT_CENTER, "Verdict"),
        (cols.age, egui::Align2::RIGHT_CENTER, "Age"),
    ] {
        painter.text(pos2(x, y), align, word, font.clone(), p.ink_3);
    }
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, p.line),
    );
}

/// Where each column starts in a row of `rect` (the age is right-aligned at `age`).
struct Columns {
    severity: f32,
    issue: f32,
    verdict: f32,
    age: f32,
}

impl Columns {
    fn of(rect: Rect) -> Self {
        let age = rect.right() - 12.0;
        Self {
            severity: rect.left() + 12.0,
            issue: rect.left() + 96.0,
            verdict: age - 64.0 - 132.0,
            age,
        }
    }
}

/// What one issue row shows, already in words.
pub(crate) struct RowWords<'a> {
    pub(crate) severity: Severity,
    pub(crate) title: &'a str,
    pub(crate) swatch: Color32,
    pub(crate) new: bool,
    pub(crate) sub: String,
    /// The verdict chip (or Cleared, Dismissed), its word, and why there is no verdict (its
    /// tooltip).
    pub(crate) chip: (Chip, &'a str, Option<&'a str>),
    /// The age; empty on the Cleared and Dismissed tabs.
    pub(crate) right: String,
    pub(crate) selected: bool,
}

/// How a row was pressed this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RowPress {
    pub(crate) clicked: bool,
    pub(crate) double: bool,
}

/// One issue row (`sreRow`): severity, swatch and title with "new", the sub line, verdict and
/// age. `clickable` is false on the Cleared and Dismissed tabs (the mock's `cursor:default`).
pub(crate) fn issue_row(
    ui: &mut Ui,
    theme: &Theme,
    row: &RowWords<'_>,
    clickable: bool,
) -> RowPress {
    let p = &theme.palette;
    let sense = if clickable {
        Sense::click()
    } else {
        Sense::hover()
    };
    // The title wraps to two lines when it does not fit; the row grows by one line then.
    let width = ui.available_width();
    let probe = Rect::from_min_size(ui.cursor().min, vec2(width, ROW_HEIGHT));
    let title = title_galley(ui.painter(), p, row, &Columns::of(probe));
    let height = if title.rows.len() > 1 {
        ROW_HEIGHT + TITLE_LINE
    } else {
        ROW_HEIGHT
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let new = if row.new { ", new" } else { "" };
    let mut name = format!(
        "{}, {}{new}, {}, {}",
        row.title,
        row.severity.label(),
        row.sub,
        row.chip.1
    );
    if !row.right.is_empty() {
        name = format!("{name}, {}", row.right);
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, row.selected, &name));
    if ui.is_rect_visible(rect) {
        paint_row(ui, p, rect, row, title, response.hovered() && clickable);
    }
    if let Some(reason) = row.chip.2 {
        let cols = Columns::of(rect);
        let chip = Rect::from_min_max(
            pos2(cols.verdict, rect.top()),
            pos2(cols.age - 64.0, rect.bottom()),
        );
        let tip = ui.interact(chip, response.id.with("why"), Sense::hover());
        tip.on_hover_text(reason);
    }
    RowPress {
        clicked: clickable && response.clicked(),
        double: clickable && response.double_clicked(),
    }
}

/// The height of a row whose title is on one line.
const ROW_HEIGHT: f32 = 50.0;
/// What a second title line adds to a row.
const TITLE_LINE: f32 = 17.0;

/// The title, wrapped to at most two lines (the second ends in an ellipsis when it still does not
/// fit) in the room between the issue column and the verdict column, less the "new" mark.
fn title_galley(
    painter: &egui::Painter,
    p: &Palette,
    row: &RowWords<'_>,
    cols: &Columns,
) -> std::sync::Arc<egui::Galley> {
    let title_left = cols.issue + 18.0;
    let room = (cols.verdict - 12.0 - title_left).max(40.0);
    let new_w = if row.new { 40.0 } else { 0.0 };
    let mut job = egui::text::LayoutJob::single_section(
        row.title.to_owned(),
        egui::TextFormat::simple(theme::medium_font(13.0), p.ink),
    );
    job.wrap.max_width = (room - new_w).max(20.0);
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = false;
    job.wrap.overflow_character = Some('\u{2026}');
    painter.layout_job(job)
}

/// `text` on one line, cut at the end with an ellipsis when it does not fit `max_width`.
fn end_fit(
    painter: &egui::Painter,
    p: &Palette,
    text: &str,
    font: FontId,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat::simple(font, p.ink_3),
    );
    job.wrap.max_width = max_width.max(20.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    painter.layout_job(job)
}

fn paint_row(
    ui: &Ui,
    p: &Palette,
    rect: Rect,
    row: &RowWords<'_>,
    title: std::sync::Arc<egui::Galley>,
    hot: bool,
) {
    let painter = ui.painter();
    if row.selected {
        painter.rect_filled(rect, 0.0, p.sheet_3);
    } else if hot {
        painter.rect_filled(rect, 0.0, p.sheet_2);
    }
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, p.line),
    );
    let cols = Columns::of(rect);
    let y = rect.center().y;
    severity_chip(p, row.severity).paint(ui, row.severity.label(), cols.severity, y, true);
    let title_left = cols.issue + 18.0;
    // The title block starts 8 pt down; its first line is centred 16 pt down, where a one-line
    // title was always centred.
    let first_line = rect.top() + 16.0;
    let swatch = Rect::from_center_size(pos2(cols.issue + 5.0, first_line), Vec2::splat(10.0));
    painter.rect_filled(swatch, 3, row.swatch);
    let first_w = title.rows.first().map_or(0.0, |r| r.row.size.x);
    painter.galley(pos2(title_left, rect.top() + 8.0), title, p.ink);
    if row.new {
        Chip::accent(p).paint(ui, "new", title_left + first_w + 8.0, first_line, false);
    }
    let small = FontId::proportional(12.0);
    let sub = end_fit(
        painter,
        p,
        &row.sub,
        small.clone(),
        cols.verdict - 12.0 - cols.issue,
    );
    painter.galley(
        pos2(cols.issue, rect.bottom() - 15.0 - sub.size().y / 2.0),
        sub,
        p.ink_3,
    );
    row.chip.0.paint(ui, row.chip.1, cols.verdict, y, true);
    painter.text(
        pos2(cols.age, y),
        egui::Align2::RIGHT_CENTER,
        &row.right,
        small,
        p.ink_3,
    );
}

/// A plain button with an icon, named by `word` alone. True when clicked.
pub(crate) fn button(ui: &mut Ui, theme: &Theme, icon: &str, word: &str) -> bool {
    let p = &theme.palette;
    let response = ui.add(egui::Button::new(
        RichText::new(format!("{icon}  {word}")).color(p.ink),
    ));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, word));
    response.clicked()
}

/// The primary button (`.btn.primary`), named by `word` alone. True when clicked.
pub(crate) fn primary(ui: &mut Ui, theme: &Theme, icon: &str, word: &str) -> bool {
    let p = &theme.palette;
    let response = ui.add(
        egui::Button::new(RichText::new(format!("{icon}  {word}")).color(p.accent_ink))
            .fill(p.accent),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, word));
    response.clicked()
}

/// A muted line of words, wrapped.
pub(crate) fn muted(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme.palette.ink_3)).wrap());
}
