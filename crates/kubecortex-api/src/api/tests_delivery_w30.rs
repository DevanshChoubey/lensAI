//! Wave 30 through `Api` over the fixture: the owned-object watch the Tree walks.
//!
//! provenance: derived. The fixture (`fixture_backend/wave30.rs`, `demo_with_owned`) scripts one
//! `ReplicaSet` and two Pods in `shop` and refuses Jobs; the expected rows are read off that
//! script by hand. The kinds and plurals (`apps/v1 replicasets`, `batch/v1 jobs`, `v1 pods`)
//! are the Kubernetes API reference's (kubernetes.io/docs/reference/kubernetes-api/, read
//! 2026-12-07).
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_until};
use crate::FixtureBackend;
use kubecortex_core::{ContextId, OwnedKind, QueryErrorKind, QueryResult};
use std::sync::Arc;

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

#[test]
fn the_owned_watch_gives_slim_rows_with_owners_and_a_pods_phase() {
    let api = api_over(Arc::new(FixtureBackend::demo_with_owned()));
    let pods = api.watch_owned(&staging(), OwnedKind::Pod, "shop");
    wait_until(|| pods.latest().is_some());
    let Some(result) = pods.latest() else {
        panic!("an answer");
    };
    let QueryResult::Value(snapshot) = &*result else {
        panic!("rows: {result:?}");
    };
    let mut got: Vec<(&str, Option<&str>, &str)> = snapshot
        .value
        .iter()
        .map(|p| {
            (
                p.name.as_str(),
                p.phase.as_deref(),
                p.owners.first().map_or("", |o| o.name.as_str()),
            )
        })
        .collect();
    got.sort_unstable();
    assert_eq!(
        got,
        vec![
            (
                "checkout-api-7d9f8c6b5-2xkqp",
                Some("Running"),
                "checkout-api-7d9f8c6b5"
            ),
            (
                "checkout-api-7d9f8c6b5-9wq4m",
                Some("Pending"),
                "checkout-api-7d9f8c6b5"
            ),
        ]
    );
}

#[test]
fn a_refused_kind_is_a_refusal_not_an_empty_list() {
    let api = api_over(Arc::new(FixtureBackend::demo_with_owned()));
    let jobs = api.watch_owned(&staging(), OwnedKind::Job, "shop");
    wait_until(|| jobs.latest().is_some());
    let Some(result) = jobs.latest() else {
        panic!("an answer");
    };
    assert!(
        matches!(&*result, QueryResult::Error(e) if e.kind == QueryErrorKind::Forbidden),
        "{result:?}"
    );
}
