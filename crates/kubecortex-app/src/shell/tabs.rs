//! The tab bar (the mock's `renderTabs`): one tab per open screen, grouped by the context each was
//! opened on (Wave 21), and the search and tool buttons on the right. A group is led by a label
//! ([`super::group_strip`]) that carries the context's colour, so a tab has no colour square of
//! its own (X6).
//!
//! UX recheck (`docs/plans/ux-recheck.md`):
//! - T1: every tab has a close cross, faint at rest and full ink on hover or when selected, drawn
//!   over the tab's fill. Middle click closes a tab.
//! - T2: tabs shrink to 112 points (78 inside a group, X6; [`super::tab_fit`]); past that the strip
//!   scrolls, with chevrons and an "All tabs (N)" list. The wheel scrolls the strip, and the selected tab is
//!   scrolled into view when it changes.
//! - T4: right click opens the tab menu ([`super::tab_menu`]). T5: a preview tab's label is
//!   italic, and a double click keeps it. T6: a pinned tab shows a pin instead of the cross.
//!   T7: a tab can be dragged to a new place. T8: every tab has a tooltip with its full label and
//!   the context's full name.
//!
//! The terminal icon shows and hides the dock (task W). The assistant icon shows and hides the
//! assistant panel (Wave 7).

use super::group_strip;
use super::sidebar::NavItem;
use super::tab_fit::{self, GROUP_MAX_TAB, GROUP_MIN_TAB, MAX_TAB, MIN_TAB};
use super::tab_menu;
use super::tab_set::{OpenTab, TabId};
use super::{ClockZone, fit};
use crate::theme::{self, Theme, icons};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Color32, Margin, PointerButton, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, WidgetType,
};
use egui_phosphor::regular::{CARET_LEFT, CARET_RIGHT, PUSH_PIN};
use kubecortex_core::ContextId;
use std::time::SystemTime;

/// The space between two tabs (`.tabs{gap:2px}`).
const GAP: f32 = 2.0;
/// A tab's height.
const TAB_HEIGHT: f32 = 28.0;
/// The hit area of a tab's close cross, a square (Wave 19 U28: `.tab .x{width:24px;height:24px}`;
/// it was 18).
pub(super) const CROSS_HIT: f32 = 24.0;
/// The chevrons and the All tabs button, with their gaps, when the strip overflows.
const CONTROLS: f32 = 24.0 + 24.0 + ALL_TABS + 3.0 * GAP;
/// The All tabs button: with less room than this there is no strip (the namespace field is in use in
/// a narrow window, and gives the room back when it is left).
pub(super) const ALL_TABS: f32 = 52.0;
/// The points a chevron scrolls by: about one and a half tabs at the minimum width.
const CHEVRON_STEP: f32 = 1.5 * MIN_TAB;
/// The left of a tab to the start of its label: padding, the 7-point mark and its gap.
const LABEL_LEFT: f32 = 25.0;
/// The same inside a context's group, where the group label carries the colour and the tab has
/// no mark (X6).
const GROUP_LABEL_LEFT: f32 = 12.0;
/// The right of an unpinned tab: the cross and its padding.
const CROSS_RIGHT: f32 = 26.0;
/// The right of a pinned tab: the pin and its padding (`.tab.pinned{padding-right:10px}`).
const PIN_RIGHT: f32 = 24.0;

/// What the tab bar reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TabAction {
    /// A tab was clicked.
    Select(TabId),
    /// A tab's cross, a middle click or Close in its menu.
    Close(TabId),
    /// Close others, in a tab's menu.
    CloseOthers(TabId),
    /// Close tabs to the right, in a tab's menu.
    CloseRight(TabId),
    /// Close all, in a tab's menu or the All tabs list.
    CloseAll,
    /// Pin tab or Unpin tab.
    TogglePin(TabId),
    /// A double click on a preview tab, or Keep tab open: it becomes a kept tab.
    Keep(TabId),
    /// Reopen closed tab: the last one, or the named one (the empty sheet's buttons).
    Reopen(Option<TabId>),
    /// A tab was dragged from one place to another.
    Move {
        /// Its place before.
        from: usize,
        /// Its place after.
        to: usize,
    },
    /// The search box was clicked.
    OpenPalette,
    /// The terminal icon was clicked.
    Dock,
    /// The assistant icon was clicked.
    Assistant,
    /// A link in the content opened a screen (the header's linked crumb), as its sidebar entry
    /// does.
    Go(NavItem),
    /// A group's label was clicked, or "Show <ctx>" in its menu: show that context at its last
    /// used tab (X3).
    ShowGroup,
    /// "Close all <ctx> tabs" in a group's menu (X4).
    CloseGroup,
}

