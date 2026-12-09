//! The issues list (`SCREENS.sre`): the header with Pause or Resume, the status and triage
//! lines, the filters, the rows grouped by verdict, and the open issue beside the list or as the
//! page. Single click opens the pane, double click or Enter the page; Esc steps back one mode.

use super::draw::{self, Chip, RowPress, RowWords, verdict_chip};
use super::issue::{
    ContextLook, IssueCx, Press, age_words, findings_words, issue_body, namespace_words,
};
use super::model::{self, Group, OpenList, Tab, VerdictFilter};
use super::{Dialog, Keys, SreAction, SreView, State, words};
use crate::screens::side_pane;
use crate::screens::states::{Tone, card, card_with};
use crate::shell::{ContentCtx, format_hms};
use crate::theme::{self, Theme};
use egui::{Align, Layout, RichText, Ui};
use kubecortex_api::SreRun;
use kubecortex_core::ContextId;
use kubecortex_core::sre::{Issue, IssueId, IssueState};

/// Draws the screen from the view the app handed over this frame.
pub(super) fn show(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut State) {
    let Some(view) = state.view.take() else {
        return;
    };
    body(ui, ctx, state, &view);
    super::dialogs::show(ui.ctx(), &ctx.theme, state, &view, ctx.view.zone);
    state.view = Some(view);
}

fn body(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut State, view: &SreView) {
    let keys = std::mem::take(&mut state.keys);
    if view.status.run == SreRun::Off {
        state.pane.close();
        above(ui, ctx, state, view);
        off_card(ui, &ctx.theme, state);
        return;
    }
    state
        .pane
        .close_if(|id| !view.issues.iter().any(|i| &i.id == id));
    let filters = state.filters.clone();
    let open = model::open_list(&view.issues, &filters);
    let order = match filters.tab {
        Tab::Open => open.keys(),
        Tab::Cleared | Tab::Dismissed => Vec::new(),
    };
    apply_keys(state, keys, &order);
    let Some(id) = state.pane.key().cloned() else {
        egui::ScrollArea::vertical()
            .id_salt("sre-list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                above(ui, ctx, state, view);
                let press = rows(ui, ctx, state, view, &open, None);
                apply_press(ui, state, press);
            });
        return;
    };
    let split = side_pane::begin(ui, state.pane.mode());
    let mut press = None;
    split.list_ui(ui, |ui| {
        egui::ScrollArea::vertical()
            .id_salt("sre-list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                above(ui, ctx, state, view);
                press = rows(ui, ctx, state, view, &open, Some(&id));
            });
    });
    apply_press(ui, state, press);
    let cx = IssueCx {
        theme: &ctx.theme,
        now: ctx.view.now,
        zone: ctx.view.zone,
        run: view.status.run,
        context: ContextLook {
            name: String::new(),
            color: ctx.theme.palette.none,
            protected: false,
        },
        expanded: state.pane.is_expanded(),
        triage: &view.triage,
    };
    let issue = view.issues.iter().find(|i| i.id == id);
    let theme = ctx.theme;
    let mut pressed = Vec::new();
    let question = &mut state.question;
    let event = split.pane_ui(ui, &theme, ("Issue", "Close issue"), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("sre-pane")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(issue) = issue {
                    let cx = IssueCx {
                        context: look(ctx, &issue.context),
                        ..cx
                    };
                    pressed = issue_body(ui, &cx, issue, view.open.as_ref(), question);
                }
            });
    });
    if let Some(event) = event {
        state.pane.apply(event);
    }
    apply_issue_presses(state, pressed);
}

/// What was pressed in the issue body: actions for the app, or one of its dialogs.
fn apply_issue_presses(state: &mut State, pressed: Vec<Press>) {
    for press in pressed {
        match press {
            Press::Act(action) => state.actions.push(action),
            Press::Dismiss => {
                state.reason.clear();
                state.dialog = Some(Dialog::Dismiss);
            }
            Press::Mute => state.dialog = Some(Dialog::Mute),
        }
    }
}

