//! Create from template: a typed form that produces the ExternalSecret manifest. Nothing here
//! sends anything; the manifest goes through the same dry run and confirmation as any write.

use super::kinds::{EsoKind, EsoVersion};
use super::time::parse_go_duration;
use crate::ContextId;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// What the form is wrong about. Each names the field (rule A1: the form never repairs input).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FormProblem {
    /// `metadata.name` is not a DNS-1123 subdomain.
    Name,
    /// `metadata.namespace` is not a DNS-1123 label.
    Namespace,
    /// The store reference's name is not a DNS-1123 subdomain.
    StoreName,
    /// The store kind is not a store kind.
    StoreKind,
    /// `spec.target.name` is not a DNS-1123 subdomain.
    TargetName,
    /// `spec.refreshInterval` is not a positive Go duration.
    RefreshInterval,
    /// There is no `data` entry.
    NoData,
    /// A `secretKey` is empty or has characters a Secret key cannot have.
    SecretKey(String),
    /// Two entries use the same `secretKey`.
    DuplicateSecretKey(String),
    /// A `remoteRef.key` is empty.
    RemoteKey(String),
}

/// `spec.target.creationPolicy` choices the form offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyChoice {
    /// The controller owns the Secret (the default).
    Owner,
    /// The controller merges into an existing Secret.
    Merge,
    /// The Secret is created without an owner reference.
    Orphan,
}

impl PolicyChoice {
    fn name(self) -> &'static str {
        match self {
            Self::Owner => "Owner",
            Self::Merge => "Merge",
            Self::Orphan => "Orphan",
        }
    }
}

/// One `spec.data` entry: a key of the Secret and where its value comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataEntry {
    /// The key in the Secret.
    pub secret_key: String,
    /// `remoteRef.key`: the path in the provider.
    pub remote_key: String,
    /// `remoteRef.property`, when only one field of the remote secret is wanted.
    pub property: Option<String>,
}

/// Where a create is aimed: the one object the form describes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CreateTarget {
    /// The context.
    pub context: ContextId,
    /// The version the object is written at.
    pub version: EsoVersion,
    /// The namespace.
    pub namespace: String,
    /// The ExternalSecret's name.
    pub name: String,
}

impl ExternalSecretForm {
    /// The target of a create of this form in `context`.
    pub fn target(&self, context: ContextId) -> CreateTarget {
        CreateTarget {
            context,
            version: self.version,
            namespace: self.namespace.clone(),
            name: self.name.clone(),
        }
    }
}

/// The ExternalSecret form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalSecretForm {
    /// The version to write (the one the cluster serves, from the view).
    pub version: EsoVersion,
    /// The namespace.
    pub namespace: String,
    /// The ExternalSecret's name.
    pub name: String,
    /// `SecretStore` or `ClusterSecretStore`.
    pub store_kind: EsoKind,
    /// The store's name.
    pub store_name: String,
    /// `spec.refreshInterval`, for example `1h`.
    pub refresh_interval: String,
    /// `spec.target.name`; `None` leaves it to the controller's default (the ExternalSecret's name).
    pub target_name: Option<String>,
    /// `spec.target.creationPolicy`.
    pub creation_policy: PolicyChoice,
    /// `spec.data`.
    pub data: Vec<DataEntry>,
}

fn dns_chars(text: &str, dots: bool) -> bool {
    let ok =
        |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || (dots && c == '.');
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    text.len() <= if dots { 253 } else { 63 }
        && text.chars().all(ok)
        && edge(text.chars().next())
        && edge(text.chars().last())
}

