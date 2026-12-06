//! The Overview tab: status facts, containers, conditions, labels and annotations. Every value is
//! `kubecortex-api`'s `PodDetail` as given; a field the server did not send says so in words rather
//! than leaving a blank (rule A1). Colours are display only: they never decide what is true
//! (rule C5).

use super::notice::value_or_notice;
use super::{DetailView, PodDetailEvent, Read};
use crate::screens::object_details;
use crate::screens::pill::{PillTone, pill, pod_tone, status_is_failing};
use crate::screens::pods::short_node;
use crate::theme::{self, Palette, Theme};
use egui::{
    Align, Button, CornerRadius, Frame, Grid, Label, Layout, Margin, RichText, Sense, Stroke, Ui,
};
use kubecortex_core::{
    ConditionStatus, ContainerDetail, ContainerState, ObjectRef, PodCondition, PodDetail,
    ResourceKind, age_since,
};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// How wide a label or annotation may get before it is cut short (display only; the whole value
/// is in the tooltip).
const MAX_VALUE_WIDTH: f32 = 520.0;

/// Draws the tab: the pod's detail, or the state its read is in.
pub(super) fn show(
    ui: &mut Ui,
    view: &DetailView<'_>,
    context: (&str, std::time::SystemTime),
    (pod, target, api): (&Read<PodDetail>, &ObjectRef, &kubecortex_api::Api),
    events: &mut Vec<PodDetailEvent>,
) {
    let Some(snapshot) = value_or_notice(ui, &view.theme, pod, "this pod", context) else {
        return;
    };
    let detail = &snapshot.value;
    let whole = object_details::read(ui.ctx(), api, view.now, target);
    crash_notices(ui, view, detail, events);
    section(ui, &view.theme, "Status", |ui| {
        status(ui, view, detail, target);
    });
    section(ui, &view.theme, "Containers", |ui| {
        containers(ui, view, (detail, target, &whole), events);
    });
    // Until the whole pod is read, its status read has these.
    if whole.value().is_none() {
        section(ui, &view.theme, "Conditions", |ui| {
            conditions(ui, &view.theme, detail);
        });
        section(ui, &view.theme, "Labels", |ui| {
            labels(ui, &view.theme, detail);
        });
        section(ui, &view.theme, "Annotations", |ui| {
            annotations(ui, &view.theme, &detail.annotations);
        });
    }
    let clock = (view.now, view.zone);
    object_details::show_pod(ui, &view.theme, clock, (&target.context, &whole));
}

/// What a crashing container's notice can say, from the fields `PodDetail` has.
struct Crash<'a> {
    name: &'a str,
    /// The exit code, when the server sent one (the current or the last termination).
    exit_code: Option<i32>,
    restarts: u32,
}

/// The exit code of a termination state, if it is one. Exhaustive (rule A3).
fn exit_code_of(state: &ContainerState) -> Option<i32> {
    match state {
        ContainerState::Terminated { exit_code, .. } => Some(*exit_code),
        ContainerState::Waiting { .. }
        | ContainerState::Running { .. }
        | ContainerState::Unknown => None,
    }
}

/// A container is crashing when it waits in `CrashLoopBackOff` or ended with a non-zero exit
/// code. Exhaustive over [`ContainerState`] (rule A3).
fn crash_of(container: &ContainerDetail) -> Option<Crash<'_>> {
    let exit_code = match &container.state {
        ContainerState::Waiting { reason, .. } if reason == "CrashLoopBackOff" => {
            container.last_termination.as_ref().and_then(exit_code_of)
        }
        ContainerState::Terminated { exit_code, .. } if *exit_code != 0 => Some(*exit_code),
        ContainerState::Waiting { .. }
        | ContainerState::Terminated { .. }
        | ContainerState::Running { .. }
        | ContainerState::Unknown => return None,
    };
    Some(Crash {
        name: &container.name,
        exit_code,
        restarts: container.restarts,
    })
}

