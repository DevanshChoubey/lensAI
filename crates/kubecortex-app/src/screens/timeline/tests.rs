//! The Timeline screen: the whole app over `FixtureBackend` and a temporary data folder, so a test
//! controls the events and the saved history and looks at what the user sees. All rows are
//! fictional (rule E7).
//! provenance: derived from `design/mock/index.html` (`SCREENS.timeline`, the `w40st` and `w40tx`
//! states in `design/mock/NOTES.md`) and rules C5, D7. Times are hand-derived against the fixed
//! clock `fixture_epoch()`: a change saved 5 minutes before it is newer than one 20 minutes before,
//! and 20 minutes is outside the 15 min range.

use crate::app::tests::{harness_over, wait_until};
use crate::app::{App, Services};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::changes_log::{ChangeKind, DiffLine};
use kubecortex_api::history_store::{SCHEMA_VERSION, StoredChange, file_name};
use kubecortex_api::{FixtureBackend, Scenario, SettingsStore, Step, fixture_epoch};
use kubecortex_core::{
    Clock, ContextId, ContextInfo, EventRow, EventType, QueryErrorKind, ResourceKind, ResultScope,
    Settings,
};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub(super) type AppH = Harness<'static, App>;

pub(super) const MIN: Duration = Duration::from_mins(1);
/// A value that must never reach a file or the screen.
const SENTINEL: &str = "s3cr3t-sentinel-value";

pub(super) struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> std::time::SystemTime {
        fixture_epoch()
    }
}

/// A folder under the system's temporary one, removed when dropped (no new dependency for it).
pub(super) struct Tmp(std::path::PathBuf);

