//! Compare (Wave 40): two objects of one kind read and lined up. A pair that cannot be compared
//! is refused before any read. A Secret is compared where its values are read and only key
//! names, sizes and verdicts come back (rule D7); every other kind is two YAML reads lined up by
//! `kubecortex_core::compare`.

use super::{Api, Ticket};
use kubecortex_core::compare::{
    CompareLine, CompareRefusal, ObjectComparison, SecretComparison, align, check_pair,
};
use kubecortex_core::{ObjectRef, QueryError, QueryResult, ResourceKind};
use serde_yaml::Value;
use std::collections::BTreeSet;

/// What two objects came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompareAnswer {
    /// Two objects lined up, line by line.
    Objects(ObjectComparison),
    /// Two Secrets, key by key: names, sizes and verdicts.
    Secrets(SecretComparison),
}

/// Why two objects were not compared.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompareError {
    /// The pair may not be compared; nothing was read.
    #[error("{0}")]
    Refused(CompareRefusal),
    /// A read failed (forbidden, not found, connection).
    #[error("{}", .0.message)]
    Read(Box<QueryError>),
    /// A read is not supported here, with the reason.
    #[error("{0}")]
    Unsupported(String),
    /// An object's YAML could not be understood.
    #[error("{object}: its YAML could not be read: {reason}")]
    Unparsable {
        /// The object, as `kind name`.
        object: String,
        /// Why.
        reason: String,
    },
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) if s.contains('\n') => format!("{s:?}"),
        Value::String(s) => {
            serde_yaml::to_string(s).map_or_else(|_| format!("{s:?}"), |t| t.trim_end().to_owned())
        }
        Value::Sequence(_) | Value::Mapping(_) | Value::Tagged(_) => String::new(),
    }
}

fn key_text(k: &Value) -> String {
    match k {
        Value::String(s) => s.clone(),
        other @ (Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::Sequence(_)
        | Value::Mapping(_)
        | Value::Tagged(_)) => scalar(other),
    }
}

struct Lines {
    out: Vec<CompareLine>,
    used: BTreeSet<String>,
}

impl Lines {
    fn push(&mut self, path: &str, indent: usize, lead: &str, body: &str) {
        let mut p = path.to_owned();
        let mut n = 1;
        while !self.used.insert(p.clone()) {
            n += 1;
            p = format!("{path}~{n}");
        }
        self.out.push(CompareLine {
            path: p,
            text: format!("{}{lead}{body}", " ".repeat(indent)),
        });
    }

    fn value(&mut self, path: &str, indent: usize, lead: &str, key: &str, v: &Value) {
        let shown = |s: &str| {
            if key.is_empty() {
                s.to_owned()
            } else {
                format!("{key}: {s}")
            }
        };
        // The column the text starts at, after any "- ".
        let col = indent + lead.len();
        match v {
            Value::Mapping(m) if m.is_empty() => self.push(path, indent, lead, &shown("{}")),
            Value::Sequence(s) if s.is_empty() => self.push(path, indent, lead, &shown("[]")),
            Value::Mapping(m) => {
                self.push(path, indent, lead, &format!("{key}:"));
                self.map(m, path, col + 2, "");
            }
            Value::Sequence(items) => {
                self.push(path, indent, lead, &format!("{key}:"));
                self.seq(items, path, col);
            }
            Value::Tagged(t) => self.value(path, indent, lead, key, &t.value),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                self.push(path, indent, lead, &shown(&scalar(v)));
            }
        }
    }

    /// The keys of `m`; the first sits after `first_lead` (a "- ") and the rest line up under it.
    fn map(&mut self, m: &serde_yaml::Mapping, path: &str, indent: usize, first_lead: &str) {
        for (i, (k, v)) in m.iter().enumerate() {
            let key = key_text(k);
            let child = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            let (at, lead) = if i == 0 {
                (indent, first_lead)
            } else {
                (indent + first_lead.len(), "")
            };
            self.value(&child, at, lead, &key, v);
        }
    }

    fn seq(&mut self, items: &[Value], path: &str, indent: usize) {
        for (i, item) in items.iter().enumerate() {
            let name = item
                .as_mapping()
                .and_then(|m| m.get("name"))
                .and_then(Value::as_str);
            let seg = name.map_or_else(|| format!("[{i}]"), |n| format!("[{n}]"));
            let child = format!("{path}{seg}");
            match item {
                Value::Mapping(m) if !m.is_empty() => self.map(m, &child, indent, "- "),
                other @ (Value::Null
                | Value::Bool(_)
                | Value::Number(_)
                | Value::String(_)
                | Value::Sequence(_)
                | Value::Mapping(_)
                | Value::Tagged(_)) => self.value(&child, indent, "- ", "", other),
            }
        }
    }
}