/// `.notice.bad` above Status for each crashing container, with the mock's "Ask why" button
/// (Wave 7). The button only reports [`PodDetailEvent::AskWhy`]; the app opens the assistant and
/// sends the question, which is the user action that contacts the model (rule D6). The mock's
/// last log line is not built.
fn crash_notices(
    ui: &mut Ui,
    view: &DetailView<'_>,
    detail: &PodDetail,
    events: &mut Vec<PodDetailEvent>,
) {
    let theme = &view.theme;
    let p = theme.palette;
    for crash in detail.containers.iter().filter_map(crash_of) {
        let mut body = Vec::new();
        if let Some(code) = crash.exit_code {
            body.push(format!("Exit code {code}"));
        }
        body.push(match crash.restarts {
            1 => "1 restart".to_owned(),
            n => format!("{n} restarts"),
        });
        Frame::new()
            .fill(p.bad_soft)
            .stroke(Stroke::new(1.0, p.bad.gamma_multiply(0.25)))
            .corner_radius(CornerRadius::same(theme.radii.l))
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.label(RichText::new(theme::icons::WARNING).size(18.0).color(p.bad));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new(format!("Container {} keeps crashing", crash.name))
                                .font(theme::semibold_font(13.0))
                                .color(p.ink),
                        );
                        ui.label(RichText::new(body.join(", ")).color(p.ink));
                        if let Some(context) = view.context
                            && ui.button("Ask why").clicked()
                        {
                            events.push(PodDetailEvent::AskWhy(ObjectRef {
                                context: context.id.clone(),
                                namespace: Some(detail.row.namespace.clone()),
                                kind: ResourceKind::Pod,
                                name: detail.row.name.clone(),
                            }));
                        }
                    });
                });
            });
        ui.add_space(10.0);
    }
}

/// `.dsec`: a heading, the content, and a rule under it.
fn section(ui: &mut Ui, theme: &Theme, title: &str, content: impl FnOnce(&mut Ui)) {
    let p = theme.palette;
    ui.add_space(4.0);
    ui.label(
        RichText::new(title)
            .font(theme::semibold_font(13.0))
            .color(p.ink_2),
    );
    ui.add_space(6.0);
    content(ui);
    ui.add_space(12.0);
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        Stroke::new(1.0, p.line),
    );
    ui.add_space(6.0);
}

