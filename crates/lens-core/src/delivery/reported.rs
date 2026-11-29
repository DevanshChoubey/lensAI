//! A value the cluster reported, or why there is none (rules A1, A3).

use crate::UnknownStatus;
use serde::{Deserialize, Serialize};

/// A field of a custom resource's status. Never a guess: a string outside the closed set is
/// [`Reported::Unsupported`] with the reason `unknown <field> '<value>'`, and a field the object
/// did not carry is [`Reported::Absent`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reported<T> {
    /// A known value.
    Value(T),
    /// The cluster reported something this app does not know or does not read.
    Unsupported {
        /// Why, in words for the user.
        reason: String,
    },
    /// The object did not report the field.
    Absent,
}

impl<T> Reported<T> {
    /// Parses `text` with `parse`; `None` or an empty string is `Absent`.
    pub fn parse(text: Option<&str>, parse: impl FnOnce(&str) -> Result<T, UnknownStatus>) -> Self {
        match text.filter(|t| !t.is_empty()) {
            None => Self::Absent,
            Some(t) => match parse(t) {
                Ok(value) => Self::Value(value),
                Err(unknown) => Self::Unsupported {
                    reason: unknown.reason(),
                },
            },
        }
    }

    /// The value, when it is a known one.
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Unsupported { .. } | Self::Absent => None,
        }
    }

    /// Whether the cluster reported something outside the known set.
    pub fn is_unsupported(&self) -> bool {
        match self {
            Self::Unsupported { .. } => true,
            Self::Value(_) | Self::Absent => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ArgoHealth;

    #[test]
    fn known_unknown_and_absent_are_three_different_answers() {
        // derived: wave-10.md "Done when": an unknown string is `Unsupported { reason: "unknown
        // <field> '<value>'" }`; a field the object does not carry is not a value.
        assert_eq!(
            Reported::parse(Some("Healthy"), ArgoHealth::parse),
            Reported::Value(ArgoHealth::Healthy)
        );
        assert_eq!(
            Reported::parse(Some("Hibernating"), ArgoHealth::parse),
            Reported::Unsupported {
                reason: "unknown argo cd health 'Hibernating'".to_owned()
            }
        );
        assert_eq!(
            Reported::<ArgoHealth>::parse(None, ArgoHealth::parse),
            Reported::Absent
        );
        assert_eq!(
            Reported::<ArgoHealth>::parse(Some(""), ArgoHealth::parse),
            Reported::Absent
        );
    }
}
