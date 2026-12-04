//! The logs of a whole workload (L1 to L6 of Wave 24): what is read, which pods and containers are
//! shown, and what is missing. The engine merges the streams; lines that are missing are always
//! said, and the stream is never called live over them (rule A1).

use super::look::Look;
use super::{LogsCtx, LogsView, pad, widgets};
use crate::screens::pill::{PillTone, pill};
use crate::screens::states::{self, Tone};
use crate::shell::ClockZone;
use crate::theme::{self, Palette};
use egui::{CornerRadius, Frame, Margin, RichText, Ui, vec2};
use lensai_api::{Api, WorkloadLogStatus};
use lensai_core::{ObjectRef, StreamState};
use std::collections::BTreeSet;

/// With more pods than this, they are picked in a menu instead of on chips.
const POD_CHIPS: usize = 8;

/// The workload a view shows, beside the merged stream.
pub(super) struct Workload {
    object: ObjectRef,
    /// The pods picked; `None` is every pod.
    pick: Option<BTreeSet<String>>,
    pub(super) status: WorkloadLogStatus,
}

/// What a press in the toolbar or the note asks for.
enum Ask {
    Pick(Option<BTreeSet<String>>),
    Only(Option<String>),
    Again,
}

impl LogsView {
    /// The logs of every pod of `object`.
    pub(in crate::screens) fn of_workload(api: &Api, object: ObjectRef, zone: ClockZone) -> Self {
        let mut view = Self::with_source(api, &object, None, |_| {
            super::Source::Workload(api.workload_logs(&object, None))
        });
        let look = Look {
            zone,
            ..Look::default()
        };
        view.buffer.set_look(look, &view.filter);
        view.workload = Some(Workload {
            object,
            pick: None,
            status: WorkloadLogStatus::default(),
        });
        view
    }

    /// Takes what the engine says it reads, before the lines that name it.
    pub(super) fn follow_sources(&mut self) {
        let super::Source::Workload(logs) = &self.stream else {
            return;
        };
        let status = logs.status();
        if status.sources.len() != self.buffer.look().sources.len() {
            let named = |s: &lensai_api::LogSource| (s.pod.clone(), s.container.clone());
            let look = Look {
                sources: status.sources.iter().map(named).collect(),
                ..self.buffer.look().clone()
            };
            self.buffer.set_look(look, &self.filter);
        }
        if let Some(workload) = &mut self.workload {
            workload.status = status;
        }
    }

