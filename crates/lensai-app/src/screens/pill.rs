//! The status pill (`.st` in `design/mock/index.html`): a soft rounded chip with a dot and the
//! status word. The colour only says how to read the word; the word itself is the backend's.

use crate::theme::{self, Palette};
use egui::{Color32, CornerRadius, Frame, Margin, Response, RichText, Ui, Vec2};
use lensai_core::{NamespacePhase, PodPhase, Tone};

/// How a pill is coloured (the mock's `.st` classes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillTone {
    /// Healthy (`.st.ok`).
    Ok,
    /// Waiting or going away (`.st.warn`).
    Warn,
    /// Failing (`.st.bad`).
    Bad,
    /// Neutral or finished, drawn with a hollow dot (`.st.idle`).
    Idle,
}

impl PillTone {
    /// The pill tone of a tone the engine chose (rule C5): the UI picks nothing.
    pub fn of(tone: Tone) -> Self {
        match tone {
            Tone::Ok => Self::Ok,
            Tone::Warn => Self::Warn,
            Tone::Bad => Self::Bad,
            Tone::Idle => Self::Idle,
        }
    }

    fn colors(self, p: &Palette) -> (Color32, Color32) {
        match self {
            Self::Ok => (p.ok, p.ok_soft),
            Self::Warn => (p.warn, p.warn_soft),
            Self::Bad => (p.bad, p.bad_soft),
            Self::Idle => (p.ink_2, p.sheet_3),
        }
    }
}

/// Whether a kubectl-style status word names a failure. These are the waiting and terminated
/// reasons `kubectl get pods` prints; the match is on the word the backend gave, never on state
/// the UI works out itself (rule C5).
pub(super) fn status_is_failing(status: &str) -> bool {
    let word = status.strip_prefix("Init:").unwrap_or(status);
    word.contains("BackOff")
        || word.starts_with("Err")
        || word.contains("Error")
        || word.contains("OOMKilled")
        || word.contains("Evicted")
        || word.contains("Invalid")
        || word.contains("Unknown")
}

/// The tone of a pod's pill: the phase gives the base, and the backend's status word can turn a
/// Running or Pending pod red (`CrashLoopBackOff`, `ImagePullBackOff`). Exhaustive over
/// [`PodPhase`] (rule A3); a phase the app has no word for is neutral.
pub fn pod_tone(phase: &PodPhase, status: &str) -> PillTone {
    match phase {
        PodPhase::Running => {
            if status == "Running" {
                PillTone::Ok
            } else if status_is_failing(status) {
                PillTone::Bad
            } else {
                // Terminating, Completed-in-Running, ContainerCreating: not simply running.
                PillTone::Warn
            }
        }
        PodPhase::Pending => {
            if status_is_failing(status) {
                PillTone::Bad
            } else {
                PillTone::Warn
            }
        }
        PodPhase::Failed => PillTone::Bad,
        PodPhase::Unknown => PillTone::Warn,
        // Finished (mock: Completed is idle) or a phase the app has no word for: neutral.
        PodPhase::Succeeded | PodPhase::Other(_) => PillTone::Idle,
    }
}

/// The tone of a namespace's pill. Exhaustive over [`NamespacePhase`] (rule A3).
pub fn namespace_tone(phase: &NamespacePhase) -> PillTone {
    match phase {
        NamespacePhase::Active => PillTone::Ok,
        NamespacePhase::Terminating => PillTone::Warn,
        NamespacePhase::Other(_) => PillTone::Idle,
    }
}

/// The words on a namespace's pill.
pub fn namespace_label(phase: &NamespacePhase) -> String {
    match phase {
        NamespacePhase::Active => "Active".to_owned(),
        NamespacePhase::Terminating => "Terminating".to_owned(),
        NamespacePhase::Other(other) => other.clone(),
    }
}

/// Draws a pill with `text`. Its accessible name is the text.
pub(crate) fn pill(ui: &mut Ui, palette: &Palette, tone: PillTone, text: &str) -> Response {
    let (ink, soft) = tone.colors(palette);
    Frame::new()
        .fill(soft)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin {
            left: 7,
            right: 8,
            top: 1,
            bottom: 1,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().interact_size.y = 19.0;
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(6.0), egui::Sense::hover());
                if tone == PillTone::Idle {
                    ui.painter()
                        .circle_stroke(dot.center(), 2.5, egui::Stroke::new(1.5, ink));
                } else {
                    ui.painter().circle_filled(dot.center(), 3.0, ink);
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(theme::semibold_font(12.0))
                            .color(ink),
                    )
                    .selectable(false)
                    .truncate(),
                );
            });
        })
        .response
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance: derived from the mock's stClass (Running ok, Completed idle, Pending warn,
    // CrashLoopBackOff and ImagePullBackOff bad, anything else idle) and from kubectl's printer,
    // which reports waiting reasons as the status word of a Running or Pending pod.
    #[test]
    fn pod_tones_follow_the_mock() {
        assert_eq!(pod_tone(&PodPhase::Running, "Running"), PillTone::Ok);
        assert_eq!(
            pod_tone(&PodPhase::Running, "CrashLoopBackOff"),
            PillTone::Bad
        );
        assert_eq!(
            pod_tone(&PodPhase::Pending, "ImagePullBackOff"),
            PillTone::Bad
        );
        assert_eq!(pod_tone(&PodPhase::Pending, "Pending"), PillTone::Warn);
        assert_eq!(
            pod_tone(&PodPhase::Pending, "ContainerCreating"),
            PillTone::Warn
        );
        assert_eq!(pod_tone(&PodPhase::Succeeded, "Completed"), PillTone::Idle);
        assert_eq!(pod_tone(&PodPhase::Failed, "Error"), PillTone::Bad);
        assert_eq!(pod_tone(&PodPhase::Running, "Terminating"), PillTone::Warn);
    }

    #[test]
    fn a_phase_the_app_has_no_word_for_is_neutral() {
        assert_eq!(
            pod_tone(&PodPhase::Other("Wedged".into()), "Wedged"),
            PillTone::Idle
        );
    }

    #[test]
    fn namespace_tones() {
        assert_eq!(namespace_tone(&NamespacePhase::Active), PillTone::Ok);
        assert_eq!(namespace_tone(&NamespacePhase::Terminating), PillTone::Warn);
        assert_eq!(
            namespace_tone(&NamespacePhase::Other("Odd".into())),
            PillTone::Idle
        );
        assert_eq!(namespace_label(&NamespacePhase::Other("Odd".into())), "Odd");
    }
}
