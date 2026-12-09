//! Right-click menus (Wave 22 Y6): how a menu is drawn and driven from the keyboard, and the menus
//! of the objects, namespaces and screens the app shows. Ctrl+click (Cmd+click) and a middle click
//! open in a new tab without the menu.
//!
//! - A menu belongs to the object it was opened on. A list can reorder under an open menu, so the
//!   object is remembered when the menu opens, never read again from the row.
//! - What was chosen waits in the egui context ([`take`]); the app carries it out in the same
//!   frame, and drops it when it names another context's object.

use crate::jobs::{self, Job};
use crate::shell::{NavItem, mid_fit};
use egui::{Button, Id, Key, Modifiers, Popup, PopupCloseBehavior, Response, RichText, Ui, Vec2};
use egui_phosphor::regular::{
    ARROW_RIGHT, COPY, FUNNEL_SIMPLE, MINUS, PLUS, PLUS_SQUARE, SCROLL, SIDEBAR_SIMPLE, TERMINAL,
};
use kubecortex_core::{ContextId, GatedPatchTarget, NamespaceScope, ObjectRef, ResourceKind};

/// A menu's width.
const WIDTH: f32 = 250.0;
/// The shortcut shown beside "Open in new tab".
pub(crate) const NEW_TAB_KEYS: &str = if cfg!(target_os = "macos") {
    "Cmd+click"
} else {
    "Ctrl+click"
};

/// One line of a menu.
#[derive(Debug, Clone)]
pub(crate) enum Line<T> {
    /// Something to choose.
    Item {
        /// Its icon.
        icon: &'static str,
        /// Its words.
        words: String,
        /// The keys that do the same, drawn on the right; empty for none.
        keys: &'static str,
        /// What choosing it means.
        choice: T,
    },
    /// A line between two groups.
    Separator,
}

impl<T> Line<T> {
    /// An item with no shortcut.
    pub(crate) fn item(icon: &'static str, words: impl Into<String>, choice: T) -> Self {
        Self::keyed(icon, words, "", choice)
    }

    /// An item that says its shortcut.
    pub(crate) fn keyed(
        icon: &'static str,
        words: impl Into<String>,
        keys: &'static str,
        choice: T,
    ) -> Self {
        Self::Item {
            icon,
            words: words.into(),
            keys,
            choice,
        }
    }
}

fn open_id() -> Id {
    Id::new("context-menu-open")
}

/// Whether a menu was on screen in the last frame: its keys are then not the screen's.
pub(crate) fn is_open(ctx: &egui::Context) -> bool {
    let drawn = ctx.data(|d| d.get_temp::<u64>(open_id()));
    drawn.is_some_and(|pass| pass.saturating_add(1) >= ctx.cumulative_pass_nr())
}

/// Draws the menu of `response` while it is open (a right click opens it), and returns what was
/// chosen. `lines` is asked only while it is.
pub(crate) fn show<T>(
    response: &Response,
    heading: &str,
    lines: impl FnOnce() -> Vec<Line<T>>,
) -> Option<T> {
    let mut chosen = None;
    Popup::context_menu(response)
        .close_behavior(PopupCloseBehavior::CloseOnClick)
        .show(|ui| {
            let pass = ui.ctx().cumulative_pass_nr();
            ui.ctx().data_mut(|d| d.insert_temp(open_id(), pass));
            ui.set_width(WIDTH);
            let font = egui::FontId::proportional(11.5);
            let heading = mid_fit(ui.painter(), heading, &font, WIDTH);
            ui.label(RichText::new(heading).font(font).weak());
            let mut items = Vec::new();
            for line in lines() {
                match line {
                    Line::Separator => {
                        ui.separator();
                    }
                    Line::Item {
                        icon,
                        words,
                        keys,
                        choice,
                    } => {
                        let mut button = Button::new(format!("{icon}  {words}"))
                            .min_size(Vec2::new(WIDTH, 0.0))
                            .truncate();
                        if !keys.is_empty() {
                            button = button.shortcut_text(keys);
                        }
                        let button = ui.add(button);
                        if button.clicked() {
                            chosen = Some(choice);
                        }
                        items.push(button);
                    }
                }
            }
            arrow_keys(ui, &items);
        });
    chosen
}