    /// The pods and the containers to show.
    pub(super) fn workload_chips(&mut self, ui: &mut Ui, cx: &LogsCtx<'_>) {
        let Some(workload) = &self.workload else {
            return;
        };
        let p = cx.theme.palette;
        let pods = &workload.status.pods;
        let on = |pod: &String| workload.pick.as_ref().is_none_or(|pick| pick.contains(pod));
        let mut ask = None;
        if pods.len() <= POD_CHIPS {
            for pod in pods {
                let sources = self.buffer.look().sources.iter().map(|(pod, _)| pod);
                let colour = p.series_color(super::look::colour(sources, pod));
                if widgets::dot_chip(ui, &p, pod, on(pod), colour).clicked() {
                    ask = Some(Ask::Pick(toggled(workload, pod)));
                }
            }
        } else {
            let words = match &workload.pick {
                None => "Pick pods".to_owned(),
                Some(pick) => format!("{} of {} pods", pick.len(), pods.len()),
            };
            let chip = widgets::chip(ui, &p, &words, workload.pick.is_some());
            egui::Popup::menu(&chip)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_min_width(300.0);
                    if ui.button("All pods").clicked() {
                        ask = Some(Ask::Pick(None));
                    }
                    let height = ui.spacing().interact_size.y;
                    egui::ScrollArea::vertical().max_height(320.0).show_rows(
                        ui,
                        height,
                        pods.len(),
                        |ui, range| {
                            for pod in pods.get(range).unwrap_or_default() {
                                let mut ticked = on(pod);
                                if ui.checkbox(&mut ticked, pod).changed() {
                                    ask = Some(Ask::Pick(toggled(workload, pod)));
                                }
                            }
                        },
                    );
                });
        }
        let look = self.buffer.look();
        let names: BTreeSet<&String> = look.sources.iter().map(|(_, name)| name).collect();
        if names.len() > 1 {
            let words = look.only.as_deref().unwrap_or("All containers");
            let chip = widgets::chip(ui, &p, words, look.only.is_some());
            egui::Popup::menu(&chip).show(|ui| {
                if ui.button("All containers").clicked() {
                    ask = Some(Ask::Only(None));
                }
                for name in names {
                    if ui.button(name).clicked() {
                        ask = Some(Ask::Only(Some(name.clone())));
                    }
                }
            });
        }
        self.carry_out(cx.api, ask);
    }

    fn carry_out(&mut self, api: &Api, ask: Option<Ask>) {
        match ask {
            None => {}
            Some(Ask::Only(only)) => {
                let look = Look {
                    only,
                    ..self.buffer.look().clone()
                };
                self.buffer.set_look(look, &self.filter);
            }
            Some(Ask::Again) => self.read_workload(api),
            Some(Ask::Pick(pick)) => {
                if let Some(workload) = &mut self.workload {
                    workload.pick = pick;
                }
                self.read_workload(api);
            }
        }
    }

    /// Reads the pods picked, from the start.
    fn read_workload(&mut self, api: &Api) {
        let Some(workload) = &self.workload else {
            return;
        };
        let logs = api.workload_logs(&workload.object, workload.pick.clone());
        let look = Look {
            sources: Vec::new(),
            ..self.buffer.look().clone()
        };
        self.begin(api, super::Source::Workload(logs));
        self.buffer.set_look(look, &self.filter);
    }

    /// The pill beside the toolbar; `false` where the stream's own state says it all.
    pub(super) fn workload_pill(&self, ui: &mut Ui, p: &Palette) -> bool {
        let Some(workload) = &self.workload else {
            return false;
        };
        let status = &workload.status;
        let (tone, words) = if status.no_access().is_some() {
            (PillTone::Bad, "No access")
        } else if status.found && missing(workload).is_some() {
            (PillTone::Warn, "Partial")
        } else {
            return false;
        };
        pill(ui, p, tone, words);
        true
    }

    /// What is missing, and what to do about it.
    pub(super) fn workload_note(&mut self, ui: &mut Ui, cx: &LogsCtx<'_>) {
        let words = self.workload.as_ref().and_then(missing);
        let Some((words, again)) = words else {
            return;
        };
        let p = cx.theme.palette;
        let mut ask = None;
        pad(ui, |ui| {
            Frame::new()
                .fill(p.warn_soft)
                .corner_radius(CornerRadius::same(cx.theme.radii.m))
                .inner_margin(Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(10.0, 4.0);
                        ui.label(RichText::new(theme::icons::WARNING).color(p.warn));
                        ui.label(RichText::new(words).color(p.ink));
                        if again && widgets::button(ui, &p, "Try again", false, true).clicked() {
                            ask = Some(Ask::Again);
                        }
                    });
                });
        });
        self.carry_out(cx.api, ask);
    }

    /// The card that stands in for the list when the workload has nothing to read. `true` when it
    /// was drawn.
    pub(super) fn workload_card(&self, ui: &mut Ui, cx: &LogsCtx<'_>) -> bool {
        let Some(workload) = &self.workload else {
            return false;
        };
        let (status, object) = (&workload.status, &workload.object);
        let (tone, icon, title, lines) = if let Some(error) = status.no_access() {
            let namespace = object.namespace.as_deref().unwrap_or_default();
            (
                Tone::Warn,
                theme::icons::LOCK_SIMPLE,
                format!("You cannot read pod logs in {namespace}"),
                vec![
                    error.message.clone(),
                    "The logs are not empty; they cannot be read.".to_owned(),
                ],
            )
        } else if status.found && status.pods.is_empty() {
            (
                Tone::Quiet,
                theme::icons::SCROLL,
                format!("{} has no pods", object.name),
                vec!["There is nothing to read. Lines appear here when a pod starts.".to_owned()],
            )
        } else {
            return false;
        };
        pad(ui, |ui| {
            states::card(ui, &cx.theme, tone, icon, &title, &lines);
        });
        true
    }
}

/// The pods picked after a press on `pod`. Every pod again is no choice at all, and so is none.
fn toggled(workload: &Workload, pod: &str) -> Option<BTreeSet<String>> {
    let all = &workload.status.pods;
    let mut pick = match &workload.pick {
        Some(pick) => pick.clone(),
        None => all.iter().cloned().collect(),
    };
    if !pick.remove(pod) {
        pick.insert(pod.to_owned());
    }
    let whole = pick.is_empty() || all.iter().all(|pod| pick.contains(pod));
    (!whole).then_some(pick)
}

/// What is missing from the list, in words, and whether reading again can help.
fn missing(workload: &Workload) -> Option<(String, bool)> {
    let status = &workload.status;
    if let Some(error) = &status.error {
        let words = format!(
            "The pods of {} could not be looked up again: {}. New pods may be missing.",
            workload.object.name, error.message
        );
        return Some((words, true));
    }
    if let Some((source, error)) = status.failing() {
        let words = format!(
            "{}/{} could not be read: {}. Its lines may be missing; those of the others are below.",
            source.pod, source.container, error.message
        );
        return Some((words, true));
    }
    let left = status.containers.saturating_sub(status.reading);
    if left > 0 && workload.pick.is_none() {
        let words = format!(
            "Showing {} of {} containers, the newest pods first. The other {left} are not read. \
             Pick pods to see theirs.",
            status.reading, status.containers
        );
        return Some((words, false));
    }
    if status.dropped > 0 {
        let words = format!(
            "{} were written faster than they could be read and are missing.",
            super::lines_of_u64(status.dropped)
        );
        return Some((words, false));
    }
    // A quiet container is not missing anything, but one that is still connecting may be.
    let waiting = |s: &lensai_api::LogSource| matches!(s.state, StreamState::Connecting);
    let count = status.sources.iter().filter(|s| waiting(s)).count();
    (count > 0).then(|| {
        (
            format!("Still connecting to {count} of the containers."),
            false,
        )
    })
}
