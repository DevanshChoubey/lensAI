//! Closed wire values and kind presence shared by the Gateway API and admission views
//! (Wave 13, task 13a). A string the app does not know is `Known::Unsupported`, never mapped to
//! the nearest value (rule A3).

use serde::{Deserialize, Serialize};

/// A field that is either a value this app parses or an unsupported wire string (rules A1, A3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Known<T> {
    /// The value, parsed.
    Value(T),
    /// The server sent a string the app does not know.
    Unsupported {
        /// What was not understood, for example `unknown failurePolicy 'Maybe'`.
        reason: String,
    },
}

impl<T> Known<T> {
    /// The parsed value, if there is one.
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Unsupported { .. } => None,
        }
    }
}

/// Defines a closed enum over wire strings with `wire` and `parse`. `parse` never guesses.
macro_rules! closed_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $wire:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$vmeta])* $variant),+
        }

        impl $name {
            /// The string the API uses for this value.
            pub const fn wire(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }

            /// Parses the API string of field `field`; any other string is unsupported.
            pub fn parse(field: &str, value: &str) -> Known<Self> {
                match value {
                    $($wire => Known::Value(Self::$variant),)+
                    _ => Known::Unsupported {
                        reason: format!("unknown {field} '{value}'"),
                    },
                }
            }
        }
    };
}
pub(crate) use closed_enum;

/// Whether one kind is served by the cluster, from API discovery (rule A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KindServed {
    /// Served at a version this app parses.
    Served {
        /// The version the app reads it at, for example `v1`.
        version: String,
    },
    /// No version is served: the CRD or API is not installed (or not enabled).
    NotInstalled {
        /// The API group looked for.
        group: String,
        /// The kind looked for.
        kind: String,
    },
    /// Versions are served but none is one this app parses.
    UnsupportedVersion {
        /// The versions the server serves.
        served: Vec<String>,
        /// The versions the app parses.
        known: Vec<String>,
    },
}

/// Picks the version to read: the first of `known` (in preference order) that is in `served`.
/// An empty `served` is `NotInstalled`; served versions with no match are `UnsupportedVersion`.
pub fn pick_version(group: &str, kind: &str, known: &[&str], served: &[String]) -> KindServed {
    if served.is_empty() {
        return KindServed::NotInstalled {
            group: group.to_owned(),
            kind: kind.to_owned(),
        };
    }
    match known.iter().find(|k| served.iter().any(|s| s == **k)) {
        Some(version) => KindServed::Served {
            version: (*version).to_owned(),
        },
        None => KindServed::UnsupportedVersion {
            served: served.to_vec(),
            known: known.iter().map(|k| (*k).to_owned()).collect(),
        },
    }
}

impl KindServed {
    /// The version to read, when the kind is served at one this app parses.
    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Served { version } => Some(version),
            Self::NotInstalled { .. } | Self::UnsupportedVersion { .. } => None,
        }
    }

    /// Why the kind cannot be read, naming the group and kind looked for (rule A1); `None` when
    /// it is served.
    pub fn unsupported_reason(&self) -> Option<String> {
        match self {
            Self::Served { .. } => None,
            Self::NotInstalled { group, kind } => Some(format!(
                "{kind} ({group}) is not served by this cluster: not installed or not enabled"
            )),
            Self::UnsupportedVersion { served, known } => Some(format!(
                "the cluster serves versions {} but this app parses only {}",
                served.join(", "),
                known.join(", ")
            )),
        }
    }
}
