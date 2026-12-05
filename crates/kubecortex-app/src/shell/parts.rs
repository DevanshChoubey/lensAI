//! What a list says when it was read from several namespaces and they differ (Wave 23, Z3 to Z6):
//! one is refused, dropped, or still connecting. The words are worked out here once, so the pill,
//! the note under the bar, the namespace field and the rows say the same.
//!
//! [`pill`] and [`note`] are plain data (tested without a UI); [`draw`] draws the note.

use super::freshness::{FreshnessOpts, request_refresh};
use super::scope::{self, join_and};
use super::time::{ClockZone, format_hm};
use crate::theme::{self, Theme};
use egui::{
    Context, CornerRadius, FontFamily, FontId, Frame, Id, Margin, RichText, TextFormat, Ui,
    text::LayoutJob,
};
use egui_phosphor::regular::{CIRCLE_NOTCH, CLOCK, LOCK_SIMPLE, WARNING};
use kubecortex_core::{
    ContextId, Freshness, NamespacePart, NamespaceScope, PartState, QueryError, QueryErrorKind,
    ResultScope,
};

/// How one namespace in scope differs from a live one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Odd {
    /// RBAC refused it.
    NoAccess,
    /// It could not be read for another reason.
    NotRead,
    /// It answered, but not with everything that was asked.
    InPart,
    /// It has not answered yet.
    Connecting,
    /// Its watch dropped at this time, as `HH:MM`; its rows are the last state seen.
    Stale(String),
}

impl Odd {
    /// The words beside the namespace in the list and in the tooltip of "+2".
    pub(crate) fn words(&self) -> String {
        match self {
            Self::NoAccess => "no access".to_owned(),
            Self::NotRead => "not read".to_owned(),
            Self::InPart => "read in part".to_owned(),
            Self::Connecting => "connecting".to_owned(),
            Self::Stale(at) => format!("stale since {at}"),
        }
    }

    /// Whether rows of it are on screen and are all that were seen, so they can be counted.
    pub(crate) fn has_count(&self) -> bool {
        match self {
            Self::Stale(_) => true,
            Self::NoAccess | Self::NotRead | Self::InPart | Self::Connecting => false,
        }
    }
}

/// How `part` differs, or `None` when it answered in full and is not stale.
fn odd(part: &NamespacePart, zone: ClockZone) -> Option<Odd> {
    match &part.state {
        PartState::Answered { missing, .. } if !missing.is_empty() => Some(Odd::InPart),
        PartState::Answered { freshness, .. } => match freshness {
            Freshness::Live | Freshness::Snapshot { .. } => None,
            Freshness::Stale { since } => Some(Odd::Stale(format_hm(*since, zone))),
        },
        PartState::Connecting => Some(Odd::Connecting),
        PartState::Failed { kind, .. } => Some(if *kind == QueryErrorKind::Forbidden {
            Odd::NoAccess
        } else {
            Odd::NotRead
        }),
        PartState::Unsupported { .. } => Some(Odd::NotRead),
    }
}

/// The parts of a result read from several namespaces, when any of them differs.
fn parts_of(scope: &ResultScope) -> Option<&[NamespacePart]> {
    match scope {
        ResultScope::Namespaces { parts } => Some(parts),
        ResultScope::Complete | ResultScope::Partial { .. } => None,
    }
}

/// The words of the pill: its state, and the count when there is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pill {
    /// "Partial", "Connecting" or "Part stale".
    pub lead: &'static str,
    /// "· 7+ pods", or nothing when there is no count.
    pub tail: String,
}

