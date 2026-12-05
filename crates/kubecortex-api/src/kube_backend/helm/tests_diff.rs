//! Tests for the manifest diff, the screening of values and the plan changes (rule D7).
//! Fictional data (rule E7).
//!
//! Provenance (rule A6): `derived`. A Helm manifest is `---`-separated Kubernetes objects
//! (Helm `pkg/action/install.go`, `releaseutil.SplitManifests`, read 2026-11-29); the object
//! identity is kind, namespace and name; `helm.sh/resource-policy: keep` is Helm's documented
//! keep annotation (<https://helm.sh/docs/howto/charts_tips_and_tricks/#tell-helm-not-to-uninstall-a-resource>,
//! read 2026-11-29). The screening rules (Secret key names only; sensitive env and `ConfigMap`
//! values and URL userinfo hidden; no hidden value in any rendered line) are the plan's rule D7
//! and are checked here by sentinel strings that must appear nowhere in any output.

use super::diff::{diff, rollback_changes, uninstall_changes};
use super::manifest::{ManifestError, parse};
use kubecortex_core::{
    ChangeBody, ChangeKind, ManifestLineKind, ObjectChange, ObjectKey, PlanChanges, ReleaseDiff,
};
use kubecortex_kube::k8s_openapi::serde_json;

const SENTINELS: [&str; 6] = [
    "SENTINEL-OLD-PW",
    "SENTINEL-NEW-PW",
    "SENTINEL-SAME-TOKEN",
    "SENTINEL-URL-PASS",
    "SENTINEL-SECRET-VAL",
    "SENTINEL-BLOCK",
];

fn lines_of(change: &ObjectChange) -> Vec<(ManifestLineKind, String)> {
    match &change.body {
        ChangeBody::Lines(l) => l.iter().map(|x| (x.kind, x.text.clone())).collect(),
        ChangeBody::SecretKeys { .. } | ChangeBody::None => Vec::new(),
    }
}

fn find<'a>(changes: &'a [ObjectChange], kind: &str, name: &str) -> &'a ObjectChange {
    changes
        .iter()
        .find(|c| c.kind == kind && c.name == name)
        .expect("object present")
}

fn assert_no_sentinel(text: &str) {
    for s in SENTINELS {
        assert!(!text.contains(s), "{s} leaked into: {text}");
    }
}

fn everything(changes: Vec<ObjectChange>) -> String {
    let d = ReleaseDiff {
        from: 1,
        to: 2,
        objects: changes,
    };
    let json = serde_json::to_string(&d).expect("serializes");
    format!("{d:?}\n{json}\n{:?}", d.objects)
}

const OLD: &str = "\
apiVersion: v1
kind: Secret
metadata:
  name: creds
  namespace: shop
data:
  password: U0VOVElORUwtT0xELVBX
  stable: U0VOVElORUwtU0VDUkVULVZBTA==
  gone: U0VOVElORUwtU0VDUkVULVZBTA==
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
  namespace: shop
spec:
  template:
    spec:
      containers:
        - name: app
          image: web:1
          env:
            - name: DB_PASSWORD
              value: SENTINEL-OLD-PW
            - name: API_TOKEN
              value: SENTINEL-SAME-TOKEN
            - name: LOG_LEVEL
              value: info
            - name: DB_URL
              value: postgres://app:SENTINEL-URL-PASS@db:5432/app
---
apiVersion: v1
kind: ConfigMap
metadata:
  name: cfg
  namespace: shop
data:
  api_key: SENTINEL-OLD-PW
  greeting: hello
  private.pem: |
    SENTINEL-BLOCK
    echo hi
  script: |
    echo plain-script
";

const NEW: &str = "\
apiVersion: v1
kind: Secret
metadata:
  name: creds
  namespace: shop
data:
  password: U0VOVElORUwtTkVXLVBX
  stable: U0VOVElORUwtU0VDUkVULVZBTA==
  fresh: U0VOVElORUwtU0VDUkVULVZBTA==
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
  namespace: shop
spec:
  template:
    spec:
      containers:
        - name: app
          image: web:2
          env:
            - name: DB_PASSWORD
              value: SENTINEL-NEW-PW
            - name: API_TOKEN
              value: SENTINEL-SAME-TOKEN
            - name: LOG_LEVEL
              value: debug
            - name: DB_URL
              value: postgres://app:SENTINEL-URL-PASS@db:5432/app
---
apiVersion: v1
kind: ConfigMap
metadata:
  name: cfg
  namespace: shop
data:
  api_key: SENTINEL-NEW-PW
  greeting: hello
  private.pem: |
    SENTINEL-BLOCK
    echo hi
  script: |
    echo plain-script
