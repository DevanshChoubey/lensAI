//! The Compare screen (`SCREENS.compare` in `design/mock/index.html`, Wave 40): two objects of one
//! kind, side by side.
//!
//! - The pair is checked before anything is read (`Api::check_compare`): different kinds, the
//!   same object twice, or only one side picked are each a card that says so. Nothing is read.
//! - Two Secrets compare by key name and size only, with a verdict per key; no value reaches the
//!   screen (rule D7).
//! - Everything else is two YAML reads lined up by `kubecortex-core`: managed and noisy fields are
//!   counted and hidden until "Show managed and noisy fields"; Differences only hides the lines
//!   that are the same. Swap exchanges the sides.
//! - It is entered from the sidebar, from Compare in Pods once two rows are ticked, and from
//!   Compare with... on a Deployment, Service or `ConfigMap` pane; the last two arrive with side A
//!   set (`State::start`).

mod lines;
mod secrets;
#[cfg(test)]
mod tests;

use super::Feeds;
use super::checks_ui::{LineTone, line};
use super::states::{self, Tone};
use super::timeline::{bare_picker, seg};
use crate::shell::ContentCtx;
use crate::theme::Theme;
use egui::{Button, RichText, Ui};
use kubecortex_api::{Api, CompareAnswer, CompareError, Ticket, TicketPoll, Watch};
use kubecortex_core::compare::CompareRefusal;
use kubecortex_core::{
    ContextId, KindList, KindRow, NamespaceScope, ObjectRef, QueryResult, ResourceKind, SecretRow,
    sanitize_log_text,
};

/// The kinds Compare picks from, in the order of the kind drop-down.
const KINDS: [ResourceKind; 5] = [
    ResourceKind::Deployment,
    ResourceKind::Pod,
    ResourceKind::Service,
    ResourceKind::ConfigMap,
    ResourceKind::Secret,
];

/// One side's choice: a kind, and an object of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Slot {
    kind: Option<ResourceKind>,
    /// Namespace and name.
    pick: Option<(Option<String>, String)>,
}

impl Slot {
    /// A slot holding `of`.
    fn of(of: &ObjectRef) -> Self {
        Self {
            kind: Some(of.kind),
            pick: Some((of.namespace.clone(), of.name.clone())),
        }
    }

    fn object(&self, context: &ContextId) -> Option<ObjectRef> {
        let (namespace, name) = self.pick.clone()?;
        Some(ObjectRef {
            context: context.clone(),
            namespace,
            kind: self.kind?,
            name,
        })
    }
}

/// What the Compare screen remembers.
#[derive(Default)]
pub(crate) struct State {
    context: Option<ContextId>,
    a: Slot,
    b: Slot,
    show_noisy: bool,
    differences_only: bool,
    /// The pair whose answer is in `answer` or being read.
    asked: Option<(ObjectRef, ObjectRef)>,
    ticket: Option<Ticket<Result<CompareAnswer, CompareError>>>,
    answer: Option<Result<CompareAnswer, CompareError>>,
    /// One watch per list a side picks from: A and B may want Services and `ConfigMaps` at once,
    /// and one shared slot would restart them in turn, every frame, so neither ever answered.
    kinds_watch: Vec<(KindList, Watch<KindRow>)>,
    secrets_watch: Option<Watch<SecretRow>>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("a", &self.a)
            .field("b", &self.b)
            .finish_non_exhaustive()
    }
}

impl Clone for State {
    /// Reads and watches are not copied: the copy asks again.
    fn clone(&self) -> Self {
        Self {
            context: self.context.clone(),
            a: self.a.clone(),
            b: self.b.clone(),
            show_noisy: self.show_noisy,
            differences_only: self.differences_only,
            asked: None,
            ticket: None,
            answer: None,
            kinds_watch: Vec::new(),
            secrets_watch: None,
        }
    }
}

