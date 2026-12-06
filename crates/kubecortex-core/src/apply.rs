//! Edit YAML's types (rules A4, A5, A9, C5): the diff, the field changes, the checks and how an
//! apply ended. Everything here is computed in `kubecortex-api`; the screens only draw it.

use crate::{QueryError, Tone};
use serde::{Deserialize, Serialize};

/// How a line of the diff relates to the two texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffKind {
    /// In both texts.
    Same,
    /// Only in the new text.
    Added,
    /// Only in the old text.
    Removed,
}

/// One line of the line diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    /// Same, added or removed.
    pub kind: DiffKind,
    /// The line without its newline.
    pub text: String,
    /// Its 1-based number in the old text; `None` for an added line.
    pub old_line: Option<u32>,
    /// Its 1-based number in the new text; `None` for a removed line.
    pub new_line: Option<u32>,
}

/// One field that differs between two versions of an object, found by comparing the parsed
/// documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    /// The path, for example `spec.template.spec.containers[gateway].image`. A list item with a
    /// `name` is written by its name, any other by its index (`ports[0]`).
    pub path: String,
    /// The value before; `None` when the field did not exist.
    pub before: Option<String>,
    /// The value after; `None` when the field is gone.
    pub after: Option<String>,
}

/// What manages an object besides the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OwnerKind {
    /// A Helm release (the `meta.helm.sh/release-name` annotation).
    Helm,
    /// A controller (an `ownerReferences` entry with `controller: true`).
    Controller,
}

/// One row of the Checks panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApplyCheck {
    /// The server's strict dry run accepted the object, so its fields are the schema's.
    SchemaValid,
    /// The server's strict dry run refused the text: a type error, an unknown field or an
    /// admission webhook. The reason is the server's, shown in the notice above the checks.
    Refused {
        /// The server's message, verbatim.
        message: String,
    },
    /// The text cannot be applied and nothing was sent: it is not valid YAML, or it names a
    /// different object than the one being edited, or it lacks the `resourceVersion` it was
    /// opened at.
    Invalid {
        /// The 1-based line to mark; `None` when no one line is to blame.
        line: Option<u32>,
        /// What is wrong.
        message: String,
    },
    /// The object is still at the version the editor opened.
    UpToDate {
        /// That version.
        resource_version: String,
    },
    /// The object moved since the editor opened it.
    OutOfDate {
        /// The version the editor opened.
        opened: String,
        /// The version the cluster has now.
        now: String,
    },
    /// Something else manages the object, so it may revert the edit or report drift.
    OwnedBy {
        /// What manages it.
        kind: OwnerKind,
        /// Its name; a controller is written `Kind/name`.
        name: String,
    },
}

impl ApplyCheck {
    /// The colour of the check's pill (rule C5).
    pub fn tone(&self) -> Tone {
        match self {
            Self::SchemaValid | Self::UpToDate { .. } => Tone::Ok,
            Self::Refused { .. } | Self::Invalid { .. } | Self::OutOfDate { .. } => Tone::Bad,
            Self::OwnedBy { .. } => Tone::Warn,
        }
    }

    /// The pill's words.
    pub fn label(&self) -> String {
        match self {
            Self::SchemaValid => "Schema valid".to_owned(),
            Self::Refused { .. } => "Refused by the cluster".to_owned(),
            Self::Invalid { .. } => "Not valid YAML".to_owned(),
            Self::UpToDate { .. } => "Up to date".to_owned(),
            Self::OutOfDate { .. } => "Out of date".to_owned(),
            Self::OwnedBy {
                kind: OwnerKind::Helm,
                ..
            } => "Owned by Helm".to_owned(),
            Self::OwnedBy {
                kind: OwnerKind::Controller,
                ..
            } => "Owned by a controller".to_owned(),
        }
    }

