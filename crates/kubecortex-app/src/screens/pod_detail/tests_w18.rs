//! Wave 18: the pod pane's loading label counts from when the read was asked, not from the first
//! frame the pane was drawn (owner decision 1 to 9, `docs/plans/wave-18.md`: "N s" is the wait).
//! provenance: derived from design/mock/NOTES.md "Wave 18: loading (skeleton shimmer,
//! 2026-12-01)", the label rule: hidden for 2 s, then "Reading <what> from <context>... N s", read
//! with the injected clock (rule C6). Times are the fixture epoch plus whole seconds.

use super::{DetailView, PodDetailScreen, Read, ReadState};
use crate::shell::ClockZone;
use crate::theme::Theme;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{Api, FixtureBackend, fixture_epoch};
use kubecortex_core::{Clock, ContextId};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[derive(Default)]
struct Tick(AtomicU64);

impl Clock for Tick {
    fn now(&self) -> std::time::SystemTime {
        fixture_epoch() + Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

struct Rig {
    api: Api,
    screen: PodDetailScreen,
    clock: Arc<Tick>,
}

/// The pod pane asked at the epoch, both of its reads still out, first drawn 5 s later.
fn waiting_pane() -> Harness<'static, Rig> {
    let clock = Arc::new(Tick::default());
    clock.0.store(5, Ordering::SeqCst);
    let api = Api::new(
        Arc::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1))),
        clock.clone(),
        Arc::new(|| {}),
    )
    .expect("a runtime");
    let mut screen = PodDetailScreen::open(
        &api,
        &ContextId("staging-eu".to_owned()),
        "payments",
        "payments-gateway-66b4d7c8f-lm5sd",
        fixture_epoch(),
    );
    // The answers are not here yet: drop the tickets and say so.
    screen.pod = Read {
        ticket: None,
        state: ReadState::Pending,
    };
    screen.yaml = Read {
        ticket: None,
        state: ReadState::Pending,
    };
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .build_ui_state(
            |ui, rig: &mut Rig| {
                if !crate::test_support::ready(ui.ctx()) {
                    return;
                }
                let now = rig.clock.now();
                crate::skeleton::begin_frame(ui.ctx(), now, true);
                let view = DetailView {
                    theme: Theme::light(),
                    now,
                    zone: ClockZone::Utc,
                    reduce_motion: true,
                    context: None,
                };
                let _ = rig.screen.show(ui, &view, &rig.api);
            },
            Rig { api, screen, clock },
        )
}

#[test]
fn the_pod_label_counts_from_when_the_read_was_asked_not_from_the_first_frame() {
    // The read was asked at the epoch; the pane is first drawn 5 s later. The wait is 5 s.
    let mut h = waiting_pane();
    h.run_steps(2);
    h.get_by_label_contains("Reading this pod from this context\u{2026} 5 s");
}
