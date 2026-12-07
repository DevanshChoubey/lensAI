//! Flux resources as rows and details. One generic parser reads every kind of
//! [`FluxResourceKind`]: the `Ready` condition, `spec.suspend` and the revision are the same
//! shape across the Flux controllers (`status.conditions`, `spec.suspend`), and only the
//! revision's field differs by kind.

use super::flux_kinds::FluxResourceKind;
use super::json::{field, field_text, items, text, time, walk};
use super::reported::Reported;
use crate::operators::{CustomObject, FluxReady};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::SystemTime;

/// The annotation a reconcile request is written to.
/// The annotation Flux watches to start a reconcile (`reconcile.fluxcd.io/requestedAt`).
pub const RECONCILE_ANNOTATION: &str = "reconcile.fluxcd.io/requestedAt";

/// The object a `Kustomization` or `HelmRelease` takes its content from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FluxSourceRef {
    /// `kind`, as written.
    pub kind: String,
    /// `name`.
    pub name: String,
    /// `namespace`, when the reference sets one.
    pub namespace: Option<String>,
}

impl FluxSourceRef {
    fn read(value: &Value) -> Option<Self> {
        Some(Self {
            kind: text(value, &["kind"])?.to_owned(),
            name: text(value, &["name"])?.to_owned(),
            namespace: text(value, &["namespace"]).map(str::to_owned),
        })
    }
}

/// The one line that says what the object points at: a path, a chart or a URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FluxTarget {
    /// What it is: `Path`, `Chart` or `URL`.
    pub label: String,
    /// The value.
    pub value: String,
}

/// One row of a Flux list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FluxRow {
    /// Which Flux kind.
    pub kind: FluxResourceKind,
    /// The namespace.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// The version a gated patch binds to (rule A5).
    pub resource_version: String,
    /// The `Ready` condition. `Value(FluxReady::Absent)` means the object has none (not
    /// reconciled yet); `Unsupported` means its status was a string the app does not know.
    pub ready: Reported<FluxReady>,
    /// The `Ready` condition's message.
    pub message: Option<String>,
    /// `spec.suspend`; a missing field is `false`, the API's default.
    pub suspended: bool,
    /// The revision last applied (`Kustomization`), offered (a source's artifact) or released
    /// (`HelmRelease` chart version). `Unsupported` for kinds the app does not read one for.
    pub revision: Reported<String>,
    /// The source the object reads from, when it names one.
    pub source_ref: Option<FluxSourceRef>,
    /// The path, chart or URL.
    pub target: Option<FluxTarget>,
    /// `spec.interval`.
    pub interval: Option<String>,
    /// `metadata.creationTimestamp`.
    pub created: Option<SystemTime>,
    /// Wave 29: the `Ready` condition's `lastTransitionTime`: when it last changed.
    #[serde(default)]
    pub ready_since: Option<SystemTime>,
    /// Wave 30: a source's `spec.url` (`GitRepository`, `OCIRepository`, `HelmRepository`);
    /// `None` for kinds that have no such field (a `Bucket` names an endpoint and a bucket).
    #[serde(default)]
    pub url: Option<String>,
    /// Wave 30: the namespace the object deploys to. A `Kustomization`'s `spec.targetNamespace`
    /// (unset: each manifest keeps its own namespace, so `None`); a `HelmRelease`'s
    /// `spec.targetNamespace`, which Flux defaults to the `HelmRelease`'s own namespace. `None`
    /// for the other kinds.
    #[serde(default)]
    pub destination: Option<String>,
}

fn ready_condition(o: &CustomObject) -> Option<&Value> {
    let status = o.fields.get("status")?;
    items(status, &["conditions"])
        .iter()
        .find(|c| c.get("type").and_then(Value::as_str) == Some("Ready"))
}

