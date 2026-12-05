//! Which Secrets a pod refers to, from its spec. Names and key names only: an env var's literal
//! `value` and every other field are never read (rule D7).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How a pod uses a Secret.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UseHow {
    /// One key as an environment variable (`env[].valueFrom.secretKeyRef`).
    EnvKey {
        /// The container.
        container: String,
        /// The variable's name.
        env: String,
        /// The Secret key it reads.
        key: String,
    },
    /// Every key as environment variables (`envFrom[].secretRef`).
    EnvFrom {
        /// The container.
        container: String,
    },
    /// A volume of the Secret (`volumes[].secret`), with where containers mount it.
    Volume {
        /// The volume's name.
        volume: String,
        /// `mountPath` of every mount of the volume, sorted.
        mounts: Vec<String>,
    },
    /// A projected volume source (`volumes[].projected.sources[].secret`).
    Projected {
        /// The volume's name.
        volume: String,
        /// `mountPath` of every mount of the volume, sorted.
        mounts: Vec<String>,
    },
    /// `imagePullSecrets[]`: the kubelet reads it to pull images.
    ImagePull,
}

/// One use of one Secret by a pod.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SecretUse {
    /// The Secret's name (same namespace as the pod).
    pub secret: String,
    /// How it is used.
    pub how: UseHow,
    /// The pod spec path the use was read from, for a trace link to show.
    pub field: String,
}

/// A pod and the Secrets it uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodSecretUses {
    /// The pod's namespace.
    pub namespace: String,
    /// The pod's name.
    pub pod: String,
    /// Its uses, sorted.
    pub uses: Vec<SecretUse>,
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// Reads the Secret uses of a pod given as JSON (`metadata` and `spec`). `None` when the pod has
/// no name or namespace. Containers, init containers and ephemeral containers are covered.
pub fn secret_uses(pod: &Value) -> Option<PodSecretUses> {
    let metadata = pod.get("metadata")?;
    let namespace = text(metadata, "namespace")?.to_owned();
    let name = text(metadata, "name")?.to_owned();
    let spec = pod.get("spec")?;
    let mut uses = Vec::new();
    for (list, containers) in [
        ("containers", items(spec, "containers")),
        ("initContainers", items(spec, "initContainers")),
        ("ephemeralContainers", items(spec, "ephemeralContainers")),
    ] {
        for container in containers {
            container_uses(list, container, &mut uses);
        }
    }
    for volume in items(spec, "volumes") {
        volume_uses(spec, volume, &mut uses);
    }
    for pull in items(spec, "imagePullSecrets") {
        if let Some(secret) = text(pull, "name") {
            uses.push(SecretUse {
                secret: secret.to_owned(),
                how: UseHow::ImagePull,
                field: format!("spec.imagePullSecrets[{secret}]"),
            });
        }
    }
    uses.sort();
    uses.dedup();
    Some(PodSecretUses {
        namespace,
        pod: name,
        uses,
    })
}

fn container_uses(list: &str, container: &Value, out: &mut Vec<SecretUse>) {
    let Some(cname) = text(container, "name") else {
        return;
    };
    for env in items(container, "env") {
        let reference = env.get("valueFrom").and_then(|v| v.get("secretKeyRef"));
        if let (Some(var), Some(secret), Some(key)) = (
            text(env, "name"),
            reference.and_then(|r| text(r, "name")),
            reference.and_then(|r| text(r, "key")),
        ) {
            out.push(SecretUse {
                secret: secret.to_owned(),
                how: UseHow::EnvKey {
                    container: cname.to_owned(),
                    env: var.to_owned(),
                    key: key.to_owned(),
                },
                field: format!("spec.{list}[{cname}].env[{var}].valueFrom.secretKeyRef"),
            });
        }
    }
    for from in items(container, "envFrom") {
        if let Some(secret) = from.get("secretRef").and_then(|r| text(r, "name")) {
            out.push(SecretUse {
                secret: secret.to_owned(),
                how: UseHow::EnvFrom {
                    container: cname.to_owned(),
                },
                field: format!("spec.{list}[{cname}].envFrom.secretRef"),
            });
        }
    }
}

fn mounts_of(spec: &Value, volume: &str) -> Vec<String> {
    let mut mounts: Vec<String> = ["containers", "initContainers", "ephemeralContainers"]
        .into_iter()
        .flat_map(|list| items(spec, list))
        .flat_map(|c| items(c, "volumeMounts"))
        .filter(|m| text(m, "name") == Some(volume))
        .filter_map(|m| text(m, "mountPath").map(str::to_owned))
        .collect();
    mounts.sort();
    mounts.dedup();
    mounts
}