impl State {
    /// Opens the screen with side A set to `a`, and side B to `b` when given: the entry points
    /// (Compare in Pods, Compare with... on a pane).
    pub(crate) fn start(&mut self, a: &ObjectRef, b: Option<&ObjectRef>) {
        // The sides belong to `a`'s context: recorded so the first draw there keeps them.
        self.context = Some(a.context.clone());
        self.a = Slot::of(a);
        self.b = b.map_or_else(
            || Slot {
                kind: Some(a.kind),
                pick: None,
            },
            Slot::of,
        );
        self.asked = None;
        self.ticket = None;
        self.answer = None;
    }

    fn swap(&mut self) {
        std::mem::swap(&mut self.a, &mut self.b);
        self.asked = None;
        self.ticket = None;
        self.answer = None;
    }

    fn reset_for(&mut self, context: &ContextId) {
        if self.context.as_ref() != Some(context) {
            *self = Self {
                context: Some(context.clone()),
                ..Self::default()
            };
        }
    }

    /// Starts the read when the pair is new and may be compared; takes an answer that arrived.
    fn refresh(&mut self, api: &Api, context: &ContextId) {
        if let Some(ticket) = &mut self.ticket {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(answer) => {
                    self.answer = Some(answer);
                    self.ticket = None;
                }
                TicketPoll::Lost => self.ticket = None,
            }
        }
        let (Some(a), Some(b)) = (self.a.object(context), self.b.object(context)) else {
            self.asked = None;
            self.answer = None;
            return;
        };
        if self.asked.as_ref() == Some(&(a.clone(), b.clone())) {
            return;
        }
        self.answer = None;
        self.ticket = Some(api.compare(&a, &b));
        self.asked = Some((a, b));
    }
}

/// Names from a read: `None` while it has not answered or has no rows to give.
fn names_in<T>(
    result: Option<&QueryResult<Vec<T>>>,
    name: impl Fn(&T) -> (Option<String>, String),
) -> Option<Vec<(Option<String>, String)>> {
    match result? {
        QueryResult::Value(s) => Some(s.value.iter().map(name).collect()),
        QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}

/// The objects a kind's picker offers: (namespace, name), sorted; `None` while they are read.
fn candidates(
    state: &mut State,
    feeds: &Feeds<'_>,
    context: &ContextId,
    kind: ResourceKind,
) -> Option<Vec<(Option<String>, String)>> {
    let mut out = if kind == ResourceKind::Deployment {
        names_in(feeds.deployments.result, |d| {
            (Some(d.namespace.clone()), d.name.clone())
        })?
    } else if kind == ResourceKind::Pod {
        names_in(feeds.pods.result, |p| {
            (Some(p.namespace.clone()), p.name.clone())
        })?
    } else if kind == ResourceKind::Service || kind == ResourceKind::ConfigMap {
        let list = if kind == ResourceKind::Service {
            KindList::Services
        } else {
            KindList::ConfigMaps
        };
        if !state.kinds_watch.iter().any(|(l, _)| *l == list) {
            let watch = feeds.api.watch_kind(context, list, NamespaceScope::All);
            state.kinds_watch.push((list, watch));
        }
        let latest = state
            .kinds_watch
            .iter()
            .find(|(l, _)| *l == list)?
            .1
            .latest()?;
        names_in(Some(&*latest), |r| (r.namespace.clone(), r.name.clone()))?
    } else if kind == ResourceKind::Secret {
        let watch = state
            .secrets_watch
            .get_or_insert_with(|| feeds.api.watch_secrets(context, NamespaceScope::All));
        let latest = watch.latest()?;
        names_in(Some(&*latest), |r| {
            (Some(r.namespace.clone()), r.name.clone())
        })?
    } else {
        Vec::new()
    };
    out.sort();
    Some(out)
}

fn pick_value(pick: &(Option<String>, String)) -> String {
    match &pick.0 {
        Some(ns) => format!("{ns}/{}", pick.1),
        None => pick.1.clone(),
    }
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn slot_ui(
    ui: &mut Ui,
    theme: &Theme,
    side: &str,
    slot: &mut Slot,
    names: Option<&[(Option<String>, String)]>,
) -> bool {
    let p = theme.palette;
    let mut changed = false;
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, p.line))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!("Object {side}"))
                    .size(11.5)
                    .color(p.ink_3),
            );
            ui.horizontal(|ui| {
                // Two selects share the box, as in the mock: half the width each.
                let half = ((ui.available_width() - 40.0) / 2.0).max(120.0);
                let kinds: Vec<(String, String)> =
                    std::iter::once((String::new(), "Kind…".to_owned()))
                        .chain(KINDS.iter().map(|k| (k.to_string(), k.to_string())))
                        .collect();
                let current = slot.kind.map_or_default(|k| k.to_string());
                if let Some(v) = bare_picker(
                    ui,
                    (
                        &format!("cmp-{side}-kind"),
                        &format!("Kind of object {side}"),
                    ),
                    &current,
                    &kinds,
                    half,
                ) {
                    slot.kind = KINDS.iter().copied().find(|k| k.to_string() == v);
                    slot.pick = None;
                    changed = true;
                }
                let options: Vec<(String, String)> = names
                    .unwrap_or(&[])
                    .iter()
                    .map(|n| (pick_value(n), pick_value(n)))
                    .collect();
                let cur = slot.pick.as_ref().map_or_default(pick_value);
                let label = format!("Name of object {side}");
                let placeholder = if slot.kind.is_none() {
                    "Pick a kind first"
                } else if names.is_none() {
                    "Reading names…"
                } else {
                    "Pick one…"
                };
                let mut shown = options.clone();
                if cur.is_empty() {
                    shown.insert(0, (String::new(), placeholder.to_owned()));
                }
                if let Some(v) = bare_picker(
                    ui,
                    (&format!("cmp-{side}-name"), &label),
                    &cur,
                    &shown,
                    half,
                ) {
                    slot.pick = names
                        .unwrap_or(&[])
                        .iter()
                        .find(|n| pick_value(n) == v)
                        .cloned();
                    changed = true;
                }
            });
        });
    changed
}