/// The pill for a result whose namespaces differ. Something that cannot be read outranks something
/// that has not answered, and both outrank an old part; with any of the first two the count is
/// only a lower bound (rule A1: never exact when part is unknown).
pub(super) fn pill(scope: &ResultScope, opts: &FreshnessOpts<'_>) -> Option<Pill> {
    let parts = parts_of(scope)?;
    let odd: Vec<Odd> = parts.iter().filter_map(|p| odd(p, opts.zone)).collect();
    let unread = odd
        .iter()
        .any(|o| matches!(o, Odd::NoAccess | Odd::NotRead | Odd::InPart));
    let count = counted(opts);
    let more = count.map_or_else(String::new, |(n, noun)| format!("\u{b7} {n}+ {noun}"));
    if unread {
        return Some(Pill {
            lead: "Partial",
            tail: more,
        });
    }
    if odd.contains(&Odd::Connecting) {
        let tail = if more.is_empty() {
            more
        } else {
            format!("{more} so far")
        };
        return Some(Pill {
            lead: "Connecting",
            tail,
        });
    }
    (!odd.is_empty()).then(|| Pill {
        lead: "Part stale",
        tail: count.map_or_else(String::new, |(n, noun)| format!("\u{b7} {n} {noun}")),
    })
}

/// "7 pods" as its number and noun; `None` when the list does not count rows, and for none: "0+"
/// says nothing.
fn counted<'a>(opts: &FreshnessOpts<'a>) -> Option<(usize, &'a str)> {
    let (number, noun) = opts.what.split_once(' ')?;
    let number = number.parse().ok().filter(|n| *n > 0)?;
    (!opts.rows.is_empty()).then_some((number, noun))
}

/// A button of the note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Action {
    /// Take these namespaces out of the scope.
    Remove(Vec<String>),
    /// Start the watches again.
    Reconnect,
}

impl Action {
    fn label(&self) -> String {
        match self {
            Self::Remove(names) => match names.as_slice() {
                [one] => format!("Remove {one}"),
                more => format!("Remove {} namespaces", more.len()),
            },
            Self::Reconnect => "Reconnect".to_owned(),
        }
    }
}

/// The note under the bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PartsNote {
    /// Its icon.
    pub icon: &'static str,
    /// Its words; the parts that are `true` are bold.
    pub text: Vec<(String, bool)>,
    /// Its buttons.
    pub actions: Vec<Action>,
}

/// The namespaces of a list, sorted into what the note says about them.
#[derive(Default)]
struct Sorted {
    refused: Vec<String>,
    /// Not read for another reason: the namespace and why.
    failed: Vec<(String, String)>,
    /// Read in part: the namespace and what is missing.
    in_part: Vec<(String, String)>,
    connecting: Vec<String>,
    /// The namespace and the time its watch dropped.
    stale: Vec<(String, String)>,
    current: Vec<String>,
}

impl Sorted {
    fn of(parts: &[NamespacePart], zone: ClockZone) -> Self {
        let mut out = Self::default();
        for part in parts {
            let name = part.namespace.clone();
            match odd(part, zone) {
                None => out.current.push(name),
                Some(Odd::Stale(at)) => out.stale.push((name, at)),
                Some(Odd::Connecting) => out.connecting.push(name),
                Some(Odd::NoAccess) => out.refused.push(name),
                Some(Odd::NotRead) => out.failed.push((name, why(&part.state))),
                Some(Odd::InPart) => out.in_part.push((name, why(&part.state))),
            }
        }
        out
    }

    /// The namespaces whose rows are on screen.
    fn with_rows(&self) -> Vec<String> {
        let stale = self.stale.iter().chain(&self.in_part);
        let stale = stale.map(|(name, _)| name.clone());
        self.current.iter().cloned().chain(stale).collect()
    }
}

/// Why a part is [`Odd::NotRead`].
fn why(state: &PartState) -> String {
    match state {
        PartState::Answered { missing, .. } => missing.join(", "),
        PartState::Failed { message, kind } if message.is_empty() => kind.to_string(),
        PartState::Failed { message, .. } => message.trim_end_matches('.').to_owned(),
        PartState::Unsupported { reason } => reason.trim_end_matches('.').to_owned(),
        PartState::Connecting => "no answer yet".to_owned(),
    }
}

/// "is" or "are" for a list of names.
fn is(names: &[String]) -> &'static str {
    if names.len() == 1 { "is" } else { "are" }
}