fn volume_uses(spec: &Value, volume: &Value, out: &mut Vec<SecretUse>) {
    let Some(vname) = text(volume, "name") else {
        return;
    };
    if let Some(secret) = volume.get("secret").and_then(|s| text(s, "secretName")) {
        out.push(SecretUse {
            secret: secret.to_owned(),
            how: UseHow::Volume {
                volume: vname.to_owned(),
                mounts: mounts_of(spec, vname),
            },
            field: format!("spec.volumes[{vname}].secret.secretName"),
        });
    }
    let sources = volume.get("projected").map(|p| items(p, "sources"));
    for source in sources.into_iter().flatten() {
        if let Some(secret) = source.get("secret").and_then(|s| text(s, "name")) {
            out.push(SecretUse {
                secret: secret.to_owned(),
                how: UseHow::Projected {
                    volume: vname.to_owned(),
                    mounts: mounts_of(spec, vname),
                },
                field: format!("spec.volumes[{vname}].projected.sources.secret"),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SENTINEL: &str = "CANARY-pod-env-value-1f9c";

    fn pod() -> Value {
        json!({
            "metadata": {"namespace": "payments", "name": "payments-gateway-1"},
            "spec": {
                "imagePullSecrets": [{"name": "registry-pull"}],
                "initContainers": [{"name": "migrate", "envFrom": [{"secretRef": {"name": "payments-gateway-db"}}]}],
                "containers": [{
                    "name": "gateway",
                    "env": [
                        {"name": "DB_USER", "valueFrom": {"secretKeyRef": {"name": "payments-gateway-db", "key": "user"}}},
                        {"name": "LITERAL", "value": SENTINEL},
                        {"name": "FROM_CM", "valueFrom": {"configMapKeyRef": {"name": "cfg", "key": "k"}}}
                    ],
                    "volumeMounts": [{"name": "db", "mountPath": "/etc/payments/db"}, {"name": "other", "mountPath": "/o"}]
                }],
                "volumes": [
                    {"name": "db", "secret": {"secretName": "payments-gateway-db"}},
                    {"name": "bundle", "projected": {"sources": [{"secret": {"name": "payments-gateway-db"}}, {"configMap": {"name": "cfg"}}]}},
                    {"name": "other", "emptyDir": {}}
                ]
            }
        })
    }

    #[test]
    fn every_documented_way_a_pod_names_a_secret_is_found_with_its_field() {
        // derived: Kubernetes API reference, core/v1 PodSpec and Container (kubernetes.io/docs/
        // reference/kubernetes-api/workload-resources/pod-v1/, read 2026-11-30): env[].valueFrom.
        // secretKeyRef {name, key}; envFrom[].secretRef.name; volumes[].secret.secretName;
        // volumes[].projected.sources[].secret.name; imagePullSecrets[].name; initContainers use
        // the same container schema. The pod above uses payments-gateway-db five ways and
        // registry-pull once; the configMap references and the literal env value are not uses.
        let got = secret_uses(&pod()).unwrap();
        assert_eq!(
            (got.namespace.as_str(), got.pod.as_str()),
            ("payments", "payments-gateway-1")
        );
        let fields: Vec<&str> = got.uses.iter().map(|u| u.field.as_str()).collect();
        assert_eq!(got.uses.len(), 5, "{fields:?}");
        assert!(fields.contains(&"spec.containers[gateway].env[DB_USER].valueFrom.secretKeyRef"));
        assert!(fields.contains(&"spec.initContainers[migrate].envFrom.secretRef"));
        assert!(fields.contains(&"spec.volumes[db].secret.secretName"));
        assert!(fields.contains(&"spec.volumes[bundle].projected.sources.secret"));
        assert!(fields.contains(&"spec.imagePullSecrets[registry-pull]"));
        let volume = got.uses.iter().find_map(|u| match &u.how {
            UseHow::Volume { mounts, .. } => Some(mounts.clone()),
            UseHow::EnvKey { .. }
            | UseHow::EnvFrom { .. }
            | UseHow::Projected { .. }
            | UseHow::ImagePull => None,
        });
        assert_eq!(volume, Some(vec!["/etc/payments/db".to_owned()]));
    }

    #[test]
    fn a_literal_env_value_never_reaches_the_result() {
        // derived: rule D7. The plain `value` of an env var can be anything; the extractor reads
        // only names and keys, so the sentinel must not appear in the Debug or JSON form.
        let got = secret_uses(&pod()).unwrap();
        assert!(!format!("{got:?}").contains(SENTINEL));
        assert!(!serde_json::to_string(&got).unwrap().contains(SENTINEL));
    }

    #[test]
    fn a_pod_without_identity_is_none() {
        // derived: a pod needs metadata.name and metadata.namespace to be addressed.
        assert_eq!(secret_uses(&json!({"spec": {}})), None);
        assert_eq!(
            secret_uses(&json!({"metadata": {"name": "p"}, "spec": {}})),
            None
        );
    }
}