/// A [`TabAction`] and the context group it was made in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Routed {
    /// The group's context (`None` before any context is open).
    pub(super) ctx: Option<ContextId>,
    /// What was asked.
    pub(super) action: TabAction,
}

impl Routed {
    /// `action` that belongs to no group (the search box, the tool icons, the empty sheet).
    pub(super) const fn bare(action: TabAction) -> Self {
        Self { ctx: None, action }
    }

    /// `action` made in `group`.
    pub(super) fn of(group: &GroupBar<'_>, action: TabAction) -> Self {
        Self {
            ctx: group.ctx.clone(),
            action,
        }
    }
}

/// What the strip remembers between frames: where it is scrolled, which tab it last scrolled
/// into view, a tab being dragged, and the All tabs filter.
#[derive(Debug, Clone, Default)]
pub(super) struct Strip {
    jump: Option<f32>,
    offset: f32,
    shown: Option<(Option<ContextId>, TabId)>,
    /// The room the strip last had: with less or more of it, the tab on show is found again.
    room: f32,
    /// The tab being dragged: its group and its place in the group.
    drag: Option<(usize, usize)>,
    pub(super) filter: String,
}

/// A context's label: the colour bar, the name and the lock.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct GroupLabel {
    /// The display name.
    pub(super) name: String,
    /// The kubeconfig name as written, for the tooltips.
    pub(super) full: String,
    /// The context's colour.
    pub(super) color: Color32,
    /// Whether the context is protected (a lock).
    pub(super) protected: bool,
}

/// One context's tabs in the strip.
#[derive(Debug, Clone)]
pub(super) struct GroupBar<'a> {
    /// The context (`None` before any context is open: the tabs then have no label).
    pub(super) ctx: Option<ContextId>,
    /// The label that leads the group; none before any context is open.
    pub(super) label: Option<GroupLabel>,
    /// Whether this is the context on show (bold label, a selected tab).
    pub(super) active: bool,
    /// Whether the context's watches are paused (X5).
    pub(super) paused: bool,
    /// When they were paused, if the app said.
    pub(super) paused_since: Option<SystemTime>,
    /// The open tabs, in order.
    pub(super) tabs: &'a [OpenTab],
    /// The selected tab: only the context on show has one.
    pub(super) selected: Option<TabId>,
    /// Whether a closed tab of this group can be reopened.
    pub(super) can_reopen: bool,
}

impl GroupBar<'_> {
    /// The words that tell a tab of a background group from the same screen's tab in the active
    /// one: " on prod-payments" (the mock's `aria-label`); empty for the active group.
    fn on(&self) -> String {
        match (&self.label, self.active) {
            (Some(label), false) => format!(" on {}", label.name),
            (Some(_) | None, _) => String::new(),
        }
    }
}

/// What the bar draws.
#[derive(Debug, Clone)]
pub(super) struct Bar<'a> {
    /// The groups, in strip order.
    pub(super) groups: Vec<GroupBar<'a>>,
    /// The zone times are shown in.
    pub(super) zone: ClockZone,
}

impl Bar<'_> {
    /// How many tabs are open in all.
    pub(super) fn tab_count(&self) -> usize {
        self.groups.iter().map(|g| g.tabs.len()).sum()
    }

    /// Whether any group has a label: then the tabs are the narrower, markless ones (X6).
    fn grouped(&self) -> bool {
        self.groups.iter().any(|g| g.label.is_some())
    }

    /// Whether any group can reopen a closed tab.
    pub(super) fn can_reopen(&self) -> bool {
        self.groups.iter().any(|g| g.active && g.can_reopen)
    }
}