/// Esc steps the pane back; Up and Down move the open row over the rows drawn; Enter expands it.
fn apply_keys(state: &mut State, keys: Keys, order: &[IssueId]) {
    if keys.close {
        state.pane.escape();
    }
    if state.pane.is_expanded() {
        return;
    }
    if keys.step != 0 {
        let at = state
            .pane
            .key()
            .and_then(|key| order.iter().position(|r| r == key));
        let target =
            crate::screens::crds::step_index(at, keys.step, order.len()).and_then(|i| order.get(i));
        if let Some(id) = target {
            state.pane.select(id.clone());
        }
    }
    if keys.open
        && let Some(id) = state.pane.key().cloned()
    {
        state.pane.expand(id);
    }
}

fn apply_press(ui: &Ui, state: &mut State, press: Option<(IssueId, RowPress)>) {
    let Some((id, press)) = press else {
        return;
    };
    if press.clicked {
        state.pane.select(id.clone());
        side_pane::picked(ui.ctx());
    }
    if press.double {
        state.pane.expand(id);
    }
}

/// How `context` is shown: the listed context's name and colour, else its id and no colour.
pub(super) fn look(ctx: &ContentCtx<'_>, context: &ContextId) -> ContextLook {
    match ctx.view.contexts.iter().find(|c| &c.id == context) {
        Some(c) => ContextLook {
            name: c.name.clone(),
            color: c.color,
            protected: c.protected,
        },
        None => ContextLook {
            name: context.as_str().to_owned(),
            color: ctx.theme.palette.none,
            protected: false,
        },
    }
}

/// The header (`sreHeader`), the status and triage lines, the store note and the filters.
fn above(ui: &mut Ui, ctx: &ContentCtx<'_>, state: &mut State, view: &SreView) {
    let theme = &ctx.theme;
    let p = &theme.palette;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("SRE agent")
                .font(theme::semibold_font(17.0))
                .color(p.ink),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if draw::button(ui, theme, egui_phosphor::regular::GEAR_SIX, "Settings") {
                state.actions.push(SreAction::OpenSettings);
                ui.ctx().request_repaint();
            }
            match view.status.run {
                SreRun::On => {
                    if draw::button(ui, theme, egui_phosphor::regular::PAUSE, "Pause") {
                        state.actions.push(SreAction::Pause);
                        ui.ctx().request_repaint();
                    }
                }
                SreRun::Paused { .. } => {
                    if draw::button(ui, theme, egui_phosphor::regular::PLAY, "Resume") {
                        state.actions.push(SreAction::Resume);
                        ui.ctx().request_repaint();
                    }
                }
                SreRun::Off => {}
            }
        });
    });
    ui.add_space(6.0);
    status_lines(ui, ctx, state, view);
    if view.status.run != SreRun::Off {
        ui.add_space(10.0);
        filter_bar(ui, theme, state, view);
        ui.add_space(6.0);
    }
}

