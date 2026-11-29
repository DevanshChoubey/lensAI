//! The Flux requests this app writes: reconcile (an annotation), suspend and resume
//! (`spec.suspend`). Each is a JSON merge patch on the object. None is the effect: the Flux
//! controller decides what to do, and the confirmation says so.

use super::flux::{FluxDetail, RECONCILE_ANNOTATION};
use super::patch::Refusal;
use serde_json::{Value, json};

/// The patch asking the controller to reconcile now. `requested_at` is the token written to the
/// annotation (an RFC 3339 time, the way the Flux CLI writes it); the controller answers by
/// copying it into `status.lastHandledReconcileAt`.
///
/// # Errors
/// [`Refusal`] when the kind takes no reconcile request, or the object is suspended (its
/// controller ignores the request until it is resumed).
pub fn reconcile_patch(detail: &FluxDetail, requested_at: &str) -> Result<Value, Refusal> {
    if let Some(why) = detail.row.kind.reconcile_refusal() {
        return Err(Refusal::new(why));
    }
    if detail.row.suspended {
        return Err(Refusal::new(
            "spec.suspend is true, so the Flux controller ignores a reconcile request until it is resumed",
        ));
    }
    if requested_at.is_empty() {
        return Err(Refusal::new("no request time was given"));
    }
    Ok(json!({"metadata": {"annotations": {RECONCILE_ANNOTATION: requested_at}}}))
}

/// The patch setting `spec.suspend` to true.
///
/// # Errors
/// [`Refusal`] when the kind has no `spec.suspend`, or the object is suspended already.
pub fn suspend_patch(detail: &FluxDetail) -> Result<Value, Refusal> {
    if let Some(why) = detail.row.kind.suspend_refusal() {
        return Err(Refusal::new(why));
    }
    if detail.row.suspended {
        return Err(Refusal::new("spec.suspend is already true"));
    }
    Ok(json!({"spec": {"suspend": true}}))
}

/// The patch setting `spec.suspend` to false. The controller reconciles when it sees the change
/// to the spec; nothing here asks it to.
///
/// # Errors
/// [`Refusal`] when the kind has no `spec.suspend`, or the object is not suspended.
pub fn resume_patch(detail: &FluxDetail) -> Result<Value, Refusal> {
    if let Some(why) = detail.row.kind.suspend_refusal() {
        return Err(Refusal::new(why));
    }
    if !detail.row.suspended {
        return Err(Refusal::new(
            "spec.suspend is not true, so there is nothing to resume",
        ));
    }
    Ok(json!({"spec": {"suspend": false}}))
}

#[cfg(test)]
mod tests {
    use super::super::flux_kinds::FluxResourceKind;
    use super::super::json::tests::object;
    use super::*;

    // provenance: `pending` verification. The request annotation `reconcile.fluxcd.io/requestedAt`
    // and `spec.suspend` are what the Flux CLI's reconcile, suspend and resume write (recalled
    // from the Flux CLI source and the "reconcile" docs, fluxcd.io/flux/cmd/flux_reconcile/; not
    // re-read this session, no network). Refusals derive from the mock (a suspended `HelmRelease`:
    // "Reconcile disabled with the reason") and rule A1.

    fn detail(kind: FluxResourceKind, suspend: bool) -> FluxDetail {
        FluxDetail::from_object(
            kind,
            &object(
                "flux-system",
                "payments",
                "5002",
                json!({"spec": {"suspend": suspend}}),
            ),
        )
    }

    #[test]
    fn reconcile_writes_only_the_annotation_and_is_refused_when_suspended() {
        let d = detail(FluxResourceKind::Kustomization, false);
        assert_eq!(
            reconcile_patch(&d, "2026-11-30T10:00:00Z"),
            Ok(
                json!({"metadata": {"annotations": {"reconcile.fluxcd.io/requestedAt": "2026-11-30T10:00:00Z"}}})
            )
        );
        assert!(reconcile_patch(&detail(FluxResourceKind::HelmRelease, true), "t").is_err());
        assert!(reconcile_patch(&d, "").is_err());
        assert!(reconcile_patch(&detail(FluxResourceKind::Alert, false), "t").is_err());
    }

    #[test]
    fn suspend_and_resume_flip_spec_suspend_and_refuse_the_no_op() {
        let running = detail(FluxResourceKind::HelmRelease, false);
        let held = detail(FluxResourceKind::HelmRelease, true);
        assert_eq!(
            suspend_patch(&running),
            Ok(json!({"spec": {"suspend": true}}))
        );
        assert!(suspend_patch(&held).is_err());
        assert_eq!(resume_patch(&held), Ok(json!({"spec": {"suspend": false}})));
        assert!(resume_patch(&running).is_err());
        assert!(suspend_patch(&detail(FluxResourceKind::ImagePolicy, false)).is_err());
    }
}