/// Draws a short notice under the right end of the tabs (`corner`) ("Pinned: unpin to close", UXR-T6)
/// for [`super::tab_ops::NOTICE_SECONDS`]; returns it while it is still due.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn notice(
    ui: &Ui,
    theme: &Theme,
    notice: Option<(&'static str, f64)>,
    corner: Pos2,
    now: f64,
) -> Option<(&'static str, f64)> {
    let (text, since) = notice?;
    let left = super::tab_ops::NOTICE_SECONDS - (now - since);
    if left <= 0.0 {
        return None;
    }
    let p = &theme.palette;
    let at = corner + Vec2::new(-12.0, 12.0);
    egui::Area::new(egui::Id::new("tab-notice"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(p.sheet)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(egui::CornerRadius::same(theme.radii.m))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(12.0).color(p.ink_2));
                });
        });
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64(left));
    Some((text, since))
}

/// The width a tab's label and its parts need.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn natural_width(ui: &Ui, tab: &OpenTab, left: f32) -> (f32, bool) {
    let galley =
        ui.painter()
            .layout_no_wrap(tab.label(), theme::semibold_font(13.0), Color32::WHITE);
    let right = if tab.pinned { PIN_RIGHT } else { CROSS_RIGHT };
    (left + galley.size().x + right, tab.pinned)
}

/// The groups' labels measured, and the width everything but the tabs takes: the labels, the
/// gap after each, and the wider gap between two groups (the fit counts a plain gap there).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn fixed_width(labels: &[Option<group_strip::Measured>]) -> f32 {
    let mut fixed = 0.0;
    for (index, label) in labels.iter().enumerate() {
        if let Some(label) = label {
            fixed += label.width + GAP;
        }
        if index > 0 {
            fixed += group_strip::SEPARATOR - GAP;
        }
    }
    fixed
}

/// The tabs, the chevrons and the All tabs button when they overflow.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn tab_strip(
    ui: &mut Ui,
    theme: &Theme,
    bar: &Bar<'_>,
    strip: &mut Strip,
) -> Vec<Routed> {
    let mut actions = Vec::new();
    ui.spacing_mut().item_spacing.x = GAP;
    let room = ui.available_width();
    if (room - strip.room).abs() > 0.5 {
        strip.room = room;
        strip.shown = None;
    }
    let left = if bar.grouped() {
        GROUP_LABEL_LEFT
    } else {
        LABEL_LEFT
    };
    let range = if bar.grouped() {
        (GROUP_MIN_TAB, GROUP_MAX_TAB)
    } else {
        (MIN_TAB, MAX_TAB)
    };
    let labels: Vec<Option<group_strip::Measured>> = bar
        .groups
        .iter()
        .map(|g| group_strip::measure(ui, g))
        .collect();
    let fixed = fixed_width(&labels);
    let natural: Vec<(f32, bool)> = bar
        .groups
        .iter()
        .flat_map(|g| g.tabs.iter())
        .map(|t| natural_width(ui, t, left))
        .collect();
    let mut fit = tab_fit::fit_between(&natural, room - fixed, GAP, range);
    let overflow = fit.overflow;
    let chevrons = room >= CONTROLS + GROUP_MIN_TAB;
    let controls = if chevrons { CONTROLS } else { ALL_TABS + GAP };
    if overflow {
        fit = tab_fit::fit_between(&natural, room - fixed - CONTROLS, GAP, range);
        // In the tightest bar the chevrons go first: the wheel and the All tabs list are left.
        if chevrons && chevron(ui, theme, CARET_LEFT, "Scroll tabs left").clicked() {
            strip.jump = Some((strip.offset - CHEVRON_STEP).max(0.0));
        }
    }
    let width = if overflow { room - controls } else { room };
    ui.allocate_ui(Vec2::new(width.max(0.0), 30.0), |ui| {
        ui.style_mut().always_scroll_the_only_direction = true;
        let mut area = egui::ScrollArea::horizontal()
            .id_salt("tab-strip")
            .auto_shrink([false, true])
            .min_scrolled_width(0.0)
            .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        if let Some(x) = strip.jump.take() {
            area = area.horizontal_scroll_offset(x);
        }
        let out = area.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                groups_row(ui, theme, bar, strip, (&labels, &fit.widths), &mut actions);
            });
        });
        strip.offset = out.state.offset.x;
    });
    if overflow {
        if chevrons && chevron(ui, theme, CARET_RIGHT, "Scroll tabs right").clicked() {
            strip.jump = Some(strip.offset + CHEVRON_STEP);
        }
        tab_menu::all_tabs(ui, theme, bar, strip, &mut actions);
    }
    actions
}