/// What the screen can say before or instead of a comparison: the card for a pair that is not
/// one. `None` when the pair may be compared.
fn refusal(left: &Slot, right: &Slot, context: &ContextId) -> Option<Refusal> {
    match (left.object(context), right.object(context)) {
        (Some(first), Some(second)) => match Api::check_compare(&first, &second) {
            Ok(()) => None,
            Err(refused) => Some(Refusal::Pair(refused)),
        },
        (Some(only), None) => Some(Refusal::OnlyOne(format!(
            "Object A is {} {}; pick B.",
            only.kind, only.name
        ))),
        (None, Some(only)) => Some(Refusal::OnlyOne(format!(
            "Object B is {} {}; pick A.",
            only.kind, only.name
        ))),
        (None, None) => Some(Refusal::OnlyOne(String::new())),
    }
}

enum Refusal {
    Pair(CompareRefusal),
    OnlyOne(String),
}

/// Draws the Compare screen's body.
pub(crate) fn show(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut State, feeds: &Feeds<'_>) {
    let theme = ctx.theme;
    let p = theme.palette;
    let Some(context) = ctx.view.current.cloned() else {
        ui.label(RichText::new("Open a context to compare its objects.").color(p.ink_3));
        return;
    };
    state.reset_for(&context);
    state.refresh(feeds.api, &context);
    if state.ticket.is_some() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    let both = state.a.object(&context).is_some() && state.b.object(&context).is_some();
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if both {
                let r = ui.add(Button::new(format!(
                    "{} Swap",
                    egui_phosphor::regular::ARROWS_LEFT_RIGHT
                )));
                // The accessible name is the word; the icon glyph is decoration.
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Swap"));
                if r.clicked() {
                    state.swap();
                }
            }
        });
    });
    let (na, nb) = (
        state
            .a
            .kind
            .and_then(|k| candidates(state, feeds, &context, k)),
        state
            .b
            .kind
            .and_then(|k| candidates(state, feeds, &context, k)),
    );
    let mut changed = false;
    ui.columns(2, |cols| {
        if let [left, right] = cols {
            changed |= slot_ui(left, &theme, "A", &mut state.a, na.as_deref());
            changed |= slot_ui(right, &theme, "B", &mut state.b, nb.as_deref());
        }
    });
    let _ = changed;
    ui.add_space(8.0);
    if let Some(refusal) = refusal(&state.a, &state.b, &context) {
        refuse(ui, &theme, state, &refusal);
        return;
    }
    match (&state.answer, state.ticket.is_some()) {
        (None, _) => {
            ui.label(RichText::new("Reading both objects\u{2026}").color(p.ink_3));
        }
        (Some(Err(e)), _) => failed(ui, &theme, e),
        (Some(Ok(CompareAnswer::Secrets(c))), _) => {
            let names = names_of(state, &context);
            secrets::show(ui, &theme, c, &names);
        }
        (Some(Ok(CompareAnswer::Objects(c))), _) => {
            let names = names_of(state, &context);
            let c = c.clone();
            lines::show(ui, &theme, state, &c, &names);
        }
    }
}

