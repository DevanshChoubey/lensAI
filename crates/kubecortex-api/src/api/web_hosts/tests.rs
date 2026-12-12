//! Wave 36 on `Api`: the update check, over a loopback server (rule E4: no real endpoint).
#![cfg(feature = "fixtures")]

use super::{UPDATE_INTERVAL_SECS, update_due};
use crate::api::test_support_free::{api_over, wait_ticket};
use crate::external::OfflineGate;
use crate::external::test_server::{answer, serve};
use crate::web::HttpClient;
use crate::web::updates::UpdateOutcome;
use crate::{Api, FixtureBackend};
use kubecortex_core::UpdateCheck;
use std::sync::Arc;

struct Rig {
    api: Api,
    seen: Arc<std::sync::Mutex<Vec<String>>>,
    _runtime: tokio::runtime::Runtime,
}

fn rig(replies: Vec<String>) -> Rig {
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (base, seen) = runtime.block_on(serve(replies));
    let api = api_over(Arc::new(FixtureBackend::demo())).with_web(
        Arc::new(HttpClient::new(OfflineGate::new(), false)),
        format!("{base}/releases/latest"),
    );
    Rig {
        api,
        seen,
        _runtime: runtime,
    }
}

#[test]
fn weekly_is_due_when_never_checked_or_a_week_has_passed_and_off_never_is() {
    // provenance: derived from the mock ("once a week, and when you turn it on") and rule D6.
    let now = 1_800_000_000;
    assert!(!update_due(UpdateCheck::Off, None, now));
    assert!(!update_due(UpdateCheck::Off, Some(0), now));
    assert!(update_due(UpdateCheck::Weekly, None, now));
    assert!(!update_due(
        UpdateCheck::Weekly,
        Some(now - UPDATE_INTERVAL_SECS + 1),
        now
    ));
    assert!(update_due(
        UpdateCheck::Weekly,
        Some(now - UPDATE_INTERVAL_SECS),
        now
    ));
    assert!(
        update_due(UpdateCheck::Weekly, Some(now + 5), now),
        "a clock moved back is due"
    );
    assert_eq!(UPDATE_INTERVAL_SECS, 604_800, "7 * 24 * 3600");
}

#[test]
fn a_check_answers_and_records_when_it_ran() {
    // provenance: derived from the mock ("a newer version is shown with a link") and from the
    // setting's meaning: last_checked is when the feed was asked.
    let rig = rig(vec![answer(
        "200 OK",
        "",
        r#"{"tag_name":"v9.9.9","html_url":"https://github.com/DevanshChoubey/lensAI/releases/tag/v9.9.9"}"#,
    )]);
    assert_eq!(
        rig.api.settings_store().settings().update_last_checked,
        None
    );
    let got = wait_ticket(rig.api.update_check("0.1.0"));
    assert!(matches!(got, UpdateOutcome::Newer { .. }), "{got:?}");
    assert!(
        rig.api
            .settings_store()
            .settings()
            .update_last_checked
            .is_some()
    );
    assert_eq!(rig.seen.lock().unwrap().len(), 1);
}
