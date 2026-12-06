//! A tool call's arguments, read strictly: only the keys the tool's schema names, each of the
//! type it names, and names that are valid Kubernetes names (rule A1: a malformed name is refused
//! before any read, never answered with an empty list). Refusals never repeat the value.

use kubecortex_core::{ContextId, ResourceKind};
use serde_json::{Map, Value};

/// The arguments of one call.
#[derive(Debug, Clone, Default)]
pub(crate) struct Args {
    map: Map<String, Value>,
}

impl Args {
    /// Reads `arguments` and refuses any key outside `allowed`.
    pub(crate) fn new(arguments: Option<&Value>, allowed: &[&str]) -> Result<Self, String> {
        let map = match arguments {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(map)) => map.clone(),
            Some(_) => return Err("the arguments must be an object".to_owned()),
        };
        if let Some(extra) = map.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(format!("there is no argument called {}", one_word(extra)));
        }
        Ok(Self { map })
    }

    pub(crate) fn opt_str(&self, key: &str) -> Result<Option<&str>, String> {
        match self.map.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.is_empty() => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(format!("{key} must be text")),
        }
    }

    pub(crate) fn str(&self, key: &str) -> Result<&str, String> {
        self.opt_str(key)?
            .ok_or_else(|| format!("{key} is required"))
    }

    pub(crate) fn u64(&self, key: &str) -> Result<u64, String> {
        self.map
            .get(key)
            .ok_or_else(|| format!("{key} is required"))?
            .as_u64()
            .ok_or_else(|| format!("{key} must be a whole number of at least 0"))
    }

    pub(crate) fn flag(&self, key: &str) -> Result<bool, String> {
        match self.map.get(key) {
            None | Some(Value::Null) => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(format!("{key} must be true or false")),
        }
    }

    pub(crate) fn context(&self) -> Result<ContextId, String> {
        self.str("context").map(|c| ContextId(c.to_owned()))
    }

    /// The namespace, checked as a DNS-1123 label.
    pub(crate) fn namespace(&self) -> Result<Option<String>, String> {
        match self.opt_str("namespace")? {
            Some(ns) if !is_dns_part(ns, 63) => Err(
                "the namespace is not a valid Kubernetes namespace name (lowercase letters, \
                 digits and '-', at most 63 characters)"
                    .to_owned(),
            ),
            other => Ok(other.map(str::to_owned)),
        }
    }

    pub(crate) fn need_namespace(&self) -> Result<String, String> {
        self.namespace()?
            .ok_or_else(|| "namespace is required".to_owned())
    }

    /// The object name, checked as a DNS-1123 subdomain.
    pub(crate) fn name(&self) -> Result<String, String> {
        let name = self.str("name")?;
        if name.len() > 253 || !name.split('.').all(|p| is_dns_part(p, 63)) {
            return Err(
                "the name is not a valid Kubernetes object name (lowercase letters, digits, '-' \
                 and '.', at most 253 characters)"
                    .to_owned(),
            );
        }
        Ok(name.to_owned())
    }

    pub(crate) fn kind(&self) -> Result<ResourceKind, String> {
        let text = self.str("kind")?;
        ResourceKind::from_name(text)
            .ok_or_else(|| "kind is not one of the kinds the app handles".to_owned())
    }

    /// A value of a closed enum named by its Kubernetes kind name.
    pub(crate) fn named<T: Copy>(
        &self,
        key: &str,
        all: &[T],
        name_of: impl Fn(T) -> &'static str,
    ) -> Result<T, String> {
        let text = self.str(key)?;
        all.iter()
            .copied()
            .find(|v| name_of(*v) == text)
            .ok_or_else(|| format!("{key} is not one the app handles"))
    }

    pub(crate) fn why(&self) -> Result<String, String> {
        let why = self.str("why")?;
        Ok(why.chars().take(2000).collect())
    }
}

/// The key, cut to a short printable word, so a refusal cannot carry a long or multi-line text.
fn one_word(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(40)
        .collect()
}

fn is_dns_part(text: &str, max: usize) -> bool {
    let edge = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    !text.is_empty()
        && text.len() <= max
        && text.starts_with(edge)
        && text.ends_with(edge)
        && text.chars().all(|c| edge(c) || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_keys_and_bad_names_are_refused_without_echo() {
        // derived: rule A1 and the DNS-1123 rules of the Kubernetes object-names docs (label:
        // 63 lowercase alphanumerics or '-', alphanumeric at both ends; subdomain: labels with
        // dots, 253 at most).
        let extra = Args::new(
            Some(&json!({"context": "a", "nme": "x"})),
            &["context", "name"],
        );
        assert_eq!(extra.unwrap_err(), "there is no argument called nme");
        let args = Args::new(
            Some(&json!({"name": "Bad_Name; rm", "namespace": "payments"})),
            &["name", "namespace"],
        )
        .unwrap();
        let refusal = args.name().unwrap_err();
        assert!(!refusal.contains("rm"));
        assert_eq!(args.namespace().unwrap().as_deref(), Some("payments"));
        let dotted = Args::new(Some(&json!({"name": "api.v1-2"})), &["name"]).unwrap();
        assert_eq!(dotted.name().unwrap(), "api.v1-2");
        let ns = Args::new(Some(&json!({"namespace": "-x"})), &["namespace"]).unwrap();
        assert!(ns.namespace().is_err());
    }
}