    /// The grey words after the pill.
    pub fn explanation(&self) -> String {
        match self {
            Self::SchemaValid => "checked by the cluster's strict dry run".to_owned(),
            Self::Refused { .. } => {
                "strict field validation and admission ran in the dry run".to_owned()
            }
            Self::Invalid {
                line: Some(line),
                message,
            } => format!("line {line}: {message}"),
            Self::Invalid {
                line: None,
                message,
            } => message.clone(),
            Self::UpToDate { resource_version } => {
                format!("resourceVersion {resource_version} matches the cluster")
            }
            Self::OutOfDate { opened, now } => {
                format!("opened at resourceVersion {opened}, the cluster has {now}")
            }
            Self::OwnedBy {
                kind: OwnerKind::Helm,
                name,
            } => {
                format!("release {name} will report drift; a rollback there may be the better fix")
            }
            Self::OwnedBy {
                kind: OwnerKind::Controller,
                name,
            } => format!("{name} manages this object and may undo your edit"),
        }
    }
}

/// What the cluster has now, when it moved after the editor opened the object (rule A5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyConflict {
    /// The object as it is now, as YAML with `managedFields` removed.
    pub cluster_now: String,
    /// Its resource version now.
    pub now_version: String,
    /// What applying the user's text would change on the object as it is now: `before` is the
    /// cluster's value now, `after` is the user's. These are the "Cluster now" and "Your edit"
    /// columns.
    pub changes_now: Vec<FieldChange>,
    /// The Checks panel for the conflict, as the mock keeps it: "Out of date" (opened version
    /// against now), the schema check the dry run gave, and who else manages the object. It is
    /// the plan's checks brought up to date with the cluster's copy, so the screen still has
    /// them when the plan was consumed by the confirmed replace.
    pub checks: Vec<ApplyCheck>,
}

/// How a confirmed apply ended (rule A5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApplyOutcome {
    /// The server stored the replacement.
    Done {
        /// What happened, in words for the user.
        summary: String,
    },
    /// The object changed after the editor opened it. Nothing was applied, and it is never
    /// retried with the newer version.
    Conflict(ApplyConflict),
    /// The gate refused it and the cluster was not touched.
    Cancelled {
        /// Why.
        reason: String,
    },
    /// The request failed.
    Failed(QueryError),
}

/// What the diff and the field changes of a plan were computed against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Compared {
    /// The object the server's dry run would store, so defaults and webhook changes show.
    ServerResult,
    /// The user's text, because the dry run gave no object (it was rejected, not offered, or the
    /// text was not sent). What the server would store may differ.
    YourEdit,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_have_the_mocks_tones_and_words() {
        // provenance: derived from design/mock/index.html SCREENS.yaml: Schema valid and Up to
        // date are ok pills, Not valid YAML and Out of date are bad, Owned by Helm is warn.
        let helm = ApplyCheck::OwnedBy {
            kind: OwnerKind::Helm,
            name: "payments-gateway".to_owned(),
        };
        assert_eq!(
            (helm.tone(), helm.label().as_str()),
            (Tone::Warn, "Owned by Helm")
        );
        assert_eq!(
            helm.explanation(),
            "release payments-gateway will report drift; a rollback there may be the better fix"
        );
        assert_eq!(ApplyCheck::SchemaValid.tone(), Tone::Ok);
        let old = ApplyCheck::OutOfDate {
            opened: "884213".to_owned(),
            now: "884297".to_owned(),
        };
        assert_eq!(
            (old.tone(), old.label().as_str()),
            (Tone::Bad, "Out of date")
        );
        assert_eq!(
            old.explanation(),
            "opened at resourceVersion 884213, the cluster has 884297"
        );
        let invalid = ApplyCheck::Invalid {
            line: Some(9),
            message: "a list opened with [ is never closed".to_owned(),
        };
        assert_eq!(invalid.tone(), Tone::Bad);
        assert!(invalid.explanation().starts_with("line 9: "));
        let up = ApplyCheck::UpToDate {
            resource_version: "884213".to_owned(),
        };
        assert_eq!(
            up.explanation(),
            "resourceVersion 884213 matches the cluster"
        );
    }

    #[test]
    fn a_refused_dry_run_has_the_mocks_pill_and_words() {
        // provenance: observed in design/mock/index.html SCREENS.yaml, the `rejected` state:
        // a bad pill "Refused by the cluster" then "strict field validation and admission ran in
        // the dry run" in the grey words.
        let refused = ApplyCheck::Refused {
            message: "admission webhook denied it".to_owned(),
        };
        assert_eq!(
            (refused.tone(), refused.label().as_str()),
            (Tone::Bad, "Refused by the cluster")
        );
        assert_eq!(
            refused.explanation(),
            "strict field validation and admission ran in the dry run"
        );
    }
}
