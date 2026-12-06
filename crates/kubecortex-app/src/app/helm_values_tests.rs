//! The revealed values holder: every trigger that drops a value, and that nothing prints one.
//! provenance: derived from docs/plans/wave-6.md (guarded values reveal: 60 s, dropped on Hide, a
//! selection or revision change, leaving the screen, a context or scope change, a lock) and the
//! mock's `helmValues` ("fictional-pw" is the mock's invented secret text).

use super::*;
use crate::app::tests::TestClock;
use kubecortex_api::{Api, Confirmation, FixtureBackend, HelmScenario, TicketPoll, fixture_epoch};
use std::sync::Arc;

fn release(name: &str) -> ReleaseRef {
    ReleaseRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: "payments".to_owned(),
        name: name.to_owned(),
    }
}

fn wait<T>(mut ticket: kubecortex_api::Ticket<T>) -> T {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match ticket.poll() {
            TicketPoll::Ready(value) => return value,
            TicketPoll::Pending => {}
            TicketPoll::Lost => panic!("ticket lost"),
        }
        assert!(std::time::Instant::now() < deadline, "no answer in time");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Revealed values of payments-gateway revision 15, through the fixture backend.
fn revealed() -> RevealedValues {
    let backend = FixtureBackend::demo_with_helm(&HelmScenario::mock());
    let api = Api::new(
        Arc::new(backend),
        Arc::new(TestClock::default()),
        Arc::new(|| {}),
    )
    .expect("the runtime starts");
    let plan = wait(api.prepare_reveal_values(&release("payments-gateway"), 15)).expect("a plan");
    wait(api.reveal_values(plan, Confirmation::default())).expect("revealed")
}

fn context() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn at(secs: u64) -> SystemTime {
    fixture_epoch() + Duration::from_secs(secs)
}

fn held() -> HelmValues {
    let mut values = HelmValues::default();
    values.hold(revealed(), context(), NamespaceScope::All);
    values
}

/// Observes the app as it was when the value was revealed, except for what `change` alters.
fn observe(values: &mut HelmValues, secs: u64, change: impl FnOnce(&mut World)) {
    let mut world = World {
        context: Some(context()),
        scope: NamespaceScope::All,
        on_helm: true,
        selection: Some((release("payments-gateway"), 15)),
    };
    change(&mut world);
    values.observe(&Observed {
        context: world.context.as_ref(),
        scope: &world.scope,
        on_helm: world.on_helm,
        selection: world.selection.as_ref().map(|(r, n)| (r, *n)),
        now: at(secs),
    });
}

struct World {
    context: Option<ContextId>,
    scope: NamespaceScope,
    on_helm: bool,
    selection: Option<(ReleaseRef, i64)>,
}

#[test]
fn a_value_is_on_screen_for_sixty_seconds_then_hidden_again() {
    let mut values = held();
    let view = values.view(at(0)).expect("shown");
    assert_eq!(view.seconds_left(), 60);
    // The mock's fictional values text for payments-gateway revision 15.
    assert_eq!(
        (view.release.name.as_str(), view.revision, view.left),
        ("payments-gateway", 15, Duration::from_secs(60))
    );
    assert!(view.value.expose().starts_with(b"replicaCount: 3\n"));
    observe(&mut values, 59, |_| {});
    assert!(values.view(at(59)).is_some());
    observe(&mut values, 60, |_| {});
    assert!(values.view(at(60)).is_none());
    // Expiry leaves the "hidden again" marker for the revision.
    assert_eq!(
        values.gone().map(|(r, n)| (r.name.as_str(), n)),
        Some(("payments-gateway", 15))
    );
}

#[test]
fn a_value_past_its_time_is_never_offered_even_before_the_frame_check() {
    let values = held();
    assert!(values.view(at(61)).is_none());
}

#[test]
fn hide_drops_the_value_and_keeps_the_marker() {
    let mut values = held();
    values.hide();
    assert!(values.view(at(1)).is_none());
    assert!(values.gone().is_some());
}

#[test]
fn another_revision_selected_drops_the_value_with_no_marker() {
    let mut values = held();
    observe(&mut values, 5, |w| {
        w.selection = Some((release("payments-gateway"), 14));
    });
    assert!(values.view(at(5)).is_none());
    assert!(values.gone().is_none());
}

#[test]
fn another_release_selected_drops_the_value() {
    let mut values = held();
    observe(&mut values, 5, |w| {
        w.selection = Some((release("checkout-api"), 15));
    });
    assert!(values.view(at(5)).is_none());
}

#[test]
fn nothing_selected_drops_the_value() {
    let mut values = held();
    observe(&mut values, 5, |w| w.selection = None);
    assert!(values.view(at(5)).is_none());
}

#[test]
fn leaving_the_helm_screen_drops_the_value_and_the_marker() {
    let mut values = held();
    observe(&mut values, 5, |w| w.on_helm = false);
    assert!(values.view(at(5)).is_none());
    assert!(values.gone().is_none());
}

#[test]
fn another_context_drops_the_value() {
    let mut values = held();
    observe(&mut values, 5, |w| {
        w.context = Some(ContextId("prod-eu".to_owned()));
    });
    assert!(values.view(at(5)).is_none());
    let mut values = held();
    observe(&mut values, 5, |w| w.context = None);
    assert!(values.view(at(5)).is_none());
}

#[test]
fn another_namespace_scope_drops_the_value() {
    let mut values = held();
    observe(&mut values, 5, |w| {
        w.scope = NamespaceScope::One("payments".to_owned());
    });
    assert!(values.view(at(5)).is_none());
}

#[test]
fn a_lock_wipes_the_value_and_the_marker() {
    let mut values = held();
    values.hide();
    values.wipe();
    assert!(values.gone().is_none());
    let mut values = held();
    values.wipe();
    assert!(values.view(at(1)).is_none());
}

#[test]
fn a_second_reveal_replaces_the_first_and_clears_the_marker() {
    let mut values = held();
    values.hide();
    values.hold(revealed(), context(), NamespaceScope::All);
    assert!(values.gone().is_none());
    assert!(values.view(at(1)).is_some());
}

#[test]
fn the_countdown_repaints_when_the_second_changes() {
    let values = held();
    assert_eq!(values.next_tick(at(0)), Some(Duration::from_secs(1)));
    assert_eq!(values.next_tick(at(70)), None);
    assert_eq!(HelmValues::default().next_tick(at(0)), None);
}

#[test]
fn the_holder_never_prints_the_value() {
    // rule D7: nothing a log, a panic or a Debug could reach.
    let mut values = held();
    assert!(!format!("{values:?}").contains("fictional-pw"));
    values.hide();
    assert!(!format!("{values:?}").contains("fictional-pw"));
}
