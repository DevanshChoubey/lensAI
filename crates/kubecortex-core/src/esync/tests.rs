//! Engine tests. Expected values are derived from the external-secrets.io ExternalSecret and
//! SecretStore API pages (read 2026-11-30) and wave-11.md, with the reasoning in each test.
//! pending: nothing here was observed against a real controller (decision P3).

use super::*;
use crate::CustomObject;
use serde_json::{Value, json};
use std::time::{Duration, UNIX_EPOCH};

// 2026-11-30T12:00:00Z (hand derivation in time.rs: 2026-11-30T00:00:00Z is 1_795_996_800).
const NOW: u64 = 1_795_996_800 + 12 * 3600;

fn now() -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(NOW)
}

fn obj(ns: Option<&str>, name: &str, rv: &str, fields: Value) -> CustomObject {
    CustomObject {
        namespace: ns.map(str::to_owned),
        name: name.to_owned(),
        resource_version: rv.to_owned(),
        created: None,
        labels: std::collections::BTreeMap::default(),
        annotations: std::collections::BTreeMap::default(),
        fields: match fields {
            Value::Object(map) => map.into_iter().collect(),
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_) => panic!("fields must be an object"),
        },
        lifecycle: crate::operators::ObjectLifecycle::default(),
    }
}

fn ready(status: &str, reason: &str) -> Value {
    json!({"conditions": [{"type": "Ready", "status": status, "reason": reason, "message": "m"}]})
}

fn store(ns: &str, name: &str, ok: bool) -> CustomObject {
    obj(
        Some(ns),
        name,
        "10",
        json!({"spec": {"provider": {"vault": {"server": "https://vault.example.com"}}},
               "status": ready(if ok { "True" } else { "False" }, "Valid")}),
    )
}

/// An ExternalSecret whose last refresh was `ago` seconds before NOW.
fn es(ns: &str, name: &str, ago: u64, ok: bool, extra_spec: Value) -> CustomObject {
    let t = NOW - ago - 1_795_996_800;
    let mut spec = json!({
        "refreshInterval": "1h",
        "secretStoreRef": {"kind": "SecretStore", "name": "vault-payments"},
        "data": [{"secretKey": "user", "remoteRef": {"key": "kv/p"}}, {"secretKey": "host", "remoteRef": {"key": "kv/p"}}],
    });
    if let (Some(base), Value::Object(extra)) = (spec.as_object_mut(), extra_spec) {
        base.extend(extra);
    }
    obj(
        Some(ns),
        name,
        "20",
        json!({"spec": spec, "status": {
            "refreshTime": format!("2026-11-30T{:02}:{:02}:{:02}Z", t / 3600, t % 3600 / 60, t % 60),
            "conditions": [{"type": "Ready", "status": if ok {"True"} else {"False"}, "reason": "R", "message": "m"}]}}),
    )
}

fn inputs(stores: Vec<CustomObject>, ess: Vec<CustomObject>) -> EsyncInputs {
    EsyncInputs::new(
        EsoVersion::V1,
        vec!["v1".into(), "v1beta1".into()],
        Listed::Items(stores),
        Listed::Items(vec![]),
        Listed::Items(ess),
        Listed::Items(vec![]),
        Listed::Items(vec![]),
        Listed::Items(vec![]),
    )
}

fn view(i: EsyncInputs) -> EsyncView {
    match EsyncState::build(EsyncRead::Inputs(Box::new(i)), now()) {
        EsyncState::Installed(v) => *v,
        other @ (EsyncState::NotInstalled { .. }
        | EsyncState::NotReadable { .. }
        | EsyncState::UnsupportedVersion { .. }) => panic!("{other:?}"),
    }
}

