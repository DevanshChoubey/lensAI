//! The app driven through `Api` over `FixtureBackend` (rule E4: no network, no wall clock).
//! provenance: derived from design/mock/index.html (contract, F5) and rules A1, A2, D4, D6.

use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use lensai_api::{FixtureBackend, Scenario, Step, fixture_epoch};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A clock the test moves by hand.
#[derive(Default)]
pub(crate) struct TestClock(AtomicU64);

impl TestClock {
    pub(crate) fn advance(&self, secs: u64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now(&self) -> SystemTime {
        fixture_epoch() + Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

fn harness(backend: FixtureBackend) -> (Harness<'static, App>, Arc<TestClock>) {
    harness_sized(backend, egui::vec2(1100.0, 700.0))
}

/// Like [`harness`], with a window of `size`.
pub(crate) fn harness_sized(
    backend: FixtureBackend,
    size: egui::Vec2,
) -> (Harness<'static, App>, Arc<TestClock>) {
    let clock = Arc::new(TestClock(AtomicU64::new(0)));
    let app = App::new(Arc::new(backend), clock.clone(), Arc::new(|| {})).with_zone(ClockZone::Utc);
    (harness_over(app, size), clock)
}

/// A harness over an `app` the test made (to add what `App::new` does not, such as the demo's
/// port forwards).
pub(crate) fn harness_over(app: App, size: egui::Vec2) -> Harness<'static, App> {
    Harness::builder().with_size(size).build_ui_state(
        |ui, app: &mut App| {
            if crate::test_support::ready(ui.ctx()) {
                app.show(ui);
            }
        },
        app,
    )
}

/// Steps the harness until `ready` holds. Backends run on their own threads, so this waits in real
/// time, but only up to a bound; it never decides the outcome.
pub(crate) fn wait_until(
    harness: &mut Harness<'static, App>,
    what: &str,
    ready: impl Fn(&Harness<'static, App>) -> bool,
) {
    wait_until_within(harness, what, Duration::from_secs(10), ready);
}

/// [`wait_until`] with its own bound, for a backend that is slow to start, such as PowerShell on
/// Windows.
pub(crate) fn wait_until_within(
    harness: &mut Harness<'static, App>,
    what: &str,
    bound: Duration,
    ready: impl Fn(&Harness<'static, App>) -> bool,
) {
    let deadline = Instant::now() + bound;
    loop {
        harness.step();
        if ready(harness) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(crate) fn has_label(harness: &Harness<'static, App>, text: &str) -> bool {
    harness.query_by_label_contains(text).is_some()
}

#[test]
fn contexts_come_from_the_backend_and_nothing_is_opened_yet() {
    let (mut h, _clock) = harness(FixtureBackend::demo());
    wait_until(&mut h, "the context list", |h| has_label(h, "kind-dev"));
    // The demo has never been opened: every ring says so (rule D6: no cluster contacted yet).
    h.get_by_label("kind-dev: not opened");
    h.get_by_label("edge-lab: not opened");
    h.get_by_label_contains("Pick a context");
}

#[test]
fn alt_2_opens_staging_and_its_namespaces_go_live_on_the_ring_and_the_line() {
    let (mut h, _clock) = harness(FixtureBackend::demo());
    wait_until(&mut h, "the context list", |h| has_label(h, "staging-eu"));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "a live namespaces watch", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h.get_by_label("staging-eu: live");
}

#[test]
fn a_signed_out_context_draws_signed_out_not_connecting() {
    let (mut h, _clock) = harness(FixtureBackend::demo());
    wait_until(&mut h, "the context list", |h| has_label(h, "edge-lab"));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num4);
    wait_until(&mut h, "the signed-out line", |h| {
        has_label(h, "Signed out.")
    });
    h.get_by_label("edge-lab: signed out");
}

#[test]
fn switching_context_replaces_the_open_context_and_resets_the_scope() {
    let (mut h, clock) = harness(FixtureBackend::demo());
    wait_until(&mut h, "the context list", |h| has_label(h, "kind-dev"));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "staging live", |h| {
        has_label(h, "Live, watching 6 namespaces")
    });
    h.get_by_label("Namespace scope: All namespaces").click();
    // The Namespaces table also lists "checkout"; the popup's entry is the second, drawn last.
    wait_until(&mut h, "the namespace list in the popup", |h| {
        h.query_all_by_label("checkout").count() >= 2
    });
    // The popup lays itself out in its first frame; let it settle before clicking inside it.
    h.run_steps(3);
    h.get_all_by_label("checkout")
        .last()
        .expect("the popup entry")
        .click();
    h.run_steps(3);
    wait_until(&mut h, "the scope to change", |h| {
        has_label(h, "Namespace scope: checkout")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "kind-dev", |h| {
        has_label(h, "Namespace scope: All namespaces")
    });
    // Wave 21 X5: the old context keeps watching for ten minutes, so its ring still says live. At
    // ten minutes its watch is dropped, the ring keeps the colour of what the app last saw, and
    // the words say when, not "live". provenance: derived from the mock's CTX_SEEN ("healthy at
    // 14:05:40"), rule A2 and NOTES "Wave 21" X5. The test clock stands at fixture_epoch =
    // 500_000 h after the Unix epoch = 1_800_000_000 s = 2027-01-15 08:00:00 UTC (hand-derived),
    // so the pause is at 08:10:00.
    // The scope resets in the first frame of the switch, but kind-dev's own namespaces watch
    // answers later, and the ring words follow it: wait for the state asserted, not for the
    // scope that is only the first thing to change.
    wait_until(&mut h, "kind-dev live in the rail", |h| {
        has_label(h, "kind-dev: live")
    });
    h.get_by_label("kind-dev: live");
    h.get_by_label("staging-eu: live");
    clock.advance(600);
    h.run_steps(3);
    h.get_by_label("staging-eu: last seen live at 08:10:00");
}

fn hanging_backend() -> FixtureBackend {
    let info = ContextInfo {
        id: ContextId("edge-lab".to_owned()),
        cluster: "edge-lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/edge.yaml".into(),
        is_current: false,
    };
    // A watch that never answers: the lensai gap for an unreachable cluster.
    let scenario = Scenario {
        namespaces: vec![Step::Hang],
        pods: vec![Step::Hang],
        ..Scenario::default()
    };
    FixtureBackend::new(vec![(info, scenario)])
}

// provenance: derived from the coordinator's requirement (a watch on an unreachable cluster may
// never deliver): the line counts the wait and, from 15 s, says nothing has answered.
#[test]
fn a_watch_that_never_answers_counts_up_and_then_says_so() {
    let (mut h, clock) = harness(hanging_backend());
    wait_until(&mut h, "the context list", |h| has_label(h, "edge-lab"));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "connecting", |h| has_label(h, "Connecting for 0s"));
    assert!(!has_label(&h, "No answer"));
    // The ring stays "not opened": nothing has been heard.
    h.get_by_label("edge-lab: not opened");

    clock.advance(42);
    h.step();
    h.get_by_label_contains("Connecting for 42s No answer from the API server yet");
}

#[test]
fn an_unavailable_backend_is_a_full_window_message() {
    let h = Harness::builder()
        .with_size(egui::vec2(800.0, 500.0))
        .build_ui_state(
            |ui, app: &mut App| {
                if crate::test_support::ready(ui.ctx()) {
                    app.show(ui);
                }
            },
            App::unavailable("no cluster backend in this build yet"),
        );
    h.get_by_label_contains("no cluster backend in this build yet");
}