/// The status line with the coverage figure, the compact triage line and the store note.
fn status_lines(ui: &mut Ui, ctx: &ContentCtx<'_>, state: &mut State, view: &SreView) {
    let theme = &ctx.theme;
    let zone = ctx.view.zone;
    let line = words::status_line(&view.status, &view.triage, zone);
    let coverage = match (view.status.run, &view.status.coverage) {
        (SreRun::On, Some(coverage)) => Some(words::coverage(coverage)),
        (SreRun::On | SreRun::Paused { .. } | SreRun::Off, _) => None,
    };
    let (extra, buttons) = match &coverage {
        Some((figure, button)) => (Some(figure.as_str()), button.iter().cloned().collect()),
        None => (None, Vec::new()),
    };
    if draw::tide(ui, theme, &line, extra, &buttons).is_some() {
        state.dialog = Some(Dialog::Coverage);
    }
    let not_triaged = view
        .issues
        .iter()
        .any(|i| i.state == IssueState::Open && Group::of(i) == Group::NotTriaged);
    if let Some((line, act)) = words::triage_line(&view.status, &view.triage, not_triaged) {
        ui.add_space(6.0);
        let mut buttons: Vec<String> = act
            .map(|act| match act {
                words::TriageAct::Details => "Details".to_owned(),
            })
            .into_iter()
            .collect();
        let details = buttons.len();
        if words::triage_settings(&view.triage.status) {
            buttons.push("Settings".to_owned());
        }
        match draw::tide(ui, theme, &line, None, &buttons) {
            Some(i) if i < details => state.dialog = Some(Dialog::Triage),
            Some(_) => {
                state.actions.push(SreAction::OpenSettings);
                ui.ctx().request_repaint();
            }
            None => {}
        }
    }
    if let Some(note) = words::store_line(&view.status.store_notes) {
        ui.add_space(6.0);
        let line = words::Line {
            kind: crate::shell::LineKind::Stale,
            lead: String::new(),
            rest: note,
        };
        draw::tide(ui, theme, &line, None, &[]);
    }
}

/// The Open, Cleared, Dismissed segments' words, right to left when `rtl`.
fn tab_items(state: &State, rtl: bool) -> Vec<(&'static str, bool)> {
    let mut items: Vec<(&'static str, bool)> = Tab::ALL
        .iter()
        .map(|t| (t.label(), *t == state.filters.tab))
        .collect();
    if rtl {
        items.reverse();
    }
    items
}

/// Draws the Open, Cleared, Dismissed segments (right to left when `rtl`) and applies a press.
fn tab_segments(ui: &mut Ui, theme: &Theme, state: &mut State, rtl: bool) {
    let items = tab_items(state, rtl);
    if let Some(at) = crate::screens::logs::widgets::segment(ui, theme, &items) {
        let picked = if rtl {
            Tab::ALL.iter().rev().nth(at)
        } else {
            Tab::ALL.get(at)
        };
        if let Some(t) = picked {
            state.filters.tab = *t;
        }
    }
}

/// The width `segment` takes for `items`: each label and its padding, the gaps and the frame.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn segment_width(ui: &Ui, items: &[(&str, bool)]) -> f32 {
    items
        .iter()
        .enumerate()
        .fold(4.0, |width, (index, (label, _))| {
            let text = ui
                .painter()
                .layout_no_wrap(
                    (*label).to_owned(),
                    egui::FontId::proportional(13.0),
                    egui::Color32::BLACK,
                )
                .size()
                .x;
            let gap = if index == 0 { 0.0 } else { 2.0 };
            width + text + 20.0 + gap
        })
}

/// The context dropdown, the verdict segments (Open tab only) and the Open, Cleared, Dismissed
/// segments.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn filter_bar(ui: &mut Ui, theme: &Theme, state: &mut State, view: &SreView) {
    let choices = model::context_choices(&view.status.watched, &view.issues);
    let before = state.filters.clone();
    // One row, which scrolls sideways beside a narrow pane: a second row would move the list
    // further than a row's height when the pane opens, and a double click on a row would then
    // land on another one.
    egui::ScrollArea::horizontal()
        .id_salt("sre-filters")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let shown = state
                    .filters
                    .context
                    .as_ref()
                    .map_or("All watched contexts", ContextId::as_str)
                    .to_owned();
                egui::ComboBox::from_id_salt("sre-context")
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.filters.context,
                            None,
                            "All watched contexts",
                        );
                        for context in &choices {
                            ui.selectable_value(
                                &mut state.filters.context,
                                Some(context.clone()),
                                context.as_str(),
                            );
                        }
                    });
                if state.filters.tab == Tab::Open {
                    let items: Vec<(&str, bool)> = VerdictFilter::ALL
                        .iter()
                        .map(|v| (v.label(), *v == state.filters.verdict))
                        .collect();
                    if let Some(at) = crate::screens::logs::widgets::segment(ui, theme, &items)
                        && let Some(v) = VerdictFilter::ALL.get(at)
                    {
                        state.filters.verdict = *v;
                    }
                }
                // The Open, Cleared, Dismissed segments sit at the right when they fit, else
                // right after the verdict segments (never drawn over them).
                let room = ui.available_width() - 10.0;
                if room >= segment_width(ui, &tab_items(state, true)) {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        tab_segments(ui, theme, state, true);
                    });
                } else {
                    tab_segments(ui, theme, state, false);
                }
            });
        });
    if state.filters != before {
        if state.filters.tab != before.tab {
            state.pane.close();
        }
        ui.ctx().request_repaint();
    }
}