#[test]
fn keys_come_from_data_secret_key_sorted_and_dataform_or_template_make_them_unsupported() {
    // derived: ExternalSecret page: data[].secretKey names the key in the target Secret;
    // dataFrom "get[s] all values from the external API", so its key names are not in the spec;
    // target.template builds the Secret's content. wave-11.md: "keys Unsupported for dataFrom".
    let spec = |v: Value| Some(v);
    assert_eq!(
        KeyNames::from_spec(
            spec(json!({"data": [{"secretKey": "b"}, {"secretKey": "a"}, {"secretKey": "a"}]}))
                .as_ref()
        ),
        KeyNames::Known(vec!["a".into(), "b".into()])
    );
    for unknowable in [
        json!({"dataFrom": [{"extract": {"key": "kv/q"}}], "data": [{"secretKey": "a"}]}),
        json!({"target": {"template": {"data": {"x": "y"}}}, "data": [{"secretKey": "a"}]}),
        json!({"data": [{"remoteRef": {"key": "k"}}]}),
    ] {
        assert!(
            matches!(
                KeyNames::from_spec(Some(&unknowable)),
                KeyNames::Unsupported { .. }
            ),
            "{unknowable}"
        );
    }
    assert_eq!(KeyNames::from_spec(None), KeyNames::Known(vec![]));
}

#[test]
fn the_target_name_defaults_to_the_external_secrets_name() {
    // derived: ExternalSecret page: target.name "Defaults to .metadata.name of the ExternalSecret".
    let mut with = es(
        "payments",
        "db",
        60,
        true,
        json!({"target": {"name": "db-secret"}}),
    );
    let row = EsRow::from_object(&with, now()).unwrap();
    assert_eq!(
        (row.target.name.as_str(), row.target.source),
        ("db-secret", TargetSource::SpecTargetName)
    );
    with.fields.insert("spec".into(), json!({}));
    let row = EsRow::from_object(&with, now()).unwrap();
    assert_eq!(
        (row.target.name.as_str(), row.target.source),
        ("db", TargetSource::MetadataName)
    );
}

#[test]
fn a_store_ref_with_a_kind_the_app_does_not_know_or_none_is_unsupported() {
    // derived: rule A3/A1. The pages read give kinds SecretStore and ClusterSecretStore; the
    // default when `kind` is omitted was not stated there, so it is not assumed (pending).
    let row = |r: Value| {
        EsRow::from_object(&es("n", "e", 1, true, json!({"secretStoreRef": r})), now())
            .unwrap()
            .store
    };
    assert_eq!(
        row(json!({"kind": "ClusterSecretStore", "name": "shared"})),
        StoreRef::Store {
            kind: EsoKind::ClusterSecretStore,
            name: "shared".into()
        }
    );
    assert!(matches!(
        row(json!({"kind": "Mystery", "name": "x"})),
        StoreRef::Unsupported { .. }
    ));
    assert!(matches!(
        row(json!({"name": "x"})),
        StoreRef::Unsupported { .. }
    ));
    assert!(matches!(
        row(json!({"kind": "SecretStore"})),
        StoreRef::Unsupported { .. }
    ));
}

#[test]
fn the_attention_list_is_not_ready_first_then_stale_each_object_once() {
    // derived: wave-11.md "attention list (not Ready, or older than its refresh interval)".
    // Interval is 1h: `old` refreshed 3h12m ago is stale (Ready True); `broken` is Ready False
    // (and also old: listed once, as failing); `fine` 12 min ago is not listed. The store
    // vault-payments is Ready False, named by all three ExternalSecrets (3 users). The mock lists
    // fraud-score-like failing ExternalSecrets too; this engine lists every not-Ready one.
    let v = view(inputs(
        vec![
            store("payments", "vault-payments", false),
            store("payments", "vault-ok", true),
        ],
        vec![
            es("payments", "old", 11_520, true, json!({})),
            es("payments", "broken", 7_440, false, json!({})),
            es("payments", "fine", 720, true, json!({})),
        ],
    ));
    let got: Vec<_> = v
        .attention
        .iter()
        .map(|a| (a.kind, a.name.as_str(), a.severity))
        .collect();
    assert_eq!(
        got,
        vec![
            (EsoKind::SecretStore, "vault-payments", Severity::Failing),
            (EsoKind::ExternalSecret, "broken", Severity::Failing),
            (EsoKind::ExternalSecret, "old", Severity::Stale),
        ]
    );
    assert!(
        matches!(&v.attention[0].why, Why::NotReady { users: 3, .. }),
        "{:?}",
        v.attention[0].why
    );
    assert_eq!(
        v.attention[2].why,
        Why::Stale {
            age: Duration::from_mins(192),
            interval: Duration::from_secs(3600)
        }
    );
}