/// The arrow keys move over the items and wrap round; Enter chooses (egui's own), Esc closes.
fn arrow_keys(ui: &Ui, items: &[Response]) {
    let (down, up) = ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
        )
    });
    if !(down || up) {
        return;
    }
    let at = items.iter().position(Response::has_focus);
    let last = items.len().saturating_sub(1);
    let next = match (at, down) {
        (None, true) => 0,
        (None, false) => last,
        (Some(at), true) if at == last => 0,
        (Some(at), true) => at.saturating_add(1),
        (Some(at), false) => at.checked_sub(1).unwrap_or(last),
    };
    // egui would move the focus once more, from the item that has just got it.
    ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    if let Some(item) = items.get(next) {
        item.request_focus();
    }
}

/// Whether `response` was clicked so as to open in a new tab.
pub(crate) fn wants_new_tab(response: &Response) -> bool {
    response.middle_clicked() || (response.clicked() && response.ctx.input(|i| i.modifiers.command))
}

/// What the app is asked to do by a menu or its shortcut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    /// Open a pod's page in the current tabs, as a click on a link to it does.
    Open(ObjectRef),
    /// Open the object in a tab of its own on the screen `item`.
    ObjectTab {
        /// The screen that shows the object.
        item: NavItem,
        /// The object.
        object: ObjectRef,
        /// A pod's logs rather than its overview.
        logs: bool,
    },
    /// Open Namespaces at this namespace.
    NamespaceTab(ObjectRef),
    /// Scope the lists to this namespace.
    Scope(ObjectRef),
    /// Scope the lists to this namespace as well as the ones in scope (Wave 23, Z8).
    AddToScope(ObjectRef),
    /// Take this namespace out of the scope.
    RemoveFromScope(ObjectRef),
    /// Open a screen in a kept tab.
    ScreenTab(NavItem),
    /// Do this to the object (Wave 24).
    Do(Job, ObjectRef),
    /// Delete an object of a custom kind.
    DeleteCustom(GatedPatchTarget),
    /// Open the SRE agent's issue as its page ("Open issue" on a Problems row).
    OpenIssue(kubecortex_core::sre::IssueId),
    /// "Ask in your AI CLI" about this object; `problem` when asked from a Problems row.
    AiCli {
        /// The object.
        object: ObjectRef,
        /// Whether the row was a problem.
        problem: bool,
    },
}

fn asks_id() -> Id {
    Id::new("context-menu-asks")
}

/// Asks the app to do this in the same frame.
pub(crate) fn ask(ctx: &egui::Context, ask: Ask) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<Ask>>(asks_id()).push(ask);
    });
}

/// What was asked since the last call.
pub(crate) fn take(ctx: &egui::Context) -> Vec<Ask> {
    ctx.data_mut(|d| d.remove_temp(asks_id()))
        .unwrap_or_default()
}

fn context_id() -> Id {
    Id::new("context-menu-context")
}

/// Says which context this frame's screens are drawn for, so a link's menu can name its object.
pub(crate) fn set_context(ctx: &egui::Context, context: Option<&ContextId>) {
    ctx.data_mut(|d| d.insert_temp(context_id(), context.cloned()));
}

fn scope_id() -> Id {
    Id::new("context-menu-scope")
}

/// Says which namespaces are in scope this frame, so a namespace's menu can offer to add or remove
/// it.
pub(crate) fn set_scope(ctx: &egui::Context, scope: &NamespaceScope) {
    ctx.data_mut(|d| d.insert_temp(scope_id(), scope.clone()));
}

/// The line that adds `name` to the namespaces in scope or takes it out of them (Z8): none when the
/// scope is all namespaces, this one only, or full.
fn scope_line(scope: &NamespaceScope, name: &str) -> Option<Line<Choice>> {
    let names = scope.names();
    if names.iter().any(|n| n == name) {
        let remove = format!("Remove {name} from the scope");
        return (names.len() > 1).then(|| Line::item(MINUS, remove, Choice::Remove));
    }
    let add = format!("Add {name} to the scope");
    (!names.is_empty() && !scope.is_full()).then(|| Line::item(PLUS, add, Choice::Add))
}

/// The object of the context on show with this kind and name.
fn here(
    ctx: &egui::Context,
    kind: ResourceKind,
    namespace: Option<&str>,
    name: &str,
) -> Option<ObjectRef> {
    let context = ctx.data(|d| d.get_temp::<Option<ContextId>>(context_id()))??;
    Some(ObjectRef {
        context,
        namespace: namespace.map(str::to_owned),
        kind,
        name: name.to_owned(),
    })
}