/// The rows of the tab on show, or the card that says why there are none. Returns the row pressed.
fn rows(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    view: &SreView,
    open: &OpenList<'_>,
    selected: Option<&IssueId>,
) -> Option<(IssueId, RowPress)> {
    let theme = &ctx.theme;
    let mut pressed = None;
    match state.filters.tab {
        Tab::Open => {
            if open.groups.is_empty() {
                empty_open(ui, theme, open, state.filters.context.as_ref());
            } else {
                draw::columns(ui, theme);
                for group in &open.groups {
                    draw::group_heading(
                        ui,
                        theme,
                        &words::group_heading(group, &view.triage.status),
                    );
                    for issue in &group.rows {
                        let words = open_row(ctx, view, issue, selected);
                        let press = draw::issue_row(ui, theme, &words, true);
                        if press != RowPress::default() {
                            pressed = Some((issue.id.clone(), press));
                        }
                    }
                }
            }
            noise_button(ui, theme, state, open);
        }
        Tab::Cleared | Tab::Dismissed => {
            let done = model::done_list(&view.issues, &state.filters);
            if done.is_empty() {
                let title = match state.filters.tab {
                    Tab::Cleared => "Nothing cleared",
                    Tab::Dismissed | Tab::Open => "Nothing dismissed",
                };
                card(
                    ui,
                    theme,
                    Tone::Quiet,
                    egui_phosphor::regular::PULSE,
                    title,
                    &[],
                );
            } else {
                for issue in done {
                    let words = done_row(ctx, issue);
                    draw::issue_row(ui, theme, &words, false);
                }
            }
        }
    }
    footer(ui, theme, view);
    pressed
}

fn open_row<'a>(
    ctx: &ContentCtx<'_>,
    view: &SreView,
    issue: &'a Issue,
    selected: Option<&IssueId>,
) -> RowWords<'a> {
    let look = look(ctx, &issue.context);
    let group = Group::of(issue);
    let why = match group {
        Group::NotTriaged => model::not_triaged_reason(issue),
        Group::NeedsAttention | Group::CanWait | Group::Noise => None,
    };
    RowWords {
        severity: issue.severity,
        title: &issue.title,
        swatch: look.color,
        new: issue.is_new() && view.status.run != SreRun::Off,
        sub: format!(
            "{}, {} · {}",
            look.words(),
            namespace_words(issue),
            findings_words(issue.findings.len())
        ),
        chip: (verdict_chip(&ctx.theme.palette, group), group.label(), why),
        right: age_words(issue, ctx.view.now),
        selected: selected == Some(&issue.id),
    }
}