fn names_of(state: &State, context: &ContextId) -> (String, String) {
    let name = |s: &Slot| {
        s.object(context)
            .map_or_default(|o| format!("{} {}", o.kind, sanitize_log_text(o.name)))
    };
    (name(&state.a), name(&state.b))
}

fn failed(ui: &mut Ui, theme: &Theme, error: &CompareError) {
    let (icon, title) = match error {
        CompareError::Refused(_) => (egui_phosphor::regular::PROHIBIT, "These cannot be compared"),
        CompareError::Read(_) => (
            egui_phosphor::regular::WARNING,
            "An object could not be read",
        ),
        CompareError::Unsupported(_) => (egui_phosphor::regular::INFO, "Not supported here"),
        CompareError::Unparsable { .. } => (
            egui_phosphor::regular::WARNING,
            "An object could not be understood",
        ),
    };
    states::card(
        ui,
        theme,
        Tone::Warn,
        icon,
        title,
        &[sanitize_log_text(error.to_string())],
    );
}

fn refuse(ui: &mut Ui, theme: &Theme, state: &mut State, refusal: &Refusal) {
    match refusal {
        Refusal::OnlyOne(hint) => states::card(
            ui,
            theme,
            Tone::Quiet,
            egui_phosphor::regular::GIT_DIFF,
            "Pick two objects of the same kind",
            &[format!(
                "Tick two pods in Pods and press Compare, use Compare with\u{2026} on a Deployment, Service or ConfigMap, or pick them above. {hint}"
            )],
        ),
        Refusal::Pair(CompareRefusal::DifferentKinds {
            a,
            a_name,
            b,
            b_name,
        }) => {
            let (a, b) = (*a, *b);
            let text = format!(
                "{a} {} and {b} {} have different fields, so lining them up would show noise, not differences. Change one side so both are the same kind. Nothing was read.",
                sanitize_log_text(a_name.clone()),
                sanitize_log_text(b_name.clone())
            );
            states::card_with(
                ui,
                theme,
                Tone::Warn,
                egui_phosphor::regular::PROHIBIT,
                "Different kinds cannot be compared",
                &[text],
                |ui| {
                    ui.horizontal(|ui| {
                        if ui.button(format!("Make B a {a}")).clicked() {
                            state.b = Slot {
                                kind: Some(a),
                                pick: None,
                            };
                        }
                        if ui.button(format!("Make A a {b}")).clicked() {
                            state.a = Slot {
                                kind: Some(b),
                                pick: None,
                            };
                        }
                    });
                },
            );
        }
        Refusal::Pair(
            r @ (CompareRefusal::SameObject { .. } | CompareRefusal::KindNotComparable { .. }),
        ) => {
            states::card(
                ui,
                theme,
                Tone::Quiet,
                egui_phosphor::regular::EQUALS,
                "These cannot be compared",
                &[format!(
                    "{r}. Change B to compare it with another object of the same kind. Nothing was read."
                )],
            );
        }
    }
    let _ = line;
    let _ = LineTone::Info;
}