/// Every group: a divider, its label, its tabs; then what a drag dropped.
fn groups_row(
    ui: &mut Ui,
    theme: &Theme,
    bar: &Bar<'_>,
    strip: &mut Strip,
    (labels, widths): (&[Option<group_strip::Measured>], &[f32]),
    actions: &mut Vec<Routed>,
) {
    let mut widths = widths.iter();
    for (at, group) in bar.groups.iter().enumerate() {
        if at > 0 {
            divider(ui, theme);
        }
        if let Some(Some(label)) = labels.get(at) {
            group_strip::draw(ui, theme, group, label, bar.zone, actions);
        }
        let own: Vec<f32> = widths.by_ref().take(group.tabs.len()).copied().collect();
        tabs_row(ui, theme, (bar, at), strip, &own, actions);
    }
}

/// The line between two groups (`.tgrp + .tgrp{border-left}`), with the gaps either side.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn divider(ui: &mut Ui, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(group_strip::SEPARATOR - 2.0 * GAP, TAB_HEIGHT),
        Sense::hover(),
    );
    ui.painter().vline(
        rect.center().x,
        rect.shrink2(Vec2::new(0.0, 6.0)).y_range(),
        Stroke::new(1.0, theme.palette.line_2),
    );
}

/// The tabs of one group, then what a drag dropped.
fn tabs_row(
    ui: &mut Ui,
    theme: &Theme,
    (bar, at): (&Bar<'_>, usize),
    strip: &mut Strip,
    widths: &[f32],
    actions: &mut Vec<Routed>,
) {
    let Some(group) = bar.groups.get(at) else {
        return;
    };
    let mut rects = Vec::with_capacity(group.tabs.len());
    let mut dropped = None;
    for (index, (tab, width)) in group.tabs.iter().zip(widths).enumerate() {
        let selected = group.selected == Some(tab.id);
        let drawn = tab_button(ui, theme, group, tab, (*width, selected));
        let key = (group.ctx.clone(), tab.id);
        if selected && strip.shown.as_ref() != Some(&key) {
            ui.scroll_to_rect(drawn.rect, None);
            strip.shown = Some(key);
        }
        if drawn.response.drag_started() {
            strip.drag = Some((at, index));
        }
        if drawn.response.drag_stopped()
            && let Some((from_group, from)) = strip.drag.take()
            && from_group == at
        {
            dropped = ui.ctx().pointer_latest_pos().map(|at| (from, at.x));
        }
        actions.extend(drawn.action.map(|a| Routed::of(group, a)));
        rects.push(drawn.rect);
    }
    if group.active && group.selected.is_none() {
        strip.shown = None;
    }
    if let Some((from_group, from)) = strip.drag
        && from_group == at
    {
        drag_marker(ui, theme, &rects, from);
    }
    if let Some((from, x)) = dropped {
        let to = drop_index(&rects, x, from);
        if to != from {
            actions.push(Routed::of(group, TabAction::Move { from, to }));
        }
    }
}

/// Where a tab dragged from `from` and dropped at `x` goes: before the first tab whose middle is
/// right of `x`, counted without the dragged tab.
fn drop_index(rects: &[Rect], x: f32, from: usize) -> usize {
    let before = rects.iter().filter(|r| r.center().x < x).count();
    if before > from {
        before.saturating_sub(1)
    } else {
        before
    }
}

/// The accent line where a dragged tab would land.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn drag_marker(ui: &Ui, theme: &Theme, rects: &[Rect], from: usize) {
    let Some(at) = ui.ctx().pointer_latest_pos() else {
        return;
    };
    let Some(first) = rects.first() else {
        return;
    };
    if rects.get(from).is_some_and(|r| r.contains(at)) {
        return;
    }
    let edge = rects
        .iter()
        .filter(|r| r.center().x < at.x)
        .map(|r| r.right() + GAP / 2.0)
        .next_back()
        .unwrap_or(first.left() - GAP / 2.0);
    ui.painter().vline(
        edge,
        first.y_range(),
        Stroke::new(2.0, theme.palette.accent),
    );
}