#[test]
fn a_ready_unknown_is_unverified_attention_and_an_unknown_refresh_is_not_a_claim() {
    // derived: rule A1: Ready not True is never "Synced", so Unknown and absent conditions get
    // attention as Unverified; a Ready object whose refresh time is missing is neither stale
    // nor fresh, so it is not listed (the row says Unknown).
    let mut unknown = es("n", "u", 10, true, json!({}));
    unknown
        .fields
        .insert("status".into(), ready("Unknown", "Pending"));
    let mut no_time = es("n", "t", 10, true, json!({}));
    no_time
        .fields
        .insert("status".into(), ready("True", "SecretSynced"));
    let v = view(inputs(vec![], vec![unknown, no_time]));
    assert_eq!(v.attention.len(), 1);
    assert_eq!(
        (v.attention[0].name.as_str(), v.attention[0].severity),
        ("u", Severity::Unverified)
    );
}

#[test]
fn the_trace_names_the_field_of_every_link_and_finds_the_pods_that_use_the_secret() {
    // derived: store <- spec.secretStoreRef; secret <- spec.target.name; pods <- their specs;
    // the Secret's ownerReferences (creationPolicy Owner) name the ExternalSecret under
    // apiVersion external-secrets.io/v1 (ExternalSecret page). Keys: from spec.data.
    let pods = Listed::Items(vec![
        PodSecretUses {
            namespace: "payments".into(),
            pod: "gw-1".into(),
            uses: vec![
                SecretUse {
                    secret: "db".into(),
                    how: UseHow::EnvFrom {
                        container: "c".into(),
                    },
                    field: "spec.containers[c].envFrom.secretRef".into(),
                },
                SecretUse {
                    secret: "other".into(),
                    how: UseHow::ImagePull,
                    field: "x".into(),
                },
            ],
        },
        PodSecretUses {
            namespace: "elsewhere".into(),
            pod: "gw-9".into(),
            uses: vec![SecretUse {
                secret: "db".into(),
                how: UseHow::ImagePull,
                field: "y".into(),
            }],
        },
    ]);
    let secrets = Listed::Items(vec![SecretMeta {
        namespace: "payments".into(),
        name: "db".into(),
        owners: vec![OwnerRef {
            api_version: "external-secrets.io/v1".into(),
            kind: "ExternalSecret".into(),
            name: "db".into(),
        }],
    }]);
    let mut i = inputs(
        vec![store("payments", "vault-payments", false)],
        vec![es("payments", "db", 60, true, json!({}))],
    );
    i.pods = pods;
    i.secrets = secrets;
    let t = view(i).trace("payments", "db").unwrap();
    match &t.store {
        Link::Established { node, source } => {
            assert_eq!(node.name, "vault-payments");
            assert!(source.contains("spec.secretStoreRef"));
        }
        other @ Link::NotEstablished { .. } => panic!("{other:?}"),
    }
    let Link::Established {
        node: secret,
        source,
    } = &t.secret
    else {
        panic!("{:?}", t.secret)
    };
    assert_eq!(source, "metadata.name (spec.target.name is not set)");
    assert_eq!(
        secret.keys,
        KeyNames::Known(vec!["host".into(), "user".into()])
    );
    assert_eq!(
        (secret.exists.clone(), secret.ownership.clone()),
        (SecretExists::Yes, Ownership::ThisExternalSecret)
    );
    let Link::Established { node: pods, source } = &t.pods else {
        panic!("{:?}", t.pods)
    };
    assert!(source.starts_with("pod spec:"));
    assert_eq!(pods.len(), 1, "only the payments pod, only the uses of db");
    assert_eq!((pods[0].pod.as_str(), pods[0].uses.len()), ("gw-1", 1));
    assert_eq!(t.other_users, OTHER_USERS_PENDING);
}