/// `dl.facts`: Phase, Ready, Restarts, Node, Pod IP, `QoS` class, Controlled by, Service account.
/// Each row has a "Copy as kubectl" button that shows while the row is hovered (Wave 19, U32).
#[expect(
    clippy::too_many_lines,
    reason = "the eight fact rows, each with its kubectl path, read top to bottom"
)]
fn status(ui: &mut Ui, view: &DetailView<'_>, detail: &PodDetail, target: &ObjectRef) {
    let p = view.theme.palette;
    let row = &detail.row;
    let missing = |ui: &mut Ui, text: &str| {
        ui.label(RichText::new(text.to_owned()).color(p.ink_3));
    };
    Grid::new("pod-detail-facts")
        .num_columns(2)
        .min_col_width(object_details::key_width(ui))
        .min_row_height(27.0)
        .spacing([14.0, 0.0])
        .show(ui, |ui| {
            let fact = |ui: &mut Ui, term: &str, path: &str, value: &mut dyn FnMut(&mut Ui)| {
                fact_row(ui, &p, target, (term, path), value);
            };
            fact(ui, "Phase", ".status.phase", &mut |ui| {
                pill(ui, &p, pod_tone(&row.phase, &row.status), &row.status);
            });
            fact(
                ui,
                "Ready",
                ".status.containerStatuses[*].ready",
                &mut |ui| {
                    ui.label(format!(
                        "{}/{} containers",
                        row.ready.ready, row.ready.total
                    ));
                },
            );
            fact(
                ui,
                "Restarts",
                ".status.containerStatuses[*].restartCount",
                &mut |ui| {
                    ui.label(row.restarts.to_string());
                },
            );
            fact(ui, "Node", ".spec.nodeName", &mut |ui| match &row.node {
                Some(node) => {
                    // A link in the mock; the Nodes screen is not built, so it only hints.
                    ui.add(
                        Label::new(RichText::new(short_node(node)).color(p.info))
                            .selectable(false)
                            .sense(Sense::click()),
                    )
                    .on_hover_text(format!("{node}\nNodes screen arrives in Wave 3"));
                }
                None => missing(ui, "not scheduled"),
            });
            fact(
                ui,
                "Pod IP",
                ".status.podIP",
                &mut |ui| match &detail.pod_ip {
                    Some(ip) => {
                        ui.label(ip);
                    }
                    None => missing(ui, "not assigned yet"),
                },
            );
            fact(
                ui,
                "QoS class",
                ".status.qosClass",
                &mut |ui| match &detail.qos_class {
                    Some(qos) => {
                        ui.label(qos);
                    }
                    None => missing(ui, "not reported"),
                },
            );
            fact(
                ui,
                "Controlled by",
                ".metadata.ownerReferences[0].name",
                &mut |ui| match &detail.owner {
                    Some(owner) => {
                        ui.label(
                            RichText::new(format!("{} {}", owner.kind, owner.name)).color(p.info),
                        );
                    }
                    None => missing(ui, "no controller"),
                },
            );
            fact(
                ui,
                "Service account",
                ".spec.serviceAccountName",
                &mut |ui| match &detail.service_account {
                    Some(account) => {
                        ui.label(account);
                    }
                    None => missing(ui, "not reported"),
                },
            );
        });
}

/// One fact row: the term, the value and, while the row is hovered or the button has focus, a
/// button that copies the `kubectl` command that reads the same field (Wave 19, U32).
fn fact_row(
    ui: &mut Ui,
    p: &Palette,
    target: &ObjectRef,
    (term, path): (&str, &str),
    value: &mut dyn FnMut(&mut Ui),
) {
    let term_response = ui.label(RichText::new(term).color(p.ink_3));
    let y = term_response.rect.y_range();
    let x = ui.clip_rect().x_range();
    let hot = ui
        .ctx()
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|at| y.contains(at.y) && x.contains(at.x));
    ui.horizontal(|ui| {
        value(ui);
        let command = kubectl_command(target, path);
        let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(24.0), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Copy as kubectl")
        });
        let shown = hot || response.has_focus() || response.hovered();
        if shown {
            if response.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(5), p.sheet_2);
            }
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                egui_phosphor::regular::COPY,
                egui::FontId::proportional(14.0),
                if response.hovered() { p.ink } else { p.ink_3 },
            );
        }
        if response
            .on_hover_text(format!("Copy as kubectl: {command}"))
            .clicked()
        {
            ui.ctx().copy_text(command);
        }
    });
    ui.end_row();
}

/// The `kubectl` command that reads one field of `target`: `kubectl --context C -n NS get pod N
/// -o jsonpath='{PATH}'`. Words that are not plain (a context named by an ARN, say) are single
/// quoted so the line pastes into a shell as it reads.
pub(super) fn kubectl_command(target: &ObjectRef, path: &str) -> String {
    let namespace = target.namespace.as_deref().unwrap_or("default");
    format!(
        "kubectl --context {} -n {} get pod {} -o jsonpath='{{{path}}}'",
        shell_word(&target.context.0),
        shell_word(namespace),
        shell_word(&target.name),
    )
}

/// `word` as one shell word: itself when it is only letters, digits and `-_.:/@=+`, else single
/// quoted with any `'` written as `'\''`.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/@=+".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// How a container state is drawn: the pill's tone and word, and a sentence with the details.
struct StateView {
    tone: PillTone,
    word: &'static str,
    detail: String,
}