impl Tmp {
    pub(super) fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("kubecortex-w40-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

fn lab() -> ContextId {
    ContextId("lab".to_owned())
}

fn event(kind: &str, name: &str, ns: &str, ty: EventType, reason: &str, ago: Duration) -> EventRow {
    EventRow {
        namespace: ns.to_owned(),
        involved: (kind.to_owned(), name.to_owned()),
        event_type: ty,
        reason: reason.to_owned(),
        message: format!("{reason} happened"),
        count: 1,
        first_seen: None,
        last_seen: fixture_epoch().checked_sub(ago),
    }
}

pub(super) fn change(
    ns: &str,
    kind: ResourceKind,
    name: &str,
    ago: Duration,
    what: &str,
) -> StoredChange {
    let at = fixture_epoch().checked_sub(ago).unwrap();
    StoredChange {
        at_ms: u64::try_from(
            at.duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis(),
        )
        .unwrap(),
        namespace: Some(ns.to_owned()),
        kind,
        name: name.to_owned(),
        change: ChangeKind::Spec,
        what: what.to_owned(),
        diff: vec![DiffLine {
            path: "spec.replicas".to_owned(),
            before: Some("2".to_owned()),
            after: Some("3".to_owned()),
        }],
        by: Some("helm".to_owned()),
    }
}

fn write_store(dir: &Path, header: &str, rows: &[StoredChange]) {
    let mut text = format!("{header}\n");
    for r in rows {
        text.push_str(&serde_json::to_string(r).unwrap());
        text.push('\n');
    }
    std::fs::write(dir.join(file_name(&lab())), text).unwrap();
}

pub(super) fn header() -> String {
    format!("{{\"schema_version\":{SCHEMA_VERSION}}}")
}

/// The app on the context `lab`, on its Timeline, once the events answered.
fn timeline(events: Vec<Step<EventRow>>, dir: Option<&Path>) -> AppH {
    let info = ContextInfo {
        id: lab(),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: true,
    };
    let scenario = Scenario {
        events,
        ..Scenario::default()
    };
    let backend = FixtureBackend::new(vec![(info, scenario)]);
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        history_dir: dir.map(Path::to_path_buf),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(backend),
        Arc::new(FixedClock),
        Arc::new(|| {}),
        services,
    )
    .with_zone(crate::shell::ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1440.0, 900.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    // `lab` is the only context: Alt+1 opens it (Alt+2 names a row that is not there).
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    wait_until(&mut h, "the sidebar", |h| has_label(h, "Timeline"));
    h.get_all_by_label("Timeline").next().unwrap().click();
    wait_until(&mut h, "the Timeline", |h| has_label(h, "Time range"));
    h.run_steps(3);
    h
}

fn rows(events: Vec<EventRow>) -> Vec<Step<EventRow>> {
    vec![Step::Rows(events, ResultScope::Complete)]
}

/// Whether any node's label holds `text`; a name can be on its row and on its Diff button.
pub(super) fn has_label(h: &AppH, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn y_of(h: &AppH, text: &str) -> f32 {
    h.get_all_by_label(text).next().unwrap().rect().min.y
}

#[test]
fn events_and_saved_changes_share_one_feed_newest_first() {
    let dir = Tmp::new();
    write_store(
        dir.path(),
        &header(),
        &[
            change(
                "checkout",
                ResourceKind::Deployment,
                "checkout-api",
                5 * MIN,
                "spec.replicas changed",
            ),
            change(
                "payments",
                ResourceKind::Deployment,
                "payments-gateway",
                40 * MIN,
                "spec.replicas changed",
            ),
        ],
    );
    let mut h = timeline(
        rows(vec![event(
            "Pod",
            "orders-worker-1",
            "checkout",
            EventType::Warning,
            "BackOff",
            10 * MIN,
        )]),
        Some(dir.path()),
    );
    wait_until(&mut h, "the saved changes", |h| {
        has_label(h, "checkout-api")
    });
    // Default range is 1 hour: the 5 min change, the 10 min event and the 40 min change, newest first.
    assert!(y_of(&h, "checkout-api") < y_of(&h, "orders-worker-1"));
    assert!(y_of(&h, "orders-worker-1") < y_of(&h, "payments-gateway"));
}

#[test]
fn the_range_and_warnings_only_filters_narrow_the_feed() {
    let dir = Tmp::new();
    write_store(
        dir.path(),
        &header(),
        &[
            change(
                "checkout",
                ResourceKind::Deployment,
                "checkout-api",
                5 * MIN,
                "spec.replicas changed",
            ),
            change(
                "payments",
                ResourceKind::Deployment,
                "payments-gateway",
                40 * MIN,
                "spec.replicas changed",
            ),
        ],
    );
    let mut h = timeline(
        rows(vec![event(
            "Pod",
            "orders-worker-1",
            "checkout",
            EventType::Warning,
            "BackOff",
            10 * MIN,
        )]),
        Some(dir.path()),
    );
    wait_until(&mut h, "the saved changes", |h| {
        has_label(h, "payments-gateway")
    });
    h.get_all_by_label("15 min").next().unwrap().click();
    h.run_steps(3);
    // derived: 40 minutes is outside 15 min, 5 and 10 minutes are inside.
    assert!(!has_label(&h, "payments-gateway"));
    assert!(has_label(&h, "checkout-api"));
    h.get_all_by_label("Warnings only").next().unwrap().click();
    h.run_steps(3);
    // derived: a spec change is not a warning; the Warning event is.
    assert!(!has_label(&h, "checkout-api"));
    assert!(has_label(&h, "orders-worker-1"));
}

#[test]
fn a_secret_change_shows_key_names_and_sizes_and_never_a_value() {
    let dir = Tmp::new();
    let mut secret = change(
        "checkout",
        ResourceKind::Secret,
        "orders-queue",
        3 * MIN,
        "key password changed size, key vhost added (values are not stored)",
    );
    secret.diff = vec![
        DiffLine {
            path: "data[password]".to_owned(),
            before: Some("24 bytes".to_owned()),
            after: Some("32 bytes".to_owned()),
        },
        DiffLine {
            path: "data[vhost]".to_owned(),
            before: None,
            after: Some("8 bytes".to_owned()),
        },
    ];
    secret.by = None;
    write_store(dir.path(), &header(), &[secret]);
    let mut h = timeline(rows(Vec::new()), Some(dir.path()));
    wait_until(&mut h, "the Secret change", |h| {
        has_label(h, "orders-queue")
    });
    h.get_all_by_label("Diff of orders-queue")
        .next()
        .unwrap()
        .click();
    h.run_steps(3);
    assert!(has_label(&h, "password: 24 bytes"));
    assert!(has_label(&h, "password: 32 bytes"));
    assert!(has_label(&h, "vhost: 8 bytes"));
    // derived (D7): nothing the test could call a value was put anywhere, and the screen has none.
    assert!(!has_label(&h, SENTINEL));
    let file = std::fs::read_to_string(dir.path().join(file_name(&lab()))).unwrap();
    assert!(!file.contains(SENTINEL));
}

#[test]
fn an_unreadable_store_is_one_line_and_the_file_is_left_alone() {
    let dir = Tmp::new();
    std::fs::write(dir.path().join(file_name(&lab())), "not json at all\n").unwrap();
    let mut h = timeline(
        rows(vec![event(
            "Pod",
            "orders-worker-1",
            "checkout",
            EventType::Warning,
            "BackOff",
            10 * MIN,
        )]),
        Some(dir.path()),
    );
    wait_until(&mut h, "the store line", |h| {
        has_label(h, "Saved changes could not be read")
    });
    // The events still show; nothing was deleted or rewritten.
    assert!(has_label(&h, "orders-worker-1"));
    let file = std::fs::read_to_string(dir.path().join(file_name(&lab()))).unwrap();
    assert_eq!(file, "not json at all\n");
}

#[test]
fn an_older_schema_is_one_line_and_the_file_is_left_alone() {
    let dir = Tmp::new();
    let text = "{\"schema_version\":0}\n";
    std::fs::write(dir.path().join(file_name(&lab())), text).unwrap();
    let mut h = timeline(rows(Vec::new()), Some(dir.path()));
    wait_until(&mut h, "the schema line", |h| {
        has_label(h, "written by an older version")
    });
    let file = std::fs::read_to_string(dir.path().join(file_name(&lab()))).unwrap();
    assert_eq!(file, text);
}

#[test]
fn events_forbidden_in_some_namespaces_are_named_in_one_line() {
    let events = vec![Step::Rows(
        vec![event(
            "Pod",
            "orders-worker-1",
            "checkout",
            EventType::Warning,
            "BackOff",
            10 * MIN,
        )],
        ResultScope::Partial {
            missing: vec!["payments".to_owned(), "ledger-sync".to_owned()],
        },
    )];
    let mut h = timeline(events, None);
    // derived (mock `w40st=partial`): the line names the namespaces and says missing, not zero.
    wait_until(&mut h, "the partial line", |h| {
        has_label(h, "no access in 2 places (payments, ledger-sync)")
    });
    assert!(has_label(&h, "orders-worker-1"));
}

#[test]
fn a_quiet_cluster_says_it_is_the_cluster_not_a_filter() {
    let h = timeline(rows(Vec::new()), None);
    assert!(has_label(&h, "This is the cluster, not a filter"));
}

#[test]
fn an_events_read_that_failed_is_one_line_and_saved_changes_still_show() {
    let dir = Tmp::new();
    write_store(
        dir.path(),
        &header(),
        &[change(
            "checkout",
            ResourceKind::Deployment,
            "checkout-api",
            5 * MIN,
            "spec.replicas changed",
        )],
    );
    let events = vec![Step::Failed(
        QueryErrorKind::Forbidden,
        "events is forbidden".to_owned(),
    )];
    let mut h = timeline(events, Some(dir.path()));
    wait_until(&mut h, "the saved change", |h| has_label(h, "checkout-api"));
    wait_until(&mut h, "the events line", |h| {
        has_label(h, "Events could not be read")
    });
}
