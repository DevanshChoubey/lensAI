//! Kubernetes label selectors (`matchLabels` and `matchExpressions`) as the `NetworkPolicy` API
//! defines them: every requirement must hold, and an empty selector matches everything.

use std::collections::BTreeMap;

/// A set of labels.
pub type Labels = BTreeMap<String, String>;

/// A `matchExpressions` operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// The label's value is one of the values.
    In,
    /// The label is absent or its value is none of the values.
    NotIn,
    /// The label is present.
    Exists,
    /// The label is absent.
    DoesNotExist,
}

/// One `matchExpressions` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expr {
    /// The label key.
    pub key: String,
    /// The operator.
    pub op: Op,
    /// The values (`In` and `NotIn`).
    pub values: Vec<String>,
}

/// A label selector.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selector {
    /// `matchLabels`.
    pub match_labels: Labels,
    /// `matchExpressions`.
    pub expressions: Vec<Expr>,
}

impl Selector {
    /// A selector of `matchLabels` only.
    #[must_use]
    pub fn labels(pairs: &[(&str, &str)]) -> Self {
        Self {
            match_labels: pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            expressions: Vec::new(),
        }
    }

    /// Whether `labels` satisfy every requirement.
    #[must_use]
    pub fn matches(&self, labels: &Labels) -> bool {
        self.match_labels
            .iter()
            .all(|(k, v)| labels.get(k) == Some(v))
            && self.expressions.iter().all(|e| {
                let value = labels.get(&e.key);
                match e.op {
                    Op::In => value.is_some_and(|v| e.values.contains(v)),
                    Op::NotIn => value.is_none_or(|v| !e.values.contains(v)),
                    Op::Exists => value.is_some(),
                    Op::DoesNotExist => value.is_none(),
                }
            })
    }

    /// Whether the selector has no requirement (it matches everything).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.match_labels.is_empty() && self.expressions.is_empty()
    }

    /// The selector as words: `app=checkout-api`, `tier in (a, b)`, or `every pod` when empty.
    #[must_use]
    pub fn describe(&self) -> String {
        if self.is_empty() {
            return "every pod".to_owned();
        }
        let mut parts: Vec<String> = self
            .match_labels
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        for e in &self.expressions {
            let list = e.values.join(", ");
            parts.push(match e.op {
                Op::In => format!("{} in ({list})", e.key),
                Op::NotIn => format!("{} not in ({list})", e.key),
                Op::Exists => format!("{} exists", e.key),
                Op::DoesNotExist => format!("{} absent", e.key),
            });
        }
        parts.join(", ")
    }
}