/// Exhaustive over [`ContainerState`] (rule A3). Times are ages from the injected clock.
fn state_view(state: &ContainerState, now: SystemTime) -> StateView {
    match state {
        ContainerState::Running { started } => StateView {
            tone: PillTone::Ok,
            word: "Running",
            detail: started.map_or_else(
                || "The server did not say when it started.".to_owned(),
                |at| format!("Started {} ago.", age_since(at, now)),
            ),
        },
        ContainerState::Waiting { reason, message } => StateView {
            tone: if status_is_failing(reason) {
                PillTone::Bad
            } else {
                PillTone::Warn
            },
            word: "Waiting",
            detail: match (reason.is_empty(), message.is_empty()) {
                (false, false) => format!("{reason}: {message}"),
                (false, true) => reason.clone(),
                (true, false) => message.clone(),
                (true, true) => "The server gave no reason.".to_owned(),
            },
        },
        ContainerState::Terminated {
            reason,
            exit_code,
            finished,
        } => {
            let mut parts = Vec::new();
            if !reason.is_empty() {
                parts.push(reason.clone());
            }
            parts.push(format!("exit code {exit_code}"));
            parts.push(finished.map_or_else(
                || "finish time not reported".to_owned(),
                |at| format!("finished {} ago", age_since(at, now)),
            ));
            StateView {
                tone: if *exit_code == 0 {
                    PillTone::Idle
                } else {
                    PillTone::Bad
                },
                word: "Terminated",
                detail: parts.join(", "),
            }
        }
        ContainerState::Unknown => StateView {
            tone: PillTone::Idle,
            word: "Unknown",
            detail: "The server reported no state for this container.".to_owned(),
        },
    }
}

fn containers(
    ui: &mut Ui,
    view: &DetailView<'_>,
    (detail, target, whole): (&PodDetail, &ObjectRef, &object_details::Read),
    events: &mut Vec<PodDetailEvent>,
) {
    if detail.containers.is_empty() {
        ui.label(
            RichText::new("The pod spec lists no containers.").color(view.theme.palette.ink_3),
        );
        return;
    }
    let clock = (view.now, view.zone);
    for (index, container) in detail.containers.iter().enumerate() {
        if index > 0 {
            ui.add_space(8.0);
            let line = Stroke::new(1.0, view.theme.palette.line);
            ui.painter()
                .hline(ui.max_rect().x_range(), ui.cursor().top(), line);
            ui.add_space(10.0);
        }
        container_head(ui, view, container, events);
        ui.add_space(6.0);
        let context = &target.context;
        object_details::container(ui, &view.theme, clock, (context, whole), &container.name);
    }
}

/// `.c25`: the name, its logs and its state, the image, and what the kubelet says of it.
fn container_head(
    ui: &mut Ui,
    view: &DetailView<'_>,
    container: &ContainerDetail,
    events: &mut Vec<PodDetailEvent>,
) {
    let p = view.theme.palette;
    let state = state_view(&container.state, view.now);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(&container.name)
                .font(theme::semibold_font(13.0))
                .color(p.ink),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            pill(ui, &p, state.tone, state.word);
            let text = format!("{}  Logs", theme::icons::SCROLL);
            let logs = ui.add(Button::new(RichText::new(text).color(p.ink_2)).frame(false));
            logs.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Logs of container {}", container.name),
                )
            });
            if logs.clicked() {
                events.push(PodDetailEvent::OpenLogs {
                    container: container.name.clone(),
                });
            }
        });
    });
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        let small = |text: &str| RichText::new(text).size(12.0);
        let image = small(&container.image).monospace().color(p.ink_3);
        ui.add(Label::new(image).wrap());
        let ready = format!(
            "Ready: {}. Restarts: {}.",
            if container.ready { "yes" } else { "no" },
            container.restarts
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(small(&state.detail).color(p.ink_2));
            ui.label(small(&ready).color(p.ink_3));
        });
        match &container.last_termination {
            Some(last) => {
                let words = state_view(last, view.now).detail;
                ui.label(small(&format!("Last termination: {words}")).color(p.ink_2));
            }
            None if container.restarts > 0 => {
                let words = "Last termination: restarted, but the server did not say how it ended.";
                ui.label(small(words).color(p.ink_3));
            }
            None => {}
        }
    });
}