/// A chevron beside an overflowing strip (`.tab-nav`).
fn chevron(ui: &mut Ui, theme: &Theme, glyph: &str, label: &str) -> egui::Response {
    let p = &theme.palette;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(24.0, 26.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(theme.radii.s), p.sheet_2);
    }
    let ink = if response.hovered() { p.ink } else { p.ink_3 };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(13.0),
        ink,
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    response.on_hover_text(label)
}

/// A drawn tab: where it is, its response (for drags) and what it asked for.
struct Drawn {
    rect: Rect,
    response: egui::Response,
    action: Option<TabAction>,
}

/// The label, cut with an ellipsis to `width`, italic for a preview tab (T5).
fn label_galley(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    ink: Color32,
    italics: bool,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            font_id: font,
            color: ink,
            italics,
            ..TextFormat::default()
        },
    );
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// Paints a tab's fill, mark and label. A tab in a group has no mark (X6: the label carries the
/// colour); a tab of a paused group is quieter, so nothing on it reads as live (X5).
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn paint_tab(
    ui: &Ui,
    theme: &Theme,
    group: &GroupBar<'_>,
    tab: &OpenTab,
    (rect, look): (Rect, (bool, bool)),
) {
    let (selected, hovered) = look;
    let p = &theme.palette;
    let painter = ui.painter();
    if selected {
        // The selected tab is raised off the bar (Y5).
        let radius = egui::CornerRadius::same(theme.radii.m);
        painter.add(theme.shadows.sh_1.as_shape(rect, radius));
        painter.rect(
            rect,
            radius,
            p.sheet,
            Stroke::new(1.0, p.line_2),
            StrokeKind::Inside,
        );
    } else if hovered {
        painter.rect_filled(rect, theme.radii.m, p.ink.gamma_multiply(0.07));
    }
    let left = if group.label.is_some() {
        GROUP_LABEL_LEFT
    } else {
        LABEL_LEFT
    };
    let ink = if selected {
        p.ink
    } else if group.paused {
        p.ink_3.gamma_multiply(0.8)
    } else {
        p.ink_3
    };
    let font = if selected {
        theme::semibold_font(13.0)
    } else {
        egui::FontId::proportional(13.0)
    };
    let right = if tab.pinned { PIN_RIGHT } else { CROSS_RIGHT };
    let room = rect.width() - left - right;
    // An object's name is cut in the middle, so two pods of one deployment can be told apart.
    let label = if tab.object.is_some() {
        fit::mid_fit(painter, &tab.label(), &font, room)
    } else {
        tab.label()
    };
    let galley = label_galley(ui, &label, font, ink, tab.preview, room);
    let at = Pos2::new(rect.left() + left, rect.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, ink);
    if tab.pinned {
        painter.text(
            Pos2::new(rect.right() - 15.0, rect.center().y),
            egui::Align2::CENTER_CENTER,
            PUSH_PIN,
            egui::FontId::proportional(12.0),
            p.ink_3,
        );
    }
}