---
apiVersion: v1
kind: Secret
metadata:
  name: added-secret
  namespace: shop
stringData:
  token: SENTINEL-SECRET-VAL
";

#[test]
fn a_secret_shows_key_names_only() {
    let changes = diff(OLD, NEW).expect("parses");
    let secret = find(&changes, "Secret", "creds");
    assert_eq!(secret.change, ChangeKind::Changed);
    assert_eq!(
        secret.body,
        ChangeBody::SecretKeys {
            added: vec!["fresh".to_owned()],
            removed: vec!["gone".to_owned()],
            changed: vec!["password".to_owned()],
        },
        "stable is in both and equal, so it is in none of the three"
    );
}

#[test]
fn an_added_secret_shows_its_key_names_and_no_values() {
    let changes = diff(OLD, NEW).expect("parses");
    let added = find(&changes, "Secret", "added-secret");
    assert_eq!(added.change, ChangeKind::Added);
    assert_eq!(
        added.body,
        ChangeBody::SecretKeys {
            added: vec!["token".to_owned()],
            removed: vec![],
            changed: vec![],
        }
    );
}

#[test]
fn no_sentinel_reaches_debug_or_serialized_output_of_the_diff() {
    let both = everything(diff(OLD, NEW).expect("parses"));
    assert_no_sentinel(&both);
    let reversed = everything(diff(NEW, OLD).expect("parses"));
    assert_no_sentinel(&reversed);
    let same = everything(diff(NEW, NEW).expect("parses"));
    assert_no_sentinel(&same);
    let (added_only, removed_only) = (
        everything(diff("", NEW).expect("parses")),
        everything(diff(OLD, "").expect("parses")),
    );
    assert_no_sentinel(&added_only);
    assert_no_sentinel(&removed_only);
}

#[test]
fn a_changed_env_password_is_redacted_and_an_unchanged_hidden_value_says_so() {
    let changes = diff(OLD, NEW).expect("parses");
    let lines = lines_of(find(&changes, "Deployment", "web"));
    assert!(
        lines.iter().any(
            |(k, t)| *k == ManifestLineKind::Redacted && t.contains("changed, value not shown")
        ),
        "the DB_PASSWORD change is a redacted line: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|(k, t)| *k == ManifestLineKind::Same && t.contains("(value not shown)")),
        "the unchanged API_TOKEN is hidden and marked same: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|(k, t)| *k == ManifestLineKind::Added && t.contains("web:2")),
        "ordinary changes still show: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|(k, t)| *k == ManifestLineKind::Removed && t.contains("web:1")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|(_, t)| t.contains("LOG_LEVEL") || t.contains("debug")),
        "a name that is not sensitive is shown: {lines:?}"
    );
}

#[test]
fn a_configmap_key_with_a_sensitive_name_is_hidden_and_others_are_shown() {
    let changes = diff(OLD, NEW).expect("parses");
    let lines = lines_of(find(&changes, "ConfigMap", "cfg"));
    assert!(
        lines.iter().any(|(k, _)| *k == ManifestLineKind::Redacted),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|(_, t)| t.contains("greeting") && t.contains("hello"))
    );
    // The screen is a name heuristic: a block scalar under a name that is not sensitive is shown
    // as the chart wrote it; one under a sensitive name (`private.pem`) is not.
    assert!(
        lines.iter().any(|(_, t)| t.contains("echo plain-script")),
        "{lines:?}"
    );
    assert!(
        lines.iter().all(|(_, t)| !t.contains("SENTINEL-BLOCK")),
        "{lines:?}"
    );
}

#[test]
fn a_url_with_userinfo_is_hidden_wherever_it_is() {
    let changes = diff(OLD, NEW).expect("parses");
    let lines = lines_of(find(&changes, "Deployment", "web"));
    assert!(lines.iter().all(|(_, t)| !t.contains("SENTINEL-URL-PASS")));
    assert!(
        lines.iter().any(|(_, t)| t.contains("DB_URL")),
        "the name stays"
    );
}

#[test]
fn an_object_that_exists_on_one_side_only_is_masked_too() {
    let removed = diff(OLD, "").expect("parses");
    assert!(removed.iter().all(|c| c.change == ChangeKind::Removed));
    let deployment = lines_of(find(&removed, "Deployment", "web"));
    assert!(
        deployment
            .iter()
            .all(|(k, _)| *k == ManifestLineKind::Removed || *k == ManifestLineKind::Redacted)
    );
    assert_no_sentinel(&everything(removed));
}