#[test]
fn a_missing_store_and_unreadable_pods_are_not_established_with_a_reason() {
    // derived: rule A1 and the mock's "Not established" rule: a link that cannot be established
    // is shown with its reason, never matched by name guess.
    let mut i = inputs(vec![], vec![es("payments", "db", 60, true, json!({}))]);
    i.pods = Listed::Unavailable {
        reason: "forbidden".into(),
    };
    i.secrets = Listed::Unavailable {
        reason: "forbidden".into(),
    };
    let t = view(i).trace("payments", "db").unwrap();
    assert!(
        matches!(&t.store, Link::NotEstablished { reason } if reason.contains("vault-payments"))
    );
    assert!(matches!(&t.pods, Link::NotEstablished { reason } if reason.contains("forbidden")));
    let Link::Established { node, .. } = &t.secret else {
        panic!()
    };
    assert!(matches!(node.exists, SecretExists::Unknown { .. }));
    assert_eq!(node.ownership, Ownership::Unknown);
    assert!(
        view(inputs(vec![], vec![]))
            .trace("payments", "nope")
            .is_none()
    );
}

#[test]
fn synced_by_prefers_the_owner_reference_and_falls_back_to_the_target_name() {
    // derived: ExternalSecret page: creationPolicy Owner sets ownerReferences, Orphan does not;
    // target.name defaults to the ExternalSecret's name. A Secret with an owner reference to
    // ExternalSecret `db` of group external-secrets.io is Owner; one only named by
    // spec.target.name is Targeted; a stranger is NotSynced; another group's kind is not ours.
    let mut i = inputs(
        vec![],
        vec![
            es("payments", "db", 60, true, json!({})),
            es(
                "payments",
                "cfg",
                60,
                true,
                json!({"target": {"name": "cfg-out"}}),
            ),
        ],
    );
    i.secrets = Listed::Items(vec![
        SecretMeta {
            namespace: "payments".into(),
            name: "db".into(),
            owners: vec![OwnerRef {
                api_version: "external-secrets.io/v1beta1".into(),
                kind: "ExternalSecret".into(),
                name: "db".into(),
            }],
        },
        SecretMeta {
            namespace: "payments".into(),
            name: "fake".into(),
            owners: vec![OwnerRef {
                api_version: "example.com/v1".into(),
                kind: "ExternalSecret".into(),
                name: "db".into(),
            }],
        },
    ]);
    let v = view(i);
    assert_eq!(
        v.synced_by("payments", "db"),
        SyncedBy::Owner {
            external_secret: "db".into()
        }
    );
    assert_eq!(
        v.synced_by("payments", "cfg-out"),
        SyncedBy::Targeted {
            external_secret: "cfg".into()
        }
    );
    assert_eq!(v.synced_by("payments", "fake"), SyncedBy::NotSynced);
    assert_eq!(v.synced_by("other", "db"), SyncedBy::NotSynced);
}