/// The note for a result whose namespaces differ; `None` when none does.
pub(super) fn note(scope: &ResultScope, opts: &FreshnessOpts<'_>) -> Option<PartsNote> {
    let s = Sorted::of(parts_of(scope)?, opts.zone);
    let count = counted(opts);
    let rows = format!("list {}", opts.rows);
    let mut text: Vec<(String, bool)> = Vec::new();
    let mut say = |words: String, bold: bool| text.push((words, bold));
    if !s.refused.is_empty() {
        let what = if opts.rows.is_empty() {
            "read all of this"
        } else {
            rows.as_str()
        };
        say(format!("Your account cannot {what} in "), false);
        say(join_and(&s.refused), true);
        say(". ".to_owned(), false);
    }
    for (name, why) in &s.failed {
        say(name.clone(), true);
        say(format!(" could not be read ({why}). "), false);
    }
    for (name, what) in &s.in_part {
        say(name.clone(), true);
        say(format!(" was read in part. Missing: {what}. "), false);
    }
    if !s.connecting.is_empty() {
        say(join_and(&s.connecting), true);
        let verb = if s.connecting.len() == 1 {
            "has"
        } else {
            "have"
        };
        say(format!(" {verb} not answered yet. "), false);
    }
    let unread = !s.refused.is_empty() || !s.failed.is_empty() || !s.in_part.is_empty();
    let from = s.with_rows();
    if (unread || !s.connecting.is_empty()) && !from.is_empty() {
        let rows = match count {
            Some((1, noun)) => format!("The 1 {noun} below is"),
            Some((n, noun)) => format!("The {n} {noun} below are"),
            None => "What is shown is".to_owned(),
        };
        let more = if unread { "; there may be more" } else { "" };
        say(format!("{rows} from {}{more}. ", join_and(&from)), false);
    }
    stale_words(&s, &mut say);
    if let Some(last) = text.last_mut() {
        last.0.truncate(last.0.trim_end().len());
    }
    let mut actions = Vec::new();
    if !s.refused.is_empty() && !from.is_empty() {
        actions.push(Action::Remove(s.refused.clone()));
    }
    if !s.stale.is_empty() || !s.failed.is_empty() {
        actions.push(Action::Reconnect);
    }
    let icon = if !s.refused.is_empty() {
        LOCK_SIMPLE
    } else if unread {
        WARNING
    } else if !s.connecting.is_empty() {
        CIRCLE_NOTCH
    } else {
        CLOCK
    };
    (!text.is_empty()).then_some(PartsNote {
        icon,
        text,
        actions,
    })
}

/// "payments stopped updating at 14:05. Its rows are marked; checkout and ledger-sync are live."
fn stale_words(s: &Sorted, say: &mut impl FnMut(String, bool)) {
    let Some((_, first)) = s.stale.first() else {
        return;
    };
    if s.stale.iter().all(|(_, at)| at == first) {
        let names: Vec<String> = s.stale.iter().map(|(name, _)| name.clone()).collect();
        say(join_and(&names), true);
        say(format!(" stopped updating at {first}. "), false);
    } else {
        for (name, at) in &s.stale {
            say(name.clone(), true);
            say(format!(" stopped updating at {at}. "), false);
        }
    }
    let its = if s.stale.len() == 1 { "Its" } else { "Their" };
    let live = if s.current.is_empty() {
        String::new()
    } else {
        format!("; {} {} live", join_and(&s.current), is(&s.current))
    };
    say(format!("{its} rows are marked{live}."), false);
}

/// The space between two parts of the note, and its icon's size.
const GAP: f32 = 10.0;
const ICON: f32 = 16.0;