/// `object`, or the one the open menu of `response` was opened on.
fn subject(response: &Response, object: &ObjectRef) -> ObjectRef {
    let id = response.id.with("menu-object");
    if response.secondary_clicked() {
        response.ctx.data_mut(|d| d.insert_temp(id, object.clone()));
        return object.clone();
    }
    response
        .ctx
        .data(|d| d.get_temp(id))
        .unwrap_or_else(|| object.clone())
}

#[derive(Debug, Clone)]
enum Choice {
    Open,
    NewTab,
    Logs,
    Add,
    Remove,
    Copy(String),
    Do(Job),
}

/// What a press on an object asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pressed {
    /// Nothing this menu handles; an ordinary click is the caller's.
    Nothing,
    /// "Open" in the menu: do what a click on this object does.
    Open(ObjectRef),
    /// A new tab was asked for: the click is not the caller's.
    NewTab,
}

/// The menu and the shortcuts of a row or link that stands for `object` of the screen `item`.
pub(crate) fn object(response: &Response, item: NavItem, object: &ObjectRef) -> Pressed {
    let tab = |object: ObjectRef, logs: bool| Ask::ObjectTab { item, object, logs };
    if wants_new_tab(response) {
        ask(&response.ctx, tab(object.clone(), false));
        return Pressed::NewTab;
    }
    let object = subject(response, object);
    let heading = format!("{} {}", object.kind, object.name);
    let choice = show(response, &heading, || {
        let mut lines = vec![
            Line::item(SIDEBAR_SIMPLE, "Open", Choice::Open),
            Line::keyed(PLUS_SQUARE, "Open in new tab", NEW_TAB_KEYS, Choice::NewTab),
        ];
        if object.kind == ResourceKind::Pod || jobs::has_logs(&object) {
            lines.push(Line::item(SCROLL, "Open logs in new tab", Choice::Logs));
        }
        lines.push(Line::Separator);
        lines.push(Line::item(
            COPY,
            "Copy name",
            Choice::Copy(object.name.clone()),
        ));
        let command = Choice::Copy(kubectl(&object));
        lines.push(Line::item(TERMINAL, "Copy as kubectl", command));
        lines.extend(jobs::lines(&response.ctx, &object, Choice::Do));
        lines
    });
    match choice {
        // The scope's lines are a namespace's menu's ([`namespace`]).
        None | Some(Choice::Add | Choice::Remove) => Pressed::Nothing,
        Some(Choice::Open) => Pressed::Open(object),
        Some(Choice::NewTab) => {
            ask(&response.ctx, tab(object, false));
            Pressed::NewTab
        }
        Some(Choice::Logs) => {
            ask(&response.ctx, tab(object, true));
            Pressed::NewTab
        }
        Some(Choice::Copy(text)) => {
            response.ctx.copy_text(text);
            Pressed::Nothing
        }
        Some(Choice::Do(job)) => {
            ask(&response.ctx, Ask::Do(job, object));
            Pressed::Nothing
        }
    }
}

/// The command that reads `object` (the mock's `kubectl -n ns get pod name`). It names the
/// context, as the pod's own "Copy as kubectl" does, so it cannot read another cluster.
fn kubectl(object: &ObjectRef) -> String {
    let scope = object
        .namespace
        .as_ref()
        .map_or_else(String::new, |ns| format!("-n {ns} "));
    let kind = object.kind.as_str().to_lowercase();
    format!(
        "kubectl --context {} {scope}get {kind} {}",
        object.context, object.name
    )
}

/// The menu and the shortcuts of a link to a pod. `true` when the click is an ordinary one.
pub(crate) fn pod_link(response: &Response, namespace: &str, name: &str) -> bool {
    let Some(pod) = here(&response.ctx, ResourceKind::Pod, Some(namespace), name) else {
        return response.clicked();
    };
    match object(response, NavItem::Pods, &pod) {
        Pressed::Nothing => response.clicked(),
        Pressed::Open(pod) => {
            ask(&response.ctx, Ask::Open(pod));
            false
        }
        Pressed::NewTab => false,
    }
}

/// What a press on a screen's entry asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScreenPress {
    /// Open it, as a click does.
    Open,
    /// Open it in a kept tab.
    NewTab,
}

/// The menu and the shortcuts of something that opens the screen `item`.
pub(crate) fn screen(response: &Response, item: NavItem) -> Option<ScreenPress> {
    if wants_new_tab(response) {
        return Some(ScreenPress::NewTab);
    }
    let choice = show(response, item.title(), || {
        let new_tab = ScreenPress::NewTab;
        vec![
            Line::item(ARROW_RIGHT, "Open", ScreenPress::Open),
            Line::keyed(PLUS_SQUARE, "Open in new tab", NEW_TAB_KEYS, new_tab),
        ]
    });
    choice.or_else(|| response.clicked().then_some(ScreenPress::Open))
}