#[test]
fn force_sync_is_one_annotation_bound_to_the_shown_version_and_warns_about_a_bad_store() {
    // derived: FAQ / ExternalSecret page: `kubectl annotate es my-es force-sync=$(date +%s)
    // --overwrite`; the patch is that annotation only. wave-11.md: gated, controller-dependent.
    // The store is Ready False, so the confirmation warns (engine text, rule C5).
    let v = view(inputs(
        vec![store("payments", "vault-payments", false)],
        vec![es("payments", "db", 60, true, json!({}))],
    ));
    let f = v.force_sync("payments", "db", 1_795_996_800).unwrap();
    assert_eq!(
        f.patch,
        json!({"metadata": {"annotations": {"force-sync": "1795996800"}}})
    );
    assert_eq!(
        (f.resource_version.as_str(), f.version),
        ("20", EsoVersion::V1)
    );
    assert!(
        f.effect.contains("force-sync")
            && f.effect.contains("SecretStore vault-payments")
            && f.effect.contains("1h"),
        "{}",
        f.effect
    );
    assert_eq!(f.warnings.len(), 1);
    assert!(f.warnings[0].contains("not Ready"));
    assert_eq!(
        v.force_sync("payments", "nope", 1),
        Err(ForceSyncRefused::NotFound)
    );
}

#[test]
fn presence_that_is_not_installed_is_a_state_of_its_own() {
    // derived: wave-10.md "Done when" presence states carried over unchanged.
    let s = EsyncState::build(
        EsyncRead::Presence(crate::OperatorPresence::NotInstalled {
            crd: "externalsecrets.external-secrets.io".into(),
        }),
        now(),
    );
    assert_eq!(
        s,
        EsyncState::NotInstalled {
            crd: "externalsecrets.external-secrets.io".into()
        }
    );
}

#[test]
fn no_secret_value_or_provider_setting_survives_the_inputs() {
    // derived: rule D7 / decision D7. Sentinels are planted in `data`, `stringData` and
    // `binaryData` of the objects, in a provider literal, a template and a remoteRef property
    // value-like field; none may appear in the Debug or JSON form of the inputs, the state or
    // the trace.
    const S: [&str; 5] = [
        "CANARY-data-1a",
        "CANARY-string-2b",
        "CANARY-provider-3c",
        "CANARY-template-4d",
        "CANARY-binary-5e",
    ];
    let mut s = store("payments", "vault-payments", true);
    s.fields.insert("data".into(), json!({"k": S[0]}));
    s.fields.insert(
        "spec".into(),
        json!({"provider": {"fake": {"data": [{"key": "x", "value": S[2]}]}}}),
    );
    let mut e = es(
        "payments",
        "db",
        60,
        true,
        json!({"target": {"template": {"data": {"k": S[3]}}}}),
    );
    e.fields.insert("stringData".into(), json!({"k": S[1]}));
    e.fields.insert("binaryData".into(), json!({"k": S[4]}));
    if let Some(Value::Object(spec)) = e.fields.get_mut("spec") {
        spec.insert(
            "data".into(),
            json!([{"secretKey": "user", "remoteRef": {"key": "kv/p", "property": S[0]}}]),
        );
    }
    let i = inputs(vec![s], vec![e]);
    let state = EsyncState::build(EsyncRead::Inputs(Box::new(i.clone())), now());
    let trace = match &state {
        EsyncState::Installed(v) => v.trace("payments", "db"),
        other @ (EsyncState::NotInstalled { .. }
        | EsyncState::NotReadable { .. }
        | EsyncState::UnsupportedVersion { .. }) => panic!("{other:?}"),
    };
    let texts = [
        format!("{i:?}"),
        serde_json::to_string(&i).unwrap(),
        format!("{state:?}"),
        serde_json::to_string(&state).unwrap(),
        format!("{trace:?}"),
    ];
    for text in texts {
        for needle in S {
            assert!(!text.contains(needle), "{needle} leaked");
        }
    }
    // The key name survives; the template makes the key list Unsupported.
    assert!(format!("{trace:?}").contains("Unsupported"));
}

