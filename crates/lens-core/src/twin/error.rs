//! The typed failures of the twin's calls (rule A1: a value, `Unsupported`, or a typed error).

use super::IncidentId;
use thiserror::Error;

/// The reason every half of the twin that is not built yet answers with.
pub const NOT_BUILT: &str = "not built yet";

/// Why a twin call gave no value.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TwinError {
    /// The engine does not do this (yet), and says why. Never an empty list standing in for it.
    #[error("not supported: {reason}")]
    Unsupported {
        /// What is not handled.
        reason: String,
    },
    /// No incident has this id.
    #[error("no incident {0}")]
    UnknownIncident(IncidentId),
    /// The app is locked: nothing is investigated, reviewed or changed until it is unlocked.
    #[error("the app is locked")]
    Locked,
    /// The call was refused, with the reason for the user (a precondition or a masked value).
    #[error("refused: {reason}")]
    Refused {
        /// Why.
        reason: String,
    },
    /// The twin's own files could not be read or written; the file is left as it was.
    #[error("the twin's store failed: {reason}")]
    Store {
        /// What failed.
        reason: String,
    },
}

impl TwinError {
    /// `Unsupported` with the standard "not built yet" reason.
    pub fn not_built() -> Self {
        Self::Unsupported {
            reason: NOT_BUILT.to_owned(),
        }
    }
}