/// A Cleared or Dismissed row: its note says when, and the user's reason.
fn done_row<'a>(ctx: &ContentCtx<'_>, issue: &'a Issue) -> RowWords<'a> {
    let look = look(ctx, &issue.context);
    let zone = ctx.view.zone;
    let (word, note) = match &issue.state {
        IssueState::Cleared { since } => {
            ("Cleared", format!("Cleared {}", format_hms(*since, zone)))
        }
        IssueState::Dismissed { at, reason } => (
            "Dismissed",
            match reason {
                Some(reason) => format!("Dismissed by you at {}: {reason}", format_hms(*at, zone)),
                None => format!("Dismissed by you at {}", format_hms(*at, zone)),
            },
        ),
        IssueState::Open | IssueState::Snoozed { .. } | IssueState::Muted => ("", String::new()),
    };
    RowWords {
        severity: issue.severity,
        title: &issue.title,
        swatch: look.color,
        new: false,
        sub: format!("{}, {} · {note}", look.words(), namespace_words(issue)),
        chip: (Chip::idle(&ctx.theme.palette), word, None),
        right: String::new(),
        selected: false,
    }
}

/// No row to draw on the Open tab: nothing open, only noise open, or the filters hide the rest.
fn empty_open(ui: &mut Ui, theme: &Theme, open: &OpenList<'_>, context: Option<&ContextId>) {
    let icon = egui_phosphor::regular::PULSE;
    if !open.any_open {
        let line = match context {
            Some(c) => format!("The agent has no open issue on {}.", c.as_str()),
            None => "The agent has no open issue.".to_owned(),
        };
        card(ui, theme, Tone::Quiet, icon, "Nothing is open", &[line]);
    } else if open.noise > 0 {
        card(
            ui,
            theme,
            Tone::Quiet,
            icon,
            "Only issues triaged as noise are open",
            &[],
        );
    } else {
        let line = "The filters hide every open issue.".to_owned();
        card(
            ui,
            theme,
            Tone::Quiet,
            icon,
            "No open issues match",
            &[line],
        );
    }
}

/// "Show N hidden as noise", N being the noise rows the toggle would draw (All only).
fn noise_button(ui: &mut Ui, theme: &Theme, state: &mut State, open: &OpenList<'_>) {
    if open.noise == 0 || state.filters.verdict != VerdictFilter::All {
        return;
    }
    ui.add_space(10.0);
    let (icon, word) = if state.filters.noise {
        (
            egui_phosphor::regular::EYE_SLASH,
            "Hide the issues triaged as noise".to_owned(),
        )
    } else {
        (
            egui_phosphor::regular::EYE,
            format!("Show {} hidden as noise", open.noise),
        )
    };
    if draw::button(ui, theme, icon, &word) {
        state.filters.noise = !state.filters.noise;
        ui.ctx().request_repaint();
    }
}

fn footer(ui: &mut Ui, theme: &Theme, view: &SreView) {
    let by = view
        .triage
        .command
        .as_deref()
        .map_or_else(|| "the triage command's".to_owned(), |c| format!("{c}'s"));
    ui.add_space(12.0);
    draw::muted(
        ui,
        theme,
        &format!(
            "Found by detectors that run no model. Verdicts are {by} answers to \"does this need a \
             person now?\", shown as its words; the figures are KubeCortex AI's readings. Click a \
             row for its details, double click for the full page."
        ),
    );
}

/// The Off state (`SCREENS.sre` with the agent off), with the way to Settings > SRE agent, where
/// it is turned on.
fn off_card(ui: &mut Ui, theme: &Theme, state: &mut State) {
    ui.add_space(12.0);
    let mut pressed = false;
    card_with(
        ui,
        theme,
        Tone::Quiet,
        egui_phosphor::regular::PULSE,
        "The SRE agent is off",
        &[
            "When it is on, it watches the contexts you pick, finds problems without any model, \
           groups them by cause and, if you choose, asks your own AI command whether each one \
           needs a person. It never changes the cluster."
                .to_owned(),
        ],
        |ui| {
            ui.add_space(10.0);
            pressed = draw::primary(
                ui,
                theme,
                egui_phosphor::regular::GEAR_SIX,
                "Turn it on in Settings",
            );
        },
    );
    if pressed {
        state.actions.push(SreAction::OpenSettings);
        ui.ctx().request_repaint();
    }
}