/// The lines of one object's YAML, each with the path the two sides line up on.
///
/// # Errors
///
/// The reason when the text is not YAML.
pub(super) fn yaml_lines(text: &str) -> Result<Vec<CompareLine>, String> {
    let doc: Value = serde_yaml::from_str(text).map_err(|e| e.to_string())?;
    let mut lines = Lines {
        out: Vec::new(),
        used: BTreeSet::new(),
    };
    match &doc {
        Value::Mapping(m) => lines.map(m, "", 0, ""),
        other @ (Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::String(_)
        | Value::Sequence(_)
        | Value::Tagged(_)) => lines.value("document", 0, "", "", other),
    }
    Ok(lines.out)
}

fn text_of(result: QueryResult<String>) -> Result<String, CompareError> {
    match result {
        QueryResult::Value(s) => Ok(s.value),
        QueryResult::Unsupported { reason } => Err(CompareError::Unsupported(reason)),
        QueryResult::Error(e) => Err(CompareError::Read(Box::new(e))),
    }
}

fn label(of: &ObjectRef) -> String {
    format!("{} {}", of.kind, of.name)
}

impl Api {
    /// Whether `a` and `b` may be compared. Pure: nothing is read.
    ///
    /// # Errors
    ///
    /// [`CompareRefusal`] naming why not.
    pub fn check_compare(a: &ObjectRef, b: &ObjectRef) -> Result<(), CompareRefusal> {
        check_pair(a, b)
    }

    /// Reads `a` and `b` and lines them up. A pair that may not be compared is refused before
    /// any read ([`CompareError::Refused`]).
    pub fn compare(
        &self,
        a: &ObjectRef,
        b: &ObjectRef,
    ) -> Ticket<Result<CompareAnswer, CompareError>> {
        let span = tracing::info_span!("compare", kind = %a.kind);
        if let Err(refusal) = check_pair(a, b) {
            return self.spawn_ticket(span, async move { Err(CompareError::Refused(refusal)) });
        }
        if a.kind == ResourceKind::Secret {
            let read = self.backend.compare_secrets(a, b);
            return self.spawn_ticket(span, async move {
                match read.await {
                    QueryResult::Value(s) => Ok(CompareAnswer::Secrets(s.value)),
                    QueryResult::Unsupported { reason } => Err(CompareError::Unsupported(reason)),
                    QueryResult::Error(e) => Err(CompareError::Read(Box::new(e))),
                }
            });
        }
        let (left, right) = (self.backend.get_yaml(a), self.backend.get_yaml(b));
        let names = (label(a), label(b));
        self.spawn_ticket(span, async move {
            let (x, y) = futures::future::join(left, right).await;
            let (x, y) = (text_of(x)?, text_of(y)?);
            let parse = |text: &str, object: &str| {
                yaml_lines(text).map_err(|reason| CompareError::Unparsable {
                    object: object.to_owned(),
                    reason,
                })
            };
            let (la, lb) = (parse(&x, &names.0)?, parse(&y, &names.1)?);
            Ok(CompareAnswer::Objects(ObjectComparison {
                rows: align(&la, &lb),
            }))
        })
    }
}