/// The tone of a condition's status: exhaustive (rule A3). `False` is not "bad": for some
/// condition types false is the good answer, and the UI does not know which (rule C5).
fn condition_tone(status: &ConditionStatus) -> PillTone {
    match status {
        ConditionStatus::True => PillTone::Ok,
        ConditionStatus::False => PillTone::Warn,
        ConditionStatus::Unknown | ConditionStatus::Other(_) => PillTone::Idle,
    }
}

/// The word on a condition's pill, as the server wrote it.
fn condition_word(status: &ConditionStatus) -> &str {
    match status {
        ConditionStatus::True => "True",
        ConditionStatus::False => "False",
        ConditionStatus::Unknown => "Unknown",
        ConditionStatus::Other(other) => other,
    }
}

fn conditions(ui: &mut Ui, theme: &Theme, detail: &PodDetail) {
    let p = theme.palette;
    if detail.conditions.is_empty() {
        ui.label(RichText::new("The server reported no conditions.").color(p.ink_3));
        return;
    }
    for PodCondition {
        kind,
        status,
        reason,
        message,
    } in &detail.conditions
    {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_sized(
                [130.0, 20.0],
                Label::new(RichText::new(kind).color(p.ink))
                    .selectable(false)
                    .truncate(),
            );
            pill(ui, &p, condition_tone(status), condition_word(status));
            if !reason.is_empty() {
                ui.label(RichText::new(reason).color(p.ink_2));
            }
            if !message.is_empty() {
                ui.label(RichText::new(message).color(p.ink_3));
            }
        });
        ui.add_space(2.0);
    }
}

fn labels(ui: &mut Ui, theme: &Theme, detail: &PodDetail) {
    let p = theme.palette;
    if detail.labels.is_empty() {
        ui.label(RichText::new("The pod has no labels.").color(p.ink_3));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (key, value) in &detail.labels {
            let text = format!("{key}={value}");
            Frame::new()
                .fill(p.sheet_2)
                .stroke(Stroke::new(1.0, p.line))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(Margin::symmetric(8, 1))
                .show(ui, |ui| {
                    ui.set_max_width(MAX_VALUE_WIDTH);
                    ui.add(
                        Label::new(RichText::new(&text).color(p.ink_2))
                            .selectable(false)
                            .truncate(),
                    )
                    .on_hover_text(&text);
                });
        }
    });
}

/// Annotations can be long (a last-applied configuration, say): one line each, cut visually, the
/// whole value in the tooltip. The value itself is never altered.
fn annotations(ui: &mut Ui, theme: &Theme, annotations: &BTreeMap<String, String>) {
    let p = theme.palette;
    if annotations.is_empty() {
        ui.label(RichText::new("The pod has no annotations.").color(p.ink_3));
        return;
    }
    Grid::new("pod-detail-annotations")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            for (key, value) in annotations {
                ui.scope(|ui| {
                    ui.set_max_width(260.0);
                    ui.add(
                        Label::new(RichText::new(key).monospace().color(p.ink_3))
                            .selectable(false)
                            .truncate(),
                    )
                    .on_hover_text(key);
                });
                ui.scope(|ui| {
                    ui.set_max_width(MAX_VALUE_WIDTH);
                    ui.add(
                        Label::new(RichText::new(value).monospace().color(p.ink))
                            .selectable(false)
                            .truncate(),
                    )
                    .on_hover_text(value);
                });
                ui.end_row();
            }
        });
}