/// Draws the note (`.note23`): the icon, the words and the buttons, in an amber bar. `context` and
/// `scope` are what a Remove changes.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn draw(
    ui: &mut Ui,
    theme: &Theme,
    note: &PartsNote,
    (context, scope): (Option<&ContextId>, &NamespaceScope),
) {
    let p = &theme.palette;
    let mut job = LayoutJob::default();
    for (words, bold) in &note.text {
        let font = if *bold {
            theme::semibold_font(12.5)
        } else {
            FontId::new(12.5, FontFamily::Proportional)
        };
        job.append(words, 0.0, TextFormat::simple(font, p.ink));
    }
    ui.add_space(12.0);
    Frame::new()
        .fill(p.warn_soft)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            let width = ui.available_width();
            // The words wrap in what the buttons and the icon leave.
            let font = egui::TextStyle::Button.resolve(ui.style());
            let padding = ui.spacing().button_padding.x * 2.0 + GAP;
            let buttons: f32 = note
                .actions
                .iter()
                .map(|a| {
                    let words = ui.painter().layout_no_wrap(a.label(), font.clone(), p.ink);
                    words.size().x + padding
                })
                .sum();
            job.wrap.max_width = (width - buttons - ICON - GAP).max(120.0);
            let words = ui.painter().layout_job(job);
            let size = egui::vec2(width, words.size().y.max(ui.spacing().interact_size.y));
            let from_right = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(size, from_right, |ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for action in note.actions.iter().rev() {
                    if ui.button(action.label()).clicked() {
                        act(ui.ctx(), action, (context, scope));
                    }
                }
                let from_left = egui::Layout::left_to_right(egui::Align::Center);
                ui.with_layout(from_left, |ui| {
                    ui.label(RichText::new(note.icon).size(ICON).color(p.warn));
                    ui.label(words);
                });
            });
        });
}

/// Does what a button of the note says.
fn act(ctx: &Context, action: &Action, (context, scope): (Option<&ContextId>, &NamespaceScope)) {
    match action {
        Action::Remove(names) => {
            let left = names.iter().fold(scope.clone(), |s, name| s.without(name));
            scope::pick(ctx, context, left);
        }
        Action::Reconnect => request_refresh(ctx),
    }
}

/// What the list drawn this pass knows about the namespaces in scope.
#[derive(Debug, Clone, Default)]
struct Told {
    pass: u64,
    odd: Vec<(String, Odd)>,
}

const TOLD: &str = "namespace-parts";

/// Keeps how the namespaces of the list drawn this pass differ, for the rows and the field.
pub(super) fn tell(ctx: &Context, scope: &ResultScope, zone: ClockZone) {
    let odd = parts_of(scope)
        .unwrap_or_default()
        .iter()
        .filter_map(|part| Some((part.namespace.clone(), odd(part, zone)?)))
        .collect();
    put(ctx, odd);
}

/// Keeps that every namespace in `scope` was refused.
pub(super) fn tell_refused(ctx: &Context, scope: &NamespaceScope) {
    let refused = scope
        .names()
        .iter()
        .map(|n| (n.clone(), Odd::NoAccess))
        .collect();
    put(ctx, refused);
}

fn put(ctx: &Context, odd: Vec<(String, Odd)>) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::new(TOLD), Told { pass, odd }));
}

/// How `namespace` differs in the list drawn this pass; `None` when it does not, or no list said.
pub(crate) fn odd_now(ctx: &Context, namespace: &str) -> Option<Odd> {
    let told = ctx.data(|d| d.get_temp::<Told>(Id::new(TOLD)))?;
    if told.pass != ctx.cumulative_pass_nr() {
        return None;
    }
    let found = told.odd.into_iter().find(|(name, _)| name == namespace);
    found.map(|(_, odd)| odd)
}

/// Whether the namespaces of the list drawn this pass differ.
pub(crate) fn differ_now(ctx: &Context) -> bool {
    let told = ctx.data(|d| d.get_temp::<Told>(Id::new(TOLD)));
    told.is_some_and(|t| t.pass == ctx.cumulative_pass_nr() && !t.odd.is_empty())
}

/// Whether every namespace of a scope of several was refused (Z6).
pub(super) fn all_refused(error: &QueryError, scope: &NamespaceScope) -> bool {
    error.kind == QueryErrorKind::Forbidden
        && error.target.namespace.is_none()
        && scope.names().len() > 1
}