fn secret_key_ok(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 253
        && key != "."
        && key != ".."
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl ExternalSecretForm {
    /// Every problem with the form, in field order; empty when the form is complete.
    /// Derived: Kubernetes object names are DNS-1123 subdomains, namespaces DNS-1123 labels, and
    /// Secret keys `[-._a-zA-Z0-9]+` (kubernetes.io/docs/concepts/overview/working-with-objects/
    /// names/ and the Secret API reference, read 2026-11-30).
    pub fn problems(&self) -> Vec<FormProblem> {
        let mut out = Vec::new();
        let mut check = |ok: bool, problem: FormProblem| {
            if !ok {
                out.push(problem);
            }
        };
        check(dns_chars(&self.name, true), FormProblem::Name);
        check(dns_chars(&self.namespace, false), FormProblem::Namespace);
        check(dns_chars(&self.store_name, true), FormProblem::StoreName);
        check(
            matches!(
                self.store_kind,
                EsoKind::SecretStore | EsoKind::ClusterSecretStore
            ),
            FormProblem::StoreKind,
        );
        check(
            self.target_name
                .as_deref()
                .is_none_or(|t| dns_chars(t, true)),
            FormProblem::TargetName,
        );
        check(
            parse_go_duration(&self.refresh_interval).is_some_and(|d| !d.is_zero()),
            FormProblem::RefreshInterval,
        );
        check(!self.data.is_empty(), FormProblem::NoData);
        let mut seen = BTreeSet::new();
        for entry in &self.data {
            check(
                secret_key_ok(&entry.secret_key),
                FormProblem::SecretKey(entry.secret_key.clone()),
            );
            check(
                seen.insert(entry.secret_key.clone()) || !secret_key_ok(&entry.secret_key),
                FormProblem::DuplicateSecretKey(entry.secret_key.clone()),
            );
            check(
                !entry.remote_key.trim().is_empty(),
                FormProblem::RemoteKey(entry.secret_key.clone()),
            );
        }
        out
    }

    /// The manifest as JSON, or the problems. The field names are from the ExternalSecret API
    /// page (external-secrets.io/latest/api/externalsecret, read 2026-11-30): `spec.refreshInterval`,
    /// `spec.secretStoreRef.{kind,name}`, `spec.target.{name,creationPolicy}`,
    /// `spec.data[].{secretKey,remoteRef.{key,property}}`.
    ///
    /// # Errors
    /// Every [`FormProblem`] of the form.
    pub fn to_value(&self) -> Result<Value, Vec<FormProblem>> {
        let problems = self.problems();
        if !problems.is_empty() {
            return Err(problems);
        }
        let mut target = Map::new();
        if let Some(name) = &self.target_name {
            target.insert("name".to_owned(), json!(name));
        }
        target.insert(
            "creationPolicy".to_owned(),
            json!(self.creation_policy.name()),
        );
        let data: Vec<Value> = self
            .data
            .iter()
            .map(|e| {
                let mut remote = Map::new();
                remote.insert("key".to_owned(), json!(e.remote_key));
                if let Some(p) = e.property.as_ref().filter(|p| !p.is_empty()) {
                    remote.insert("property".to_owned(), json!(p));
                }
                json!({"secretKey": e.secret_key, "remoteRef": remote})
            })
            .collect();
        Ok(json!({
            "apiVersion": self.version.api_version(),
            "kind": EsoKind::ExternalSecret.kind_name(),
            "metadata": {"name": self.name, "namespace": self.namespace},
            "spec": {
                "refreshInterval": self.refresh_interval,
                "secretStoreRef": {"kind": self.store_kind.kind_name(), "name": self.store_name},
                "target": target,
                "data": data,
            },
        }))
    }

    /// The manifest as YAML text for the editor, keys in the order of the mock's template.
    ///
    /// # Errors
    /// Every [`FormProblem`] of the form.
    pub fn to_yaml(&self) -> Result<String, Vec<FormProblem>> {
        let problems = self.problems();
        if !problems.is_empty() {
            return Err(problems);
        }
        let mut lines = vec![
            format!("apiVersion: {}", scalar(&self.version.api_version())),
            "kind: ExternalSecret".to_owned(),
            "metadata:".to_owned(),
            format!("  name: {}", scalar(&self.name)),
            format!("  namespace: {}", scalar(&self.namespace)),
            "spec:".to_owned(),
            format!("  refreshInterval: {}", scalar(&self.refresh_interval)),
            "  secretStoreRef:".to_owned(),
            format!("    kind: {}", self.store_kind.kind_name()),
            format!("    name: {}", scalar(&self.store_name)),
            "  target:".to_owned(),
        ];
        if let Some(name) = &self.target_name {
            lines.push(format!("    name: {}", scalar(name)));
        }
        lines.push(format!(
            "    creationPolicy: {}",
            self.creation_policy.name()
        ));
        lines.push("  data:".to_owned());
        for entry in &self.data {
            lines.push(format!("    - secretKey: {}", scalar(&entry.secret_key)));
            lines.push("      remoteRef:".to_owned());
            lines.push(format!("        key: {}", scalar(&entry.remote_key)));
            if let Some(p) = entry.property.as_ref().filter(|p| !p.is_empty()) {
                lines.push(format!("        property: {}", scalar(p)));
            }
        }
        lines.push(String::new());
        Ok(lines.join("\n"))
    }
}

/// A plain YAML scalar when it is unambiguous, else a JSON (double-quoted) string, which is
/// valid YAML.
fn scalar(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
        && !text.starts_with('-')
        && !text.chars().all(|c| c.is_ascii_digit() || c == '.')
        && !matches!(
            text.to_ascii_lowercase().as_str(),
            "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "y" | "n" | "~"
        );
    if plain {
        text.to_owned()
    } else {
        Value::String(text.to_owned()).to_string()
    }
}
