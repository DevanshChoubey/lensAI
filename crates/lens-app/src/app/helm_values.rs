//! The one place a revealed Helm values text is held (rules A4, A5, D7).
//!
//! The reveal itself is `Api::prepare_reveal_values` and `Api::reveal_values`; this holder only
//! keeps what they return. It is deliberately not `Clone`, and no screen's state, request or
//! `Debug` holds a value: a screen is handed a [`HelmValuesView`] for the frame and nothing else.
//!
//! The value is dropped (and so zeroed) when:
//!
//! - its 60 seconds are over (expiry);
//! - the user presses Hide ([`HelmValues::hide`]);
//! - the selected release or revision is not the one it was revealed for;
//! - Helm releases is no longer the shown screen;
//! - the open context or the namespace scope is not the one it was revealed in;
//! - the app locks ([`HelmValues::wipe`]; there is no lock in the app yet).

// `hold` and `gone` and the view's `release`, `revision` and `value` are the Helm releases screen's
// (task H2, `docs/plans/wave-6.md`); until it lands only the tests reach them.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "used by the Helm releases screen task (H2); tests reach them now"
    )
)]

use lens_api::RevealedValues;
use lens_core::{ContextId, NamespaceScope, ReleaseRef, SecretValue};
use std::fmt;
use std::time::{Duration, SystemTime};

/// What the app sees of the world at the start of a frame, for [`HelmValues::observe`].
pub(super) struct Observed<'a> {
    /// The open context.
    pub(super) context: Option<&'a ContextId>,
    /// The namespace scope.
    pub(super) scope: &'a NamespaceScope,
    /// Whether Helm releases is the shown screen.
    pub(super) on_helm: bool,
    /// The release and revision the screen has selected.
    pub(super) selection: Option<(&'a ReleaseRef, i64)>,
    /// The time on the app clock.
    pub(super) now: SystemTime,
}

/// A value on screen, for drawing only.
#[derive(Clone, Copy)]
pub(crate) struct HelmValuesView<'a> {
    /// The release.
    pub release: &'a ReleaseRef,
    /// The revision whose values are shown.
    pub revision: i64,
    /// The values as YAML. Draw them; never copy them (rule D7).
    pub value: &'a SecretValue,
    /// How long they stay.
    pub left: Duration,
}

impl HelmValuesView<'_> {
    /// Whole seconds left, rounded up ("hidden in 60 s" at the start).
    pub(crate) fn seconds_left(&self) -> u64 {
        self.left.as_secs() + u64::from(self.left.subsec_nanos() > 0)
    }
}

/// The value on screen and where it was revealed.
struct Held {
    revealed: RevealedValues,
    context: ContextId,
    scope: NamespaceScope,
}

/// The value on screen and the marker that says it was hidden again. Not `Clone`.
#[derive(Default)]
pub(super) struct HelmValues {
    held: Option<Held>,
    gone: Option<(ReleaseRef, i64)>,
}

impl fmt::Debug for HelmValues {
    /// Names, numbers and times only: the value is behind `RevealedValues`'s own `Debug`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HelmValues")
            .field("held", &self.held.as_ref().map(|h| &h.revealed))
            .field("gone", &self.gone)
            .finish()
    }
}

impl HelmValues {
    /// Keeps a value that was just revealed in `context` and `scope`. The previous value, if
    /// any, is dropped.
    pub(super) fn hold(
        &mut self,
        revealed: RevealedValues,
        context: ContextId,
        scope: NamespaceScope,
    ) {
        self.gone = None;
        self.held = Some(Held {
            revealed,
            context,
            scope,
        });
    }

    /// Hide: drops the value now and remembers which revision it was.
    pub(super) fn hide(&mut self) {
        if let Some(held) = self.held.take() {
            self.gone = Some((held.revealed.release().clone(), held.revealed.revision()));
        }
    }

    /// Drops the value and the marker. What a lock must call.
    pub(super) fn wipe(&mut self) {
        self.held = None;
        self.gone = None;
    }

    /// The start-of-frame check: expiry hides the value; any other trigger drops it with no
    /// marker.
    pub(super) fn observe(&mut self, seen: &Observed<'_>) {
        let Some(held) = &self.held else {
            if !seen.on_helm {
                self.gone = None;
            }
            return;
        };
        let here = seen.on_helm
            && seen.context == Some(&held.context)
            && *seen.scope == held.scope
            && seen.selection == Some((held.revealed.release(), held.revealed.revision()));
        if !here {
            self.wipe();
        } else if held.revealed.expires_at() <= seen.now {
            self.hide();
        }
    }

    /// What the screen may see this frame. A value past its time is never offered, even before
    /// [`HelmValues::observe`] has dropped it.
    pub(super) fn view(&self, now: SystemTime) -> Option<HelmValuesView<'_>> {
        let held = self.held.as_ref()?;
        let left = held.revealed.expires_at().duration_since(now).ok()?;
        (!left.is_zero()).then_some(HelmValuesView {
            release: held.revealed.release(),
            revision: held.revealed.revision(),
            value: held.revealed.value(),
            left,
        })
    }

    /// The revision that was shown and is hidden again, for "Hidden again after 60 seconds".
    pub(super) fn gone(&self) -> Option<(&ReleaseRef, i64)> {
        self.gone.as_ref().map(|(r, n)| (r, *n))
    }

    /// When the countdown on screen next changes, for a repaint at that moment.
    pub(super) fn next_tick(&self, now: SystemTime) -> Option<Duration> {
        let left = self
            .held
            .as_ref()?
            .revealed
            .expires_at()
            .duration_since(now)
            .ok()?;
        let into_second = Duration::from_nanos(u64::from(left.subsec_nanos()));
        Some(if into_second.is_zero() {
            Duration::from_secs(1)
        } else {
            into_second
        })
    }
}

#[cfg(test)]
#[path = "helm_values_tests.rs"]
mod tests;