#[test]
fn an_unchanged_object_has_no_body_and_objects_are_sorted_by_kind_namespace_name() {
    let changes = diff(NEW, NEW).expect("parses");
    assert!(
        changes
            .iter()
            .all(|c| c.change == ChangeKind::Unchanged && c.body == ChangeBody::None)
    );
    let order: Vec<_> = changes
        .iter()
        .map(|c| (c.kind.as_str(), c.name.as_str()))
        .collect();
    assert_eq!(
        order,
        vec![
            ("ConfigMap", "cfg"),
            ("Deployment", "web"),
            ("Secret", "added-secret"),
            ("Secret", "creds")
        ]
    );
}

#[test]
fn a_manifest_that_is_not_objects_is_an_error_with_a_fixed_reason() {
    for text in [
        "just: a map",
        "- a\n- list",
        "kind: Pod",
        "a: [unclosed",
        "kind: Pod\nmetadata:\n  name: ''",
    ] {
        assert_eq!(parse(text).unwrap_err(), ManifestError::Invalid, "{text}");
    }
    let dup = "kind: Pod\nmetadata:\n  name: a\n---\nkind: Pod\nmetadata:\n  name: a\n";
    assert_eq!(parse(dup).unwrap_err(), ManifestError::Duplicate);
    assert!(!ManifestError::Invalid.reason().contains("kind: Pod"));
}

#[test]
fn an_empty_manifest_and_bare_separators_are_no_objects() {
    assert!(parse("").expect("empty").is_empty());
    assert!(
        parse("---\n---\n# only a comment\n")
            .expect("empty docs")
            .is_empty()
    );
}

#[test]
fn a_deeply_nested_manifest_is_an_error_not_a_stack_overflow() {
    // provenance: derived from rule D5: the manifest is untrusted. serde_yaml enforces its own
    // recursion limit, so this is a parse failure.
    let deep = format!(
        "kind: Pod\nmetadata:\n  name: a\nx: {}{}",
        "[".repeat(5000),
        "]".repeat(5000)
    );
    let std_thread = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(move || diff(&deep, "").is_err())
        .expect("thread");
    assert!(std_thread.join().expect("no overflow"));
}

fn key(kind: &str, ns: Option<&str>, name: &str) -> ObjectKey {
    ObjectKey {
        kind: kind.to_owned(),
        namespace: ns.map(str::to_owned),
        name: name.to_owned(),
    }
}

#[test]
fn a_rollback_lists_the_objects_that_differ_and_counts_the_rest() {
    // provenance: derived from the plan: PlanChanges::Rollback compares the newest revision's
    // manifest with the target's. cfg and web changed, creds changed, added-secret is only in
    // `current`, so it would be removed: 4 differ; none are equal.
    let plan = rollback_changes(NEW, OLD).expect("parses");
    let PlanChanges::Rollback { changed, unchanged } = plan else {
        panic!("rollback");
    };
    assert_eq!(unchanged, 0);
    assert_eq!(
        changed,
        vec![
            key("ConfigMap", Some("shop"), "cfg"),
            key("Deployment", Some("shop"), "web"),
            key("Secret", Some("shop"), "added-secret"),
            key("Secret", Some("shop"), "creds"),
        ]
    );
    assert_no_sentinel(&format!("{changed:?}"));
    let same = rollback_changes(NEW, NEW).expect("parses");
    assert_eq!(
        same,
        PlanChanges::Rollback {
            changed: vec![],
            unchanged: 4
        }
    );
}

#[test]
fn an_uninstall_splits_kept_objects_from_deleted_ones() {
    // provenance: derived from the keep annotation doc (URL in the module comment): an object
    // with `helm.sh/resource-policy: keep` is not deleted. Helm compares trimmed and
    // case-insensitively (pkg/action/uninstall.go, `kept` list; pkg/releaseutil/filter.go).
    let manifest = "\
kind: PersistentVolumeClaim
metadata:
  name: data
  annotations:
    helm.sh/resource-policy: \" Keep \"
---
kind: Deployment
metadata:
  name: web
---
kind: ConfigMap
metadata:
  name: other
  annotations:
    helm.sh/resource-policy: delete
";
    let plan = uninstall_changes(manifest, 3).expect("parses");
    assert_eq!(
        plan,
        PlanChanges::Uninstall {
            objects: vec![
                key("ConfigMap", None, "other"),
                key("Deployment", None, "web")
            ],
            kept: vec![key("PersistentVolumeClaim", None, "data")],
            revisions: 3,
        }
    );
}

#[test]
fn the_plan_for_secrets_names_objects_only() {
    let plan = uninstall_changes(NEW, 1).expect("parses");
    assert_no_sentinel(&format!("{plan:?}"));
    assert_no_sentinel(&serde_json::to_string(&plan).expect("serializes"));
}
