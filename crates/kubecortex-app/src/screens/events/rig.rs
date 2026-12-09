//! A test rig that draws the Events or the Problems screen inside the real shell, over a
//! `FixtureBackend` events watch and a hand-built problems result, so a test controls every input
//! the screen reads and can look at what the screen left in its state.

use crate::screens::{Feed, Feeds};
use crate::shell::{ClockZone, ContentCtx, ContextView, NavItem, RailStatus, Shell, ShellView};
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{Api, FixtureBackend, Scenario, Step, Watch, fixture_epoch};
use kubecortex_core::{
    Clock, ContextId, ContextInfo, EventRow, NamespaceScope, Problem, QueryResult, ResultScope,
};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Which screen the rig draws.
#[derive(Clone, Copy)]
pub(in crate::screens) enum Which {
    Events,
    Problems,
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        fixture_epoch()
    }
}

/// Everything the screen under test needs, drawn each frame.
pub(in crate::screens) struct Rig {
    pub(in crate::screens) api: Api,
    watch: Option<Watch<EventRow>>,
    shell: Shell,
    contexts: Vec<ContextView>,
    context: ContextId,
    which: Which,
    pub(in crate::screens) events: super::State,
    pub(in crate::screens) problems: crate::screens::problems::State,
    problem_result: Option<QueryResult<Vec<Problem>>>,
    /// The grouped Problems content (Wave 37), set by a test.
    pub(in crate::screens) problem_view: Option<QueryResult<kubecortex_api::sre::ProblemsView>>,
}

pub(in crate::screens) type H = Harness<'static, Rig>;

/// A harness at the size of the screenshots, with the Events watch scripted by `steps` (none: no
/// events watch, for the Problems screen) and `problems` as the result of `Api::problems`.
pub(in crate::screens) fn rig(
    which: Which,
    steps: Vec<Step<EventRow>>,
    problems: Option<QueryResult<Vec<Problem>>>,
) -> H {
    let info = ContextInfo {
        id: ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: true,
    };
    let has_watch = !steps.is_empty();
    let scenario = Scenario {
        events: steps,
        ..Scenario::default()
    };
    let backend = FixtureBackend::new(vec![(info.clone(), scenario)]);
    let Ok(api) = Api::new(Arc::new(backend), Arc::new(FixedClock), Arc::new(|| {})) else {
        panic!("the runtime starts");
    };
    let watch = has_watch.then(|| api.watch_events(&info.id, NamespaceScope::All, None));
    let mut shell = Shell::new();
    shell.go(match which {
        Which::Events => NavItem::Events,
        Which::Problems => NavItem::Problems,
    });
    let rig = Rig {
        api,
        watch,
        shell,
        contexts: vec![ContextView::from_info(
            0,
            &info,
            false,
            RailStatus::not_opened(),
        )],
        context: info.id,
        which,
        events: super::State::default(),
        problems: crate::screens::problems::State::default(),
        problem_result: problems,
        problem_view: None,
    };
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .build_ui_state(
            |ui, rig: &mut Rig| {
                if crate::test_support::ready(ui.ctx()) {
                    rig.draw(ui);
                }
            },
            rig,
        )
}

impl Rig {
    fn draw(&mut self, ui: &mut egui::Ui) {
        let latest = self.watch.as_ref().and_then(Watch::latest);
        let feeds = Feeds {
            reveal: crate::confirm::RevealView::default(),
            api: &self.api,
            pods: none(),
            deployments: none(),
            nodes: none(),
            events: Feed {
                watch: self.watch.as_ref(),
                result: latest.as_deref(),
                started: None,
                reading_again: None,
            },
            problems: self.problem_result.as_ref(),
            problems_again: None,
            problems_view: self.problem_view.as_ref(),
            kind: None,
            kind_detail: None,
            secrets: None,
            custom: None,
            discovery: None,
            metrics: None,
            ops: None,
            overview: None,
            forwards: &[],
            terminals: &[],
            leftover: None,
            terminal_notes: &[],
            terminal_closing: false,
            releases: None,
            topology: None,
            helm_values: None,
            helm_detail: None,
        };
        let scope = NamespaceScope::All;
        let view = ShellView {
            contexts: &self.contexts,
            current: Some(&self.context),
            scope: &scope,
            namespaces: None,
            now: fixture_epoch(),
            zone: ClockZone::Utc,
        };
        let which = self.which;
        let (events, problems) = (&mut self.events, &mut self.problems);
        let mut out = Vec::new();
        self.shell
            .show(ui, &view, |ui, ctx: &mut ContentCtx<'_>| match which {
                Which::Events => super::show(ui, ctx, events, &feeds, &mut out),
                Which::Problems => {
                    crate::screens::problems::show(ui, ctx, problems, &feeds, &mut out);
                }
            });
    }
}

fn none<'a, T>() -> Feed<'a, T> {
    Feed {
        watch: None,
        result: None,
        started: None,
        reading_again: None,
    }
}

/// Steps the harness until `ready` holds, in real time (the fixture backend runs on its own
/// thread), up to a bound.
pub(in crate::screens) fn wait(h: &mut H, what: &str, ready: impl Fn(&H) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        if ready(h) {
            h.run_steps(2);
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Whether some label contains `text`.
pub(in crate::screens) fn has(h: &H, text: &str) -> bool {
    h.query_by_label_contains(text).is_some()
}

/// A complete, live result.
pub(in crate::screens) fn live<T>(value: T) -> QueryResult<T> {
    QueryResult::Value(kubecortex_core::Snapshot {
        value,
        freshness: kubecortex_core::Freshness::Live,
        scope: ResultScope::Complete,
    })
}