fn form() -> ExternalSecretForm {
    ExternalSecretForm {
        version: EsoVersion::V1,
        namespace: "checkout".into(),
        name: "orders-db".into(),
        store_kind: EsoKind::SecretStore,
        store_name: "vault-checkout".into(),
        refresh_interval: "1h".into(),
        target_name: Some("orders-db".into()),
        creation_policy: PolicyChoice::Owner,
        data: vec![
            DataEntry {
                secret_key: "username".into(),
                remote_key: "kv/checkout/orders-db".into(),
                property: Some("username".into()),
            },
            DataEntry {
                secret_key: "password".into(),
                remote_key: "kv/checkout/orders-db".into(),
                property: Some("password".into()),
            },
        ],
    }
}

#[test]
fn the_template_yaml_is_the_documented_shape() {
    // derived: the mock's esync-new template (design/mock/index.html SCREENS["esync-new"]) and
    // the ExternalSecret page example: apiVersion external-secrets.io/<v>, kind ExternalSecret,
    // spec.refreshInterval, secretStoreRef {kind,name}, target {name,creationPolicy}, data
    // [{secretKey, remoteRef {key, property}}]. Written out by hand:
    let want = "apiVersion: external-secrets.io/v1\nkind: ExternalSecret\nmetadata:\n  name: orders-db\n  namespace: checkout\nspec:\n  refreshInterval: 1h\n  secretStoreRef:\n    kind: SecretStore\n    name: vault-checkout\n  target:\n    name: orders-db\n    creationPolicy: Owner\n  data:\n    - secretKey: username\n      remoteRef:\n        key: kv/checkout/orders-db\n        property: username\n    - secretKey: password\n      remoteRef:\n        key: kv/checkout/orders-db\n        property: password\n";
    assert_eq!(form().to_yaml().unwrap(), want);
    let mut beta = form();
    beta.version = EsoVersion::V1beta1;
    assert!(
        beta.to_yaml()
            .unwrap()
            .starts_with("apiVersion: external-secrets.io/v1beta1\n")
    );
    assert_eq!(
        form().to_value().unwrap()["spec"]["data"][0]["remoteRef"]["property"],
        "username"
    );
}

#[test]
fn the_form_refuses_bad_input_and_names_each_problem() {
    // derived: DNS-1123 names (Kubernetes names docs), Secret keys [-._a-zA-Z0-9]+, a positive
    // Go duration for a periodic refresh.
    let mut f = form();
    f.name = "Orders_DB".into();
    f.namespace = "a.b".into();
    f.store_name = String::new();
    f.refresh_interval = "0s".into();
    f.data = vec![
        DataEntry {
            secret_key: "a b".into(),
            remote_key: "k".into(),
            property: None,
        },
        DataEntry {
            secret_key: "ok".into(),
            remote_key: " ".into(),
            property: None,
        },
        DataEntry {
            secret_key: "ok".into(),
            remote_key: "k".into(),
            property: None,
        },
    ];
    assert_eq!(
        f.problems(),
        vec![
            FormProblem::Name,
            FormProblem::Namespace,
            FormProblem::StoreName,
            FormProblem::RefreshInterval,
            FormProblem::SecretKey("a b".into()),
            FormProblem::RemoteKey("ok".into()),
            FormProblem::DuplicateSecretKey("ok".into()),
        ]
    );
    assert!(f.to_yaml().is_err());
    f.data.clear();
    assert!(f.problems().contains(&FormProblem::NoData));
}

#[test]
fn ambiguous_yaml_scalars_are_quoted() {
    // derived: YAML 1.1 reads `yes`, `on`, `1.0` and `~` as non-strings; a JSON string is valid
    // YAML, so those are written double-quoted.
    let mut f = form();
    f.data = vec![DataEntry {
        secret_key: "k".into(),
        remote_key: "yes".into(),
        property: Some("1.0".into()),
    }];
    let yaml = f.to_yaml().unwrap();
    assert!(
        yaml.contains("key: \"yes\"") && yaml.contains("property: \"1.0\""),
        "{yaml}"
    );
}
