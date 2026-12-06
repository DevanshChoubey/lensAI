//! Fictional External Secrets data for the demo contexts (rule E7). `staging-eu` has stores,
//! four `ExternalSecrets` (fresh, stale, failing, `dataFrom`) and the Secrets and pod they feed;
//! `kind-dev` has no External Secrets; `prod-payments` serves only `v1beta1`. The values are
//! invented from the external-secrets.io API pages read 2026-11-30, not observed behaviour.

use super::delivery::scripted_objects;
use super::esync::EsyncScenario;
use super::{Scenario, Step};
use kubecortex_core::esync::{OwnerRef, PodSecretUses, SecretMeta, SecretUse, UseHow};
use kubecortex_core::{CustomObject, ResultScope};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn object(ns: Option<&str>, name: &str, rv: &str, fields: &Value) -> CustomObject {
    CustomObject {
        namespace: ns.map(str::to_owned),
        name: name.to_owned(),
        resource_version: rv.to_owned(),
        created: Some(super::fixture_epoch()),
        labels: BTreeMap::new(),
        annotations: BTreeMap::new(),
        fields: fields.as_object().map_or_else(BTreeMap::new, |m| {
            m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        }),
        lifecycle: kubecortex_core::ObjectLifecycle::default(),
    }
}

fn ready(status: &str, reason: &str) -> Value {
    json!([{"type": "Ready", "status": status, "reason": reason}])
}

fn external_secret(name: &str, rv: &str, spec: &Value, refreshed: &str, ok: bool) -> CustomObject {
    let (status, reason) = if ok {
        ("True", "SecretSynced")
    } else {
        ("False", "SecretSyncedError")
    };
    object(
        Some("shop"),
        name,
        rv,
        &json!({"spec": spec, "status": {"refreshTime": refreshed, "conditions": ready(status, reason)}}),
    )
}

/// `fixture_epoch()` is 2027-01-15T08:00:00Z: ten minutes before, and three hours before.
const FRESH: &str = "2027-01-15T07:50:00Z";
const OLD: &str = "2027-01-15T05:00:00Z";

fn staging_objects() -> BTreeMap<(String, String), Vec<Step<CustomObject>>> {
    let vault = object(
        None,
        "vault-eu",
        "6001",
        &json!({"spec": {"provider": {"vault": {"server": "https://vault.example.com"}}},
               "status": {"conditions": ready("True", "Valid")}}),
    );
    let aws = object(
        Some("shop"),
        "aws-sm",
        "6002",
        &json!({"spec": {"provider": {"aws": {"service": "SecretsManager", "region": "eu-west-1"}}},
               "status": {"conditions": ready("False", "InvalidProviderConfig")}}),
    );
    let db = external_secret(
        "db-creds",
        "6101",
        &json!({"refreshInterval": "1h",
               "secretStoreRef": {"name": "vault-eu", "kind": "ClusterSecretStore"},
               "target": {"name": "db-credentials"},
               "data": [{"secretKey": "username", "remoteRef": {"key": "shop/db"}},
                        {"secretKey": "password", "remoteRef": {"key": "shop/db"}}]}),
        FRESH,
        true,
    );
    let stale = external_secret(
        "stale-token",
        "6102",
        &json!({"refreshInterval": "15m",
               "secretStoreRef": {"name": "vault-eu", "kind": "ClusterSecretStore"},
               "data": [{"secretKey": "token", "remoteRef": {"key": "shop/token"}}]}),
        OLD,
        true,
    );
    let failing = external_secret(
        "api-keys",
        "6103",
        &json!({"refreshInterval": "1h",
               "secretStoreRef": {"name": "aws-sm", "kind": "SecretStore"},
               "dataFrom": [{"extract": {"key": "shop/api"}}]}),
        OLD,
        false,
    );
    let mut map = BTreeMap::new();
    let live = |rows| vec![Step::Rows(rows, ResultScope::Complete)];
    map.insert(scripted_objects("secretstores"), live(vec![aws]));
    map.insert(scripted_objects("clustersecretstores"), live(vec![vault]));
    map.insert(
        scripted_objects("externalsecrets"),
        live(vec![db, stale, failing]),
    );
    map
}

fn staging_esync() -> EsyncScenario {
    let owner = |n: &str| OwnerRef {
        api_version: "external-secrets.io/v1".to_owned(),
        kind: "ExternalSecret".to_owned(),
        name: n.to_owned(),
    };
    let meta = |name: &str, owners| SecretMeta {
        namespace: "shop".to_owned(),
        name: name.to_owned(),
        owners,
    };
    EsyncScenario {
        secrets: vec![
            meta("db-credentials", vec![owner("db-creds")]),
            meta("stale-token", vec![owner("stale-token")]),
            meta("hand-made", Vec::new()),
        ],
        pods: vec![PodSecretUses {
            namespace: "shop".to_owned(),
            pod: "checkout-api-5d8f-2".to_owned(),
            uses: vec![SecretUse {
                secret: "db-credentials".to_owned(),
                how: UseHow::EnvKey {
                    container: "api".to_owned(),
                    env: "DB_PASSWORD".to_owned(),
                    key: "password".to_owned(),
                },
                field: "spec.containers[0].env[0].valueFrom.secretKeyRef".to_owned(),
            }],
        }],
        ..EsyncScenario::default()
    }
}

/// Adds the External Secrets states to a demo context's scenario (its presence is in
/// `delivery::demo_for`).
pub(super) fn add_to(context: &str, scenario: &mut Scenario) {
    // `prod-payments` serves v1beta1 only (presence in `delivery::demo_for`): no objects.
    if context == "staging-eu" {
        scenario.delivery.objects.extend(staging_objects());
        scenario.esync = staging_esync();
    }
}
