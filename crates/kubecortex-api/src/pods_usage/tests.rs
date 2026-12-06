//! provenance: derived from rule A1 and the approved Wave 24 mock (row C3): a dash has one of
//! these reasons. The pods are fictional.
use super::*;
use crate::fixture_backend::pod;
use kubecortex_core::{
    ContextId, Freshness, ObjectRef, QueryError, ResourceKind, ResultScope, Snapshot, Target,
};
use std::time::{Duration, UNIX_EPOCH};

fn usage(namespace: &str, name: &str) -> PodUsage {
    PodUsage {
        pod: ObjectRef {
            context: ContextId("staging-eu".into()),
            namespace: Some(namespace.into()),
            kind: ResourceKind::Pod,
            name: name.into(),
        },
        cpu_millis: 12,
        memory_bytes: 1 << 20,
        at: UNIX_EPOCH,
    }
}

fn read(rows: Vec<PodUsage>) -> QueryResult<Vec<PodUsage>> {
    QueryResult::Value(Snapshot {
        value: rows,
        freshness: Freshness::Snapshot { at: UNIX_EPOCH },
        scope: ResultScope::Complete,
    })
}

fn failed(kind: QueryErrorKind) -> QueryResult<Vec<PodUsage>> {
    QueryResult::Error(QueryError {
        kind,
        target: Target {
            context: ContextId("staging-eu".into()),
            namespace: None,
            kind: "PodMetrics".into(),
            name: None,
        },
        message: "no".into(),
    })
}

fn row(namespace: &str, name: &str, status: &str) -> PodRow {
    pod(
        namespace,
        name,
        status,
        (1, 1),
        0,
        None,
        Duration::from_mins(1),
    )
}

#[test]
fn a_pod_without_a_sample_says_why() {
    let mut all = PodsUsage::default();
    all.add(ReadScope::All, read(vec![usage("shop", "api")]));
    assert_eq!(
        all.of(&row("shop", "api", "Running")),
        Ok(&usage("shop", "api"))
    );
    assert_eq!(
        all.of(&row("shop", "new", "Running")),
        Err(NoUsage::NotSampled)
    );
    assert_eq!(
        all.of(&row("shop", "old", "Completed")),
        Err(NoUsage::NotRunning)
    );
    // The same name in another namespace is another pod.
    assert_eq!(
        all.of(&row("bank", "api", "Running")),
        Err(NoUsage::NotSampled)
    );
    assert_eq!(all.nothing(), None);
}

#[test]
fn one_namespace_that_cannot_be_read_does_not_hide_the_others() {
    let mut two = PodsUsage::default();
    two.add(
        ReadScope::One("shop".into()),
        read(vec![usage("shop", "api")]),
    );
    two.add(
        ReadScope::One("bank".into()),
        failed(QueryErrorKind::Forbidden),
    );
    assert!(two.of(&row("shop", "api", "Running")).is_ok());
    assert_eq!(
        two.of(&row("bank", "api", "Running")),
        Err(NoUsage::NoAccess)
    );
    assert_eq!(two.nothing(), None);
}

#[test]
fn a_reason_for_every_pod_is_said_once() {
    let mut none = PodsUsage::default();
    let reason = "no metrics server".to_owned();
    none.add(ReadScope::All, QueryResult::Unsupported { reason });
    assert_eq!(none.nothing(), Some(&NoUsage::NoMetricsServer));
    let mut broken = PodsUsage::default();
    broken.add(ReadScope::All, failed(QueryErrorKind::Other));
    assert_eq!(broken.nothing(), Some(&NoUsage::Failed("no".into())));
}
