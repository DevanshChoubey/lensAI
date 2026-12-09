//! Shared fictional data for the detector tests (rule E7).

use crate::sre::inputs::Inputs;
use kubecortex_core::sre::Input;
use kubecortex_core::{ContextId, Freshness, ObjectRef, ResourceKind};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_hours(500_000)
}

pub(crate) fn ago(minutes: u64) -> SystemTime {
    now() - Duration::from_mins(minutes)
}

pub(crate) fn ctx() -> ContextId {
    ContextId("staging-eu".to_owned())
}

pub(crate) fn blank() -> Inputs {
    Inputs::unread(ctx(), now())
}

pub(crate) fn obj(kind: ResourceKind, ns: Option<&str>, name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx(),
        namespace: ns.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

pub(crate) fn read<T>(rows: Vec<T>) -> Input<T> {
    Input::read(rows, Freshness::Live)
}
