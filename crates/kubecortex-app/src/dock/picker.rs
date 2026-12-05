//! "Shell in this pod": reads the pod, and asks which container when it has more than one.
//!
//! A pod row carries no container list, so opening a shell reads the pod first
//! (`Api::get_pod`); nothing waits for it (rule D1). One container opens at once. Several show a
//! small chooser, with each container's name, image and state in the engine's words. Nothing is
//! sent to the cluster until a container is picked.

use crate::theme::Theme;
use egui::{
    Align2, Button, Color32, Context, CornerRadius, Frame, Id, Margin, Modal, RichText, Stroke,
    vec2,
};
use kubecortex_api::{Api, Ticket, TicketPoll};
use kubecortex_core::{ContainerDetail, ContainerState, ObjectRef, PodDetail, QueryResult};

/// What the chooser decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Picked {
    /// Open `sh` in this container.
    Container(ObjectRef, String),
    /// The chooser was closed.
    Cancelled,
}

enum Stage {
    Reading(Ticket<QueryResult<PodDetail>>),
    Choosing(Vec<ContainerDetail>),
    /// The pod could not be read or has no container: nothing to open.
    Stopped(String),
}

/// An open chooser for one pod.
pub(crate) struct Picker {
    target: ObjectRef,
    stage: Stage,
}

/// The words for a container's state, from the engine's enum (rule A3).
fn state_words(state: &ContainerState) -> String {
    match state {
        ContainerState::Running { .. } => "Running".to_owned(),
        ContainerState::Waiting { reason, .. } => format!("Waiting: {reason}"),
        ContainerState::Terminated { .. } => "Terminated".to_owned(),
        ContainerState::Unknown => "State unknown".to_owned(),
    }
}

impl Picker {
    /// Starts reading `target`.
    pub(crate) fn open(api: &Api, target: ObjectRef) -> Self {
        let ticket = api.get_pod(
            &target.context,
            target.namespace.as_deref().unwrap_or_default(),
            &target.name,
        );
        Self {
            target,
            stage: Stage::Reading(ticket),
        }
    }

    /// Moves the read along. A pod with one container is opened at once.
    pub(crate) fn poll(&mut self) -> Option<Picked> {
        let Stage::Reading(ticket) = &mut self.stage else {
            return None;
        };
        let next = match ticket.poll() {
            TicketPoll::Pending => return None,
            TicketPoll::Lost => Stage::Stopped("The read of the pod was lost.".to_owned()),
            TicketPoll::Ready(QueryResult::Value(snapshot)) => {
                let mut containers = snapshot.value.containers;
                match containers.len() {
                    0 => Stage::Stopped("The pod has no container to open a shell in.".to_owned()),
                    1 => {
                        let only = containers.remove(0);
                        return Some(Picked::Container(self.target.clone(), only.name));
                    }
                    _ => Stage::Choosing(containers),
                }
            }
            TicketPoll::Ready(QueryResult::Unsupported { reason }) => Stage::Stopped(reason),
            TicketPoll::Ready(QueryResult::Error(error)) => {
                Stage::Stopped(format!("{}: {}", error.kind, error.message))
            }
        };
        self.stage = next;
        None
    }

    /// Whether the chooser is on screen (a modal), as opposed to still reading.
    pub(crate) fn is_visible(&self) -> bool {
        !matches!(self.stage, Stage::Reading(_))
    }

    /// Draws the chooser and says what was picked.
    pub(crate) fn show(&mut self, ctx: &Context, theme: &Theme) -> Option<Picked> {
        if !self.is_visible() {
            return None;
        }
        let p = theme.palette;
        let id = Id::new("shell-container-picker");
        let area = Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, 140.0));
        let frame = Frame::new()
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.line))
            .corner_radius(CornerRadius::same(theme.radii.xl))
            .shadow(theme.shadows.modal)
            .inner_margin(Margin::same(20));
        let mut picked = None;
        let response = Modal::new(id)
            .area(area)
            .frame(frame)
            .backdrop_color(Color32::from_rgba_unmultiplied(10, 14, 18, 107))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(
                    RichText::new(format!("Shell in {}", self.target.name))
                        .font(crate::theme::semibold_font(15.0))
                        .color(p.ink),
                );
                ui.add_space(4.0);
                match &self.stage {
                    Stage::Reading(_) => {}
                    Stage::Stopped(reason) => {
                        ui.label(RichText::new(reason).color(p.bad));
                    }
                    Stage::Choosing(containers) => {
                        ui.label(
                            RichText::new("Which container? Nothing is sent until you pick one.")
                                .color(p.ink_3),
                        );
                        ui.add_space(8.0);
                        for container in containers {
                            let words = format!(
                                "{}   {}   {}",
                                container.name,
                                container.image,
                                state_words(&container.state)
                            );
                            let button = Button::new(RichText::new(words).color(p.ink))
                                .fill(p.sheet)
                                .stroke(Stroke::new(1.0, p.line_2))
                                .corner_radius(CornerRadius::same(theme.radii.m))
                                .min_size(vec2(ui.available_width(), theme.spacing.control_height));
                            let response = ui.add(button);
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    format!("Open shell in container {}", container.name),
                                )
                            });
                            if response.clicked() {
                                picked = Some(Picked::Container(
                                    self.target.clone(),
                                    container.name.clone(),
                                ));
                            }
                        }
                    }
                }
                ui.add_space(8.0);
                if ui.button("Cancel (Esc)").clicked() {
                    picked = Some(Picked::Cancelled);
                }
            });
        if response.should_close() && picked.is_none() {
            picked = Some(Picked::Cancelled);
        }
        picked
    }
}