fn revision_of(kind: FluxResourceKind, o: &CustomObject) -> Reported<String> {
    let at = |name: &str, path: &[&str]| match field_text(o, name, path) {
        Some(r) => Reported::Value(r.to_owned()),
        None => Reported::Absent,
    };
    match kind {
        FluxResourceKind::GitRepository
        | FluxResourceKind::OciRepository
        | FluxResourceKind::HelmRepository
        | FluxResourceKind::HelmChart
        | FluxResourceKind::Bucket => at("status", &["artifact", "revision"]),
        FluxResourceKind::Kustomization => at("status", &["lastAppliedRevision"]),
        FluxResourceKind::HelmRelease => {
            let newest = field(o, "status", &["history"])
                .and_then(Value::as_array)
                .and_then(|h| h.first())
                .and_then(|h| text(h, &["chartVersion"]));
            newest.map_or(Reported::Absent, |v| Reported::Value(v.to_owned()))
        }
        FluxResourceKind::ImageRepository
        | FluxResourceKind::ImagePolicy
        | FluxResourceKind::ImageUpdateAutomation
        | FluxResourceKind::Alert
        | FluxResourceKind::Provider
        | FluxResourceKind::Receiver => Reported::Unsupported {
            reason: format!("no revision is read for {}", kind.kind_name()),
        },
    }
}

fn target_of(kind: FluxResourceKind, o: &CustomObject) -> Option<FluxTarget> {
    let (label, value) = match kind {
        FluxResourceKind::Kustomization => ("Path", field_text(o, "spec", &["path"])),
        FluxResourceKind::HelmRelease => {
            ("Chart", field_text(o, "spec", &["chart", "spec", "chart"]))
        }
        FluxResourceKind::GitRepository
        | FluxResourceKind::OciRepository
        | FluxResourceKind::HelmRepository
        | FluxResourceKind::Bucket => ("URL", field_text(o, "spec", &["url"])),
        FluxResourceKind::HelmChart => ("Chart", field_text(o, "spec", &["chart"])),
        FluxResourceKind::ImageRepository => ("Image", field_text(o, "spec", &["image"])),
        FluxResourceKind::ImagePolicy
        | FluxResourceKind::ImageUpdateAutomation
        | FluxResourceKind::Alert
        | FluxResourceKind::Provider
        | FluxResourceKind::Receiver => return None,
    };
    value.map(|v| FluxTarget {
        label: label.to_owned(),
        value: v.to_owned(),
    })
}

fn url_of(kind: FluxResourceKind, o: &CustomObject) -> Option<String> {
    match kind {
        FluxResourceKind::GitRepository
        | FluxResourceKind::OciRepository
        | FluxResourceKind::HelmRepository => field_text(o, "spec", &["url"]).map(str::to_owned),
        FluxResourceKind::Bucket
        | FluxResourceKind::HelmChart
        | FluxResourceKind::Kustomization
        | FluxResourceKind::HelmRelease
        | FluxResourceKind::ImageRepository
        | FluxResourceKind::ImagePolicy
        | FluxResourceKind::ImageUpdateAutomation
        | FluxResourceKind::Alert
        | FluxResourceKind::Provider
        | FluxResourceKind::Receiver => None,
    }
}

fn destination_of(kind: FluxResourceKind, o: &CustomObject) -> Option<String> {
    let target = field_text(o, "spec", &["targetNamespace"])
        .filter(|ns| !ns.is_empty())
        .map(str::to_owned);
    match kind {
        FluxResourceKind::Kustomization => target,
        FluxResourceKind::HelmRelease => target.or_else(|| o.namespace.clone()),
        FluxResourceKind::GitRepository
        | FluxResourceKind::OciRepository
        | FluxResourceKind::HelmRepository
        | FluxResourceKind::Bucket
        | FluxResourceKind::HelmChart
        | FluxResourceKind::ImageRepository
        | FluxResourceKind::ImagePolicy
        | FluxResourceKind::ImageUpdateAutomation
        | FluxResourceKind::Alert
        | FluxResourceKind::Provider
        | FluxResourceKind::Receiver => None,
    }
}