/// [`screen`] for a link in the content. `true` when it should open as a click on it does.
pub(crate) fn screen_link(response: &Response, item: NavItem) -> bool {
    match screen(response, item) {
        Some(ScreenPress::Open) => true,
        Some(ScreenPress::NewTab) => {
            ask(&response.ctx, Ask::ScreenTab(item));
            false
        }
        None => false,
    }
}

/// The menu and the shortcuts of a namespace's name. `true` when the click is an ordinary one. With
/// `on_list` the name is a row of the Namespaces screen, which is where a new tab would lead.
pub(crate) fn namespace(response: &Response, name: &str, on_list: bool) -> bool {
    let Some(object) = here(&response.ctx, ResourceKind::Namespace, None, name) else {
        return response.clicked();
    };
    if !on_list && wants_new_tab(response) {
        ask(&response.ctx, Ask::NamespaceTab(object));
        return false;
    }
    let object = subject(response, &object);
    let choice = show(response, &format!("Namespace {}", object.name), || {
        let scope = format!("Scope to {}", object.name);
        let mut lines = vec![Line::item(FUNNEL_SIMPLE, scope, Choice::Open)];
        let now = response
            .ctx
            .data(|d| d.get_temp::<NamespaceScope>(scope_id()));
        lines.extend(now.and_then(|now| scope_line(&now, &object.name)));
        if !on_list {
            lines.push(Line::keyed(
                PLUS_SQUARE,
                "Open in new tab",
                NEW_TAB_KEYS,
                Choice::NewTab,
            ));
        }
        lines.push(Line::Separator);
        let name = Choice::Copy(object.name.clone());
        lines.push(Line::item(COPY, "Copy name", name));
        lines.extend(jobs::lines(&response.ctx, &object, Choice::Do));
        lines
    });
    match choice {
        Some(Choice::Open) => ask(&response.ctx, Ask::Scope(object)),
        Some(Choice::Add) => ask(&response.ctx, Ask::AddToScope(object)),
        Some(Choice::Remove) => ask(&response.ctx, Ask::RemoveFromScope(object)),
        Some(Choice::NewTab) => ask(&response.ctx, Ask::NamespaceTab(object)),
        Some(Choice::Copy(text)) => response.ctx.copy_text(text),
        Some(Choice::Do(job)) => ask(&response.ctx, Ask::Do(job, object)),
        Some(Choice::Logs) | None => return response.clicked(),
    }
    false
}

/// The menu of an object of a custom kind, which has no page of its own (Wave 24).
pub(crate) fn custom(response: &Response, target: &GatedPatchTarget) {
    // The row can be another object's by the time something is chosen.
    let id = response.id.with("menu-custom");
    if response.secondary_clicked() {
        response.ctx.data_mut(|d| d.insert_temp(id, target.clone()));
    }
    let Some(target) = response.ctx.data(|d| d.get_temp::<GatedPatchTarget>(id)) else {
        return;
    };
    let heading = format!("{} {}", target.kind, target.name);
    let choice = show(response, &heading, || {
        let mut lines = vec![Line::item(COPY, "Copy name", None)];
        if jobs::allowed(&response.ctx) {
            let job = Job::Delete;
            lines.push(Line::Separator);
            lines.push(Line::item(job.icon(), job.words(), Some(job)));
        }
        lines
    });
    match choice {
        Some(None) => response.ctx.copy_text(target.name),
        Some(Some(_)) => ask(&response.ctx, Ask::DeleteCustom(target)),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // derived: the mock's `w22Copy` line, `kubectl -n ${p.ns} get pod ${n}`, with the context as in
    // the pod detail's command (Wave 19 U32); a cluster-scoped kind
    // takes no namespace (`kubectl get node NAME`).
    #[test]
    fn the_copied_command_names_the_object() {
        let mut object = ObjectRef {
            context: ContextId("staging-eu".to_owned()),
            namespace: Some("checkout".to_owned()),
            kind: ResourceKind::Pod,
            name: "api-7f9c".to_owned(),
        };
        assert_eq!(
            kubectl(&object),
            "kubectl --context staging-eu -n checkout get pod api-7f9c"
        );
        object.namespace = None;
        object.kind = ResourceKind::Node;
        object.name = "node-a".to_owned();
        assert_eq!(
            kubectl(&object),
            "kubectl --context staging-eu get node node-a"
        );
    }
}
