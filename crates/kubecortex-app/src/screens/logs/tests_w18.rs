//! Wave 18: the log's loading label counts from when the stream was asked for, not from the
//! first frame the view was drawn (`docs/plans/wave-18.md`: "N s" is the wait).
//! provenance: derived from design/mock/NOTES.md "Wave 18: loading (skeleton shimmer,
//! 2026-12-01)", the label rule: hidden for 2 s, then "Reading <what> from <context>... N s",
//! read with the injected clock (rule C6). The pod is fictional (rule E7).

use super::tests::{Spy, backend};
use super::{LogsCtx, LogsView};
use crate::theme::Theme;
use egui_kittest::{Harness, kittest::Queryable};
use kubecortex_api::{Api, fixture_epoch};
use kubecortex_core::{Clock, ContextId, ObjectRef, ResourceKind};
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
    view: LogsView,
    clock: Arc<Tick>,
}

#[test]
fn the_log_label_counts_from_when_the_stream_was_asked_not_from_the_first_frame() {
    let clock = Arc::new(Tick::default());
    let mut spy = Spy::new(backend(Vec::new()));
    spy.silent = true;
    let api = Api::new(Arc::new(spy), clock.clone(), Arc::new(|| {})).expect("a runtime");
    let pod = ObjectRef {
        context: ContextId("lab".to_owned()),
        namespace: Some("web".to_owned()),
        kind: ResourceKind::Pod,
        name: "api-1".to_owned(),
    };
    // The stream is asked for at the epoch; the view is first drawn 5 s later.
    let view = LogsView::with_capacity(&api, &pod, None, 100);
    clock.0.store(5, Ordering::SeqCst);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1100.0, 600.0))
        .build_ui_state(
            |ui, rig: &mut Rig| {
                if !crate::test_support::ready(ui.ctx()) {
                    return;
                }
                crate::skeleton::begin_frame(ui.ctx(), rig.clock.now(), true);
                let cx = LogsCtx {
                    theme: Theme::light(),
                    context: "lab",
                    containers: &[],
                    api: &rig.api,
                };
                rig.view.show(ui, &cx);
            },
            Rig { api, view, clock },
        );
    h.run_steps(3);
    h.get_by_label("Log stream: connecting");
    h.get_by_label_contains("Reading the log from lab\u{2026} 5 s");
}