/// One tab: fill, label, then the cross (or the pin) over the fill. The active group's tabs are
/// named "Pods tab"; a background group's "Pods tab on prod-payments", so two groups with the
/// same screen can be told apart.
fn tab_button(
    ui: &mut Ui,
    theme: &Theme,
    group: &GroupBar<'_>,
    tab: &OpenTab,
    (width, selected): (f32, bool),
) -> Drawn {
    let title = tab.label();
    let on = group.on();
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, TAB_HEIGHT), Sense::click_and_drag());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Button,
            true,
            selected,
            format!("{title} tab{on}"),
        )
    });
    let hovered = response.hovered();
    if ui.is_rect_visible(rect) {
        paint_tab(ui, theme, group, tab, (rect, (selected, hovered)));
    }
    let mut action = None;
    let name = format!("{title}{on}");
    if !tab.pinned && cross(ui, theme, rect, &response, &name, selected || hovered).clicked() {
        action = Some(TabAction::Close(tab.id));
    }
    let context = group.label.as_ref().map(|l| l.full.as_str());
    let response = response.on_hover_text(tooltip(tab, context));
    if action.is_none() {
        action = tab_click(&response, tab);
    }
    action = tab_menu::tab_menu(&response, group, tab).or(action);
    Drawn {
        rect,
        response,
        action,
    }
}

/// What a click on a tab asks for: middle click closes (T1), a double click keeps a preview tab
/// (T5), a click selects.
fn tab_click(response: &egui::Response, tab: &OpenTab) -> Option<TabAction> {
    if response.clicked_by(PointerButton::Middle) && !tab.pinned {
        Some(TabAction::Close(tab.id))
    } else if response.double_clicked() && tab.preview {
        Some(TabAction::Keep(tab.id))
    } else if response.clicked() {
        Some(TabAction::Select(tab.id))
    } else {
        None
    }
}

/// The cross of an unpinned tab: always drawn, faint at rest (`.tab .x{opacity:.55}`), full ink
/// when the tab is hovered or selected, with a fill under the pointer.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn cross(
    ui: &Ui,
    theme: &Theme,
    rect: Rect,
    tab: &egui::Response,
    title: &str,
    strong: bool,
) -> egui::Response {
    let p = &theme.palette;
    let at = Rect::from_center_size(
        Pos2::new(rect.right() - 15.0, rect.center().y),
        Vec2::splat(CROSS_HIT),
    );
    let close = ui.interact(at, tab.id.with("close"), Sense::click());
    close.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, true, format!("Close tab {title}"))
    });
    let hot = close.hovered();
    if hot {
        ui.painter().rect_filled(at, 4, p.sheet_3);
    }
    let ink = if hot {
        p.ink
    } else if strong {
        p.ink_2
    } else {
        p.ink_3.gamma_multiply(0.55)
    };
    ui.painter().text(
        at.center(),
        egui::Align2::CENTER_CENTER,
        icons::X,
        egui::FontId::proportional(12.0),
        ink,
    );
    close.on_hover_text("Close tab (Ctrl+W, middle click)")
}

/// A tab's tooltip: the full label, the preview note, and the context's full name (T8).
fn tooltip(tab: &OpenTab, context: Option<&str>) -> String {
    let mut text = tab.label();
    if tab.preview {
        text.push_str(" (preview: replaced by the next screen you open; double-click to keep)");
    }
    if let Some(full) = context {
        text.push('\n');
        text.push_str(full);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    // derived: tabs whose middles are at 50, 150 and 250. Dragging the first (0) to x = 200 passes
    // two middles; without itself that is place 1. Dragging the last (2) to x = 10 passes none:
    // place 0.
    #[test]
    fn a_drop_lands_between_the_tabs_it_passed() {
        let r = |x: f32| Rect::from_min_size(Pos2::new(x, 0.0), Vec2::new(100.0, 28.0));
        let rects = [r(0.0), r(100.0), r(200.0)];
        assert_eq!(drop_index(&rects, 200.0, 0), 1);
        assert_eq!(drop_index(&rects, 10.0, 2), 0);
        assert_eq!(drop_index(&rects, 120.0, 1), 1);
    }

    // derived from UXR-T8: the tooltip has the full label and the context's full name.
    #[test]
    fn the_tooltip_names_the_screen_and_the_full_context() {
        let tab = OpenTab::kept(NavItem::Pods);
        assert_eq!(
            tooltip(
                &tab,
                Some("arn:aws:eks:eu-west-1:111122223333:cluster/payments")
            ),
            "Pods\narn:aws:eks:eu-west-1:111122223333:cluster/payments"
        );
    }
}