fn source_ref_of(kind: FluxResourceKind, o: &CustomObject) -> Option<FluxSourceRef> {
    let spec = o.fields.get("spec")?;
    let at = match kind {
        FluxResourceKind::Kustomization | FluxResourceKind::HelmChart => walk(spec, &["sourceRef"]),
        FluxResourceKind::HelmRelease => {
            walk(spec, &["chart", "spec", "sourceRef"]).or_else(|| walk(spec, &["chartRef"]))
        }
        FluxResourceKind::GitRepository
        | FluxResourceKind::OciRepository
        | FluxResourceKind::HelmRepository
        | FluxResourceKind::Bucket
        | FluxResourceKind::ImageRepository
        | FluxResourceKind::ImagePolicy
        | FluxResourceKind::ImageUpdateAutomation
        | FluxResourceKind::Alert
        | FluxResourceKind::Provider
        | FluxResourceKind::Receiver => None,
    };
    at.and_then(FluxSourceRef::read)
}

impl FluxRow {
    /// Parses one object of `kind`. Never fails: what cannot be read is `Absent` or
    /// `Unsupported`.
    pub fn from_object(kind: FluxResourceKind, o: &CustomObject) -> Self {
        let cond = ready_condition(o);
        let ready_input = cond.map(|c| {
            (
                c.get("status").and_then(Value::as_str).unwrap_or(""),
                c.get("reason").and_then(Value::as_str),
            )
        });
        let ready = match FluxReady::parse(ready_input) {
            Ok(ready) => Reported::Value(ready),
            Err(unknown) => Reported::Unsupported {
                reason: unknown.reason(),
            },
        };
        Self {
            kind,
            namespace: o.namespace.clone(),
            name: o.name.clone(),
            resource_version: o.resource_version.clone(),
            ready,
            message: cond.and_then(|c| text(c, &["message"])).map(str::to_owned),
            suspended: field(o, "spec", &["suspend"])
                .and_then(Value::as_bool)
                .unwrap_or(false),
            revision: revision_of(kind, o),
            source_ref: source_ref_of(kind, o),
            target: target_of(kind, o),
            interval: field_text(o, "spec", &["interval"]).map(str::to_owned),
            created: o.created,
            ready_since: cond.and_then(|c| time(c, &["lastTransitionTime"])),
            url: url_of(kind, o),
            destination: destination_of(kind, o),
        }
    }
}

/// One condition of a Flux object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FluxCondition {
    /// `type`, for example `Ready` or `Stalled`.
    pub kind: String,
    /// `status`, as written (`True`, `False`, `Unknown`).
    pub status: String,
    /// `reason`.
    pub reason: Option<String>,
    /// `message`.
    pub message: Option<String>,
    /// `lastTransitionTime`.
    pub last_transition: Option<SystemTime>,
}

/// A Flux object with everything its side pane shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FluxDetail {
    /// The list row.
    pub row: FluxRow,
    /// `status.conditions`, in the order the controller wrote them.
    pub conditions: Vec<FluxCondition>,
    /// `status.lastAttemptedRevision`: what the controller tried last, which differs from the
    /// applied revision when the last attempt failed.
    pub last_attempted_revision: Option<String>,
    /// How many objects `status.inventory.entries` lists (a `Kustomization`'s applied objects).
    pub inventory_count: Option<u32>,
    /// The reconcile request annotation, when one is on the object.
    pub reconcile_requested: Option<String>,
    /// `status.lastHandledReconcileAt`: the request the controller last answered. A request that
    /// differs from this one has not been handled yet.
    pub last_handled_reconcile: Option<String>,
}

