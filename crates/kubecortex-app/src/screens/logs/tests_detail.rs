//! The logs view inside the pod detail and the app: when its stream starts and when it stops
//! (rule D4). The pod is the demo's `checkout-api-7d9f8c6b5-2xkqp` in `staging-eu` (fictional),
//! whose pod read lists the containers `api` and `proxy` and whose log script writes nine lines
//! and stays open.
//!
//! provenance: derived from rule D4 (closing a tab or switching context cancels its streams) and
//! the task's brief: the stream runs only while the Logs tab is shown.

use super::tests::{Fixed, Spy};
use crate::app::App;
use crate::app::tests::{has_label, wait_until};
use crate::screens::{DetailTab, DetailView, PodDetailEvent, PodDetailScreen};
use crate::shell::ClockZone;
use crate::theme::Theme;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{Api, FixtureBackend};
use kubecortex_core::{Clock, ContextId};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);
const CHECKOUT: &str = "checkout-api-7d9f8c6b5-2xkqp";

struct Detail {
    api: Api,
    screen: PodDetailScreen,
    events: Vec<PodDetailEvent>,
}

fn detail(
    spy: Spy,
) -> (
    Harness<'static, Detail>,
    Arc<Mutex<Vec<kubecortex_api::LogRequest>>>,
    Arc<AtomicUsize>,
) {
    let (requests, live) = (Arc::clone(&spy.requests), Arc::clone(&spy.live));
    let api = Api::new(Arc::new(spy), Arc::new(Fixed), Arc::new(|| {})).expect("a runtime");
    let screen = PodDetailScreen::open(
        &api,
        &ContextId("staging-eu".to_owned()),
        "checkout",
        CHECKOUT,
        Fixed.now(),
    );
    let h = Harness::builder().with_size(SIZE).build_ui_state(
        |ui, d: &mut Detail| {
            if !crate::test_support::ready(ui.ctx()) {
                return;
            }
            let view = DetailView {
                theme: Theme::light(),
                now: Fixed.now(),
                zone: ClockZone::Utc,
                reduce_motion: true,
                context: None,
            };
            let events = d.screen.show(ui, &view, &d.api);
            d.events.extend(events);
        },
        Detail {
            api,
            screen,
            events: Vec::new(),
        },
    );
    (h, requests, live)
}

fn spy() -> Spy {
    Spy::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1)))
}

fn wait<S>(h: &mut Harness<'static, S>, what: &str, ready: impl Fn(&Harness<'static, S>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        if ready(h) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn shows(h: &Harness<'static, Detail>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn pod_read(h: &Harness<'static, Detail>) -> bool {
    h.query_by_label("Containers").is_some()
}

#[test]
fn nothing_streams_until_the_logs_tab_is_opened() {
    let (mut h, requests, live) = detail(spy());
    wait(&mut h, "the pod", pod_read);
    h.run_steps(3);
    assert!(requests.lock().unwrap().is_empty());
    assert_eq!(live.load(Ordering::SeqCst), 0);
}

#[test]
fn opening_the_logs_tab_streams_the_first_container_and_leaving_it_stops_the_stream() {
    let (mut h, requests, live) = detail(spy());
    wait(&mut h, "the pod", pod_read);
    h.get_by_label("Logs tab").click();
    wait(&mut h, "the lines", |h| shows(h, "queued order 7731"));
    h.get_by_label("Log stream: live");
    assert_eq!(live.load(Ordering::SeqCst), 1);
    {
        let seen = requests.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].container.as_deref(), Some("api"));
        assert_eq!(seen[0].namespace, "checkout");
        assert_eq!(seen[0].pod, CHECKOUT);
    }
    // The pod's containers are the chips.
    h.get_by_label("api");
    h.get_by_label("proxy");
    h.get_by_label("YAML tab").click();
    wait(&mut h, "the stream to stop", |_| {
        live.load(Ordering::SeqCst) == 0
    });
    assert!(!h.state().screen.logs_active());
    // Coming back starts a new stream, from the start: the old lines are not kept.
    h.get_by_label("Logs tab").click();
    wait(&mut h, "the lines again", |h| shows(h, "queued order 7731"));
    assert_eq!(requests.lock().unwrap().len(), 2);
    assert_eq!(live.load(Ordering::SeqCst), 1);
}

#[test]
fn the_l_key_opens_the_logs_tab_on_the_first_container_and_a_chip_switches_it() {
    let (mut h, requests, live) = detail(spy());
    wait(&mut h, "the pod", pod_read);
    h.key_press(egui::Key::L);
    wait(&mut h, "the lines", |h| shows(h, "queued order 7731"));
    assert_eq!(h.state().screen.tab(), DetailTab::Logs);
    assert_eq!(
        h.state().events,
        vec![PodDetailEvent::OpenLogs {
            container: "api".to_owned()
        }]
    );
    h.get_by_label("proxy").click();
    wait(&mut h, "the second stream", |_| {
        requests.lock().unwrap().len() == 2
    });
    assert_eq!(
        requests.lock().unwrap()[1].container.as_deref(),
        Some("proxy")
    );
    wait(&mut h, "the first stream to stop", |_| {
        live.load(Ordering::SeqCst) == 1
    });
}

fn spied_app() -> (Harness<'static, App>, Arc<AtomicUsize>) {
    let spy = spy();
    let live = Arc::clone(&spy.live);
    let app = App::new(Arc::new(spy), Arc::new(Fixed), Arc::new(|| {})).with_zone(ClockZone::Utc);
    let h = Harness::builder().with_size(SIZE).build_ui_state(
        |ui, app: &mut App| {
            if crate::test_support::ready(ui.ctx()) {
                app.show(ui);
            }
        },
        app,
    );
    (h, live)
}

fn open_logs(h: &mut Harness<'static, App>) {
    wait_until(h, "the context list", |h| has_label(h, "Pick a context"));
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.get_all_by_label("Pods")
        .next()
        .expect("a Pods entry")
        .click();
    wait_until(h, "live pods", |h| has_label(h, "Live, watching 17 pods"));
    h.get_by_label(CHECKOUT).click();
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    wait_until(h, "the detail", |h| has_label(h, "Collapse"));
    wait_until(h, "the pod", |h| h.query_by_label("Containers").is_some());
    h.key_press(egui::Key::L);
    wait_until(h, "the lines", |h| has_label(h, "queued order 7731"));
}

#[test]
fn leaving_the_detail_drops_the_log_stream() {
    let (mut h, live) = spied_app();
    open_logs(&mut h);
    assert_eq!(live.load(Ordering::SeqCst), 1);
    // derived: the expanded pane's Collapse button returns to list plus pane (the pane keeps its stream);
    // closing the pane leaves the detail and drops the stream.
    h.get_by_label("Collapse").click();
    h.run_steps(3);
    assert!(h.state().open_detail().is_some());
    h.get_by_label("Close pod").click();
    wait_until(&mut h, "the stream to stop", |_| {
        live.load(Ordering::SeqCst) == 0
    });
    assert_eq!(h.state().open_detail(), None);
}

#[test]
fn switching_context_drops_the_log_stream() {
    let (mut h, live) = spied_app();
    open_logs(&mut h);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    // Changed in Wave 28 (the rail's tile said it); derived: Wave 28 mock, owner approved
    // 2026-12-06: the switcher's row says it.
    crate::app::tests::wait_ring(&mut h, "kind-dev", "live");
    wait_until(&mut h, "the stream to stop", |_| {
        live.load(Ordering::SeqCst) == 0
    });
    assert_eq!(h.state().open_detail(), None);
}