impl FluxDetail {
    /// Parses one object of `kind` with its details.
    pub fn from_object(kind: FluxResourceKind, o: &CustomObject) -> Self {
        let status = o.fields.get("status");
        let conditions = status.map_or_else(Vec::new, |s| {
            items(s, &["conditions"])
                .iter()
                .filter_map(|c| {
                    Some(FluxCondition {
                        kind: text(c, &["type"])?.to_owned(),
                        status: text(c, &["status"])?.to_owned(),
                        reason: text(c, &["reason"]).map(str::to_owned),
                        message: text(c, &["message"]).map(str::to_owned),
                        last_transition: time(c, &["lastTransitionTime"]),
                    })
                })
                .collect()
        });
        Self {
            row: FluxRow::from_object(kind, o),
            conditions,
            last_attempted_revision: field_text(o, "status", &["lastAttemptedRevision"])
                .map(str::to_owned),
            inventory_count: field(o, "status", &["inventory", "entries"])
                .and_then(Value::as_array)
                .map(|e| u32::try_from(e.len()).unwrap_or(u32::MAX)),
            reconcile_requested: o
                .annotations
                .get(RECONCILE_ANNOTATION)
                .filter(|v| !v.is_empty())
                .cloned(),
            last_handled_reconcile: field_text(o, "status", &["lastHandledReconcileAt"])
                .map(str::to_owned),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::json::tests::object;
    use super::*;
    use serde_json::json;

    // provenance: `pending` verification for field paths, recalled from the Flux API references
    // (not re-read this session, no network): `Kustomization` `spec.path`, `spec.sourceRef`,
    // `spec.suspend`, `status.lastAppliedRevision`, `status.lastAttemptedRevision`,
    // `status.inventory.entries`, `status.lastHandledReconcileAt`; sources
    // `status.artifact.revision`; `HelmRelease` `spec.chart.spec.{chart,sourceRef}` and
    // `status.history[].chartVersion`. The Ready condition semantics are the ones step 0's
    // `FluxReady` already carries (`Kustomization` docs, read 2026-11-30). Mock states derived
    // from design/mock/index.html FLUX.

    fn kustomization(fields: Value) -> CustomObject {
        object("flux-system", "payments", "5002", fields)
    }

    #[test]
    fn a_failing_kustomization_reads_ready_false_with_its_message_and_revisions() {
        let o = kustomization(json!({
        "spec": {"path": "./apps/payments", "interval": "10m",
                 "sourceRef": {"kind": "GitRepository", "name": "platform"}},
        "status": {
            "lastAppliedRevision": "main@sha1:3f9c2a1",
            "lastAttemptedRevision": "main@sha1:8d20be4",
            "conditions": [{"type": "Ready", "status": "False", "reason": "ReconciliationFailed",
                            "message": "dry-run failed"}],
            "inventory": {"entries": [{"id": "a"}, {"id": "b"}]}
        }}));
        let d = FluxDetail::from_object(FluxResourceKind::Kustomization, &o);
        assert_eq!(
            d.row.ready,
            Reported::Value(FluxReady::False {
                reason: Some("ReconciliationFailed".into())
            })
        );
        assert_eq!(d.row.message.as_deref(), Some("dry-run failed"));
        assert_eq!(d.row.revision, Reported::Value("main@sha1:3f9c2a1".into()));
        assert_eq!(
            d.last_attempted_revision.as_deref(),
            Some("main@sha1:8d20be4")
        );
        assert_eq!(d.inventory_count, Some(2));
        assert_eq!(d.row.interval.as_deref(), Some("10m"));
        assert_eq!(
            d.row.source_ref,
            Some(FluxSourceRef {
                kind: "GitRepository".into(),
                name: "platform".into(),
                namespace: None
            })
        );
        assert_eq!(
            d.row.target,
            Some(FluxTarget {
                label: "Path".into(),
                value: "./apps/payments".into()
            })
        );
    }

    #[test]
    fn suspend_defaults_to_false_and_no_ready_condition_is_absent_not_failing() {
        let fresh = FluxRow::from_object(
            FluxResourceKind::Kustomization,
            &kustomization(json!({"spec": {}})),
        );
        assert!(!fresh.suspended);
        assert_eq!(fresh.ready, Reported::Value(FluxReady::Absent));
        let suspended = FluxRow::from_object(
            FluxResourceKind::Kustomization,
            &kustomization(json!({"spec": {"suspend": true}})),
        );
        assert!(suspended.suspended);
    }

    #[test]
    fn an_unknown_ready_status_is_unsupported() {
        let row = FluxRow::from_object(
            FluxResourceKind::Kustomization,
            &kustomization(
                json!({"status": {"conditions": [{"type": "Ready", "status": "Maybe"}]}}),
            ),
        );
        assert_eq!(
            row.ready,
            Reported::Unsupported {
                reason: "unknown flux ready condition 'Maybe'".to_owned()
            }
        );
    }

    #[test]
    fn the_revision_comes_from_the_field_of_the_kind_and_unread_kinds_say_so() {
        let git = FluxRow::from_object(
            FluxResourceKind::GitRepository,
            &object(
                "flux-system",
                "platform",
                "1",
                json!({"spec": {"url": "https://git.example.com/platform.git"},
                "status": {"artifact": {"revision": "main@sha1:3f9c2a1"}}}),
            ),
        );
        assert_eq!(git.revision, Reported::Value("main@sha1:3f9c2a1".into()));
        assert_eq!(git.target.map(|t| t.label), Some("URL".to_owned()));
        let release = FluxRow::from_object(
            FluxResourceKind::HelmRelease,
            &object(
                "monitoring",
                "metrics-relay",
                "1",
                json!({
                "spec": {"chart": {"spec": {"chart": "metrics-relay", "sourceRef": {"kind": "HelmRepository", "name": "charts"}}}},
                "status": {"history": [{"chartVersion": "0.8.4"}, {"chartVersion": "0.8.3"}]}}),
            ),
        );
        assert_eq!(release.revision, Reported::Value("0.8.4".into()));
        assert_eq!(
            release.source_ref.map(|s| s.name),
            Some("charts".to_owned())
        );
        let policy = FluxRow::from_object(
            FluxResourceKind::ImagePolicy,
            &object("flux-system", "p", "1", json!({})),
        );
        assert_eq!(
            policy.revision,
            Reported::Unsupported {
                reason: "no revision is read for ImagePolicy".to_owned()
            }
        );
    }

    // provenance: derived from the Flux API docs, read 2026-12-07:
    // fluxcd.io/flux/components/helm/helmreleases/ (`.spec.targetNamespace` "defaults to the
    // namespace of the HelmRelease"); fluxcd.io/flux/components/kustomize/kustomizations/
    // (`.spec.targetNamespace` is optional and "either configures or overrides the Kustomize
    // namespace"; no default is given, so unset means each manifest keeps its own namespace);
    // fluxcd.io/flux/components/source/buckets/ (a Bucket has `.spec.endpoint` and
    // `.spec.bucketName`, no `.spec.url`).

    #[test]
    fn a_helmrelease_deploys_to_its_target_namespace_or_its_own() {
        let set = FluxRow::from_object(
            FluxResourceKind::HelmRelease,
            &object(
                "flux-system",
                "metrics-relay",
                "1",
                json!({"spec": {"targetNamespace": "monitoring"}}),
            ),
        );
        assert_eq!(set.destination.as_deref(), Some("monitoring"));
        let unset = FluxRow::from_object(
            FluxResourceKind::HelmRelease,
            &object("flux-system", "ingress", "1", json!({"spec": {}})),
        );
        assert_eq!(unset.destination.as_deref(), Some("flux-system"));
    }

    #[test]
    fn a_kustomization_has_a_destination_only_when_it_sets_one() {
        let set = FluxRow::from_object(
            FluxResourceKind::Kustomization,
            &kustomization(json!({"spec": {"targetNamespace": "payments"}})),
        );
        assert_eq!(set.destination.as_deref(), Some("payments"));
        let unset = FluxRow::from_object(
            FluxResourceKind::Kustomization,
            &kustomization(json!({"spec": {}})),
        );
        assert_eq!(unset.destination, None, "no fallback to flux-system");
    }

    #[test]
    fn a_source_carries_its_url_and_a_bucket_has_none() {
        let git = FluxRow::from_object(
            FluxResourceKind::GitRepository,
            &object(
                "flux-system",
                "platform",
                "1",
                json!({"spec": {"url": "https://git.example.com/platform.git"}}),
            ),
        );
        assert_eq!(
            git.url.as_deref(),
            Some("https://git.example.com/platform.git")
        );
        let oci = FluxRow::from_object(
            FluxResourceKind::OciRepository,
            &object(
                "flux-system",
                "manifests",
                "1",
                json!({"spec": {"url": "oci://registry.example.com/manifests"}}),
            ),
        );
        assert_eq!(
            oci.url.as_deref(),
            Some("oci://registry.example.com/manifests")
        );
        let bucket = FluxRow::from_object(
            FluxResourceKind::Bucket,
            &object(
                "flux-system",
                "artifacts",
                "1",
                json!({"spec": {"endpoint": "s3.example.com", "bucketName": "artifacts"}}),
            ),
        );
        assert_eq!(bucket.url, None);
        assert_eq!(bucket.destination, None);
    }
}
