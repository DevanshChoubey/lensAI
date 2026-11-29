//! The closed status values of the delivery operators' resources. An unknown string is a typed
//! [`UnknownStatus`], never mapped to the nearest value (rules A1, A3).

use serde::{Deserialize, Serialize};

/// A status string the app does not know. Its words are the `Unsupported` reason
/// (`unknown <field> '<value>'`, wave-10.md "Done when").
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[error("unknown {field} '{value}'")]
pub struct UnknownStatus {
    /// Which field, for example `argo cd health`.
    pub field: String,
    /// The value the cluster reported.
    pub value: String,
}

impl UnknownStatus {
    pub(crate) fn new(field: &str, value: &str) -> Self {
        Self {
            field: field.to_owned(),
            value: value.to_owned(),
        }
    }

    /// The reason for `QueryResult::Unsupported` / `Cell::Unknown`.
    pub fn reason(&self) -> String {
        self.to_string()
    }
}

/// Argo CD health of an Application or resource (`status.health.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ArgoHealth {
    /// `Healthy`.
    Healthy,
    /// `Progressing`: not healthy yet, still moving.
    Progressing,
    /// `Degraded`.
    Degraded,
    /// `Suspended`: waiting for an external event.
    Suspended,
    /// `Missing`: not in the cluster.
    Missing,
    /// `Unknown`: Argo CD itself could not tell.
    Unknown,
}

impl ArgoHealth {
    /// Parses the exact upstream string. Case matters: the API's constants are capitalised.
    ///
    /// # Errors
    /// [`UnknownStatus`] for any other string, including the empty one.
    pub fn parse(text: &str) -> Result<Self, UnknownStatus> {
        match text {
            "Healthy" => Ok(Self::Healthy),
            "Progressing" => Ok(Self::Progressing),
            "Degraded" => Ok(Self::Degraded),
            "Suspended" => Ok(Self::Suspended),
            "Missing" => Ok(Self::Missing),
            "Unknown" => Ok(Self::Unknown),
            other => Err(UnknownStatus::new("argo cd health", other)),
        }
    }

    /// The upstream string.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "Healthy",
            Self::Progressing => "Progressing",
            Self::Degraded => "Degraded",
            Self::Suspended => "Suspended",
            Self::Missing => "Missing",
            Self::Unknown => "Unknown",
        }
    }
}

/// Argo CD sync status (`status.sync.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ArgoSync {
    /// `Synced`.
    Synced,
    /// `OutOfSync`.
    OutOfSync,
    /// `Unknown`.
    Unknown,
}

impl ArgoSync {
    /// Parses the exact upstream string.
    ///
    /// # Errors
    /// [`UnknownStatus`] for any other string.
    pub fn parse(text: &str) -> Result<Self, UnknownStatus> {
        match text {
            "Synced" => Ok(Self::Synced),
            "OutOfSync" => Ok(Self::OutOfSync),
            "Unknown" => Ok(Self::Unknown),
            other => Err(UnknownStatus::new("argo cd sync status", other)),
        }
    }

    /// The upstream string.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Synced => "Synced",
            Self::OutOfSync => "OutOfSync",
            Self::Unknown => "Unknown",
        }
    }
}

/// Argo Rollouts `status.phase`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RolloutPhase {
    /// `Healthy`.
    Healthy,
    /// `Progressing`: not healthy yet, moving toward it.
    Progressing,
    /// `Paused`: will not advance until unpaused.
    Paused,
    /// `Degraded`.
    Degraded,
}

impl RolloutPhase {
    /// Parses the exact upstream string.
    ///
    /// # Errors
    /// [`UnknownStatus`] for any other string.
    pub fn parse(text: &str) -> Result<Self, UnknownStatus> {
        match text {
            "Healthy" => Ok(Self::Healthy),
            "Progressing" => Ok(Self::Progressing),
            "Paused" => Ok(Self::Paused),
            "Degraded" => Ok(Self::Degraded),
            other => Err(UnknownStatus::new("rollout phase", other)),
        }
    }

    /// The upstream string.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "Healthy",
            Self::Progressing => "Progressing",
            Self::Paused => "Paused",
            Self::Degraded => "Degraded",
        }
    }
}

/// The `Ready` condition of a Flux object. The reason is the controller's own open string
/// (for example `ReconciliationSucceeded`), kept as text and never matched on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FluxReady {
    /// `status: "True"`.
    True {
        /// The condition's reason, when it has one.
        reason: Option<String>,
    },
    /// `status: "False"`.
    False {
        /// The condition's reason, when it has one.
        reason: Option<String>,
    },
    /// `status: "Unknown"`: the controller is reconciling.
    Unknown {
        /// The condition's reason, when it has one.
        reason: Option<String>,
    },
    /// The object has no `Ready` condition (not reconciled yet, or not reported).
    Absent,
}

impl FluxReady {
    /// From the `Ready` condition's `status` and `reason`; `None` when the object has no `Ready`
    /// condition.
    ///
    /// # Errors
    /// [`UnknownStatus`] when `status` is not `True`, `False` or `Unknown`.
    pub fn parse(condition: Option<(&str, Option<&str>)>) -> Result<Self, UnknownStatus> {
        let Some((status, reason)) = condition else {
            return Ok(Self::Absent);
        };
        let reason = reason.filter(|r| !r.is_empty()).map(str::to_owned);
        match status {
            "True" => Ok(Self::True { reason }),
            "False" => Ok(Self::False { reason }),
            "Unknown" => Ok(Self::Unknown { reason }),
            other => Err(UnknownStatus::new("flux ready condition", other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // provenance for the tables below:
    // Argo CD health: gitops-engine pkg/health/health.go constants Unknown, Progressing, Healthy,
    //   Suspended, Degraded, Missing (raw.githubusercontent.com/argoproj/gitops-engine/master/pkg/
    //   health/health.go, read 2026-11-30); meanings in argo-cd.readthedocs.io/en/stable/
    //   operator-manual/health/ (read 2026-11-30).
    // Argo CD sync: argo-cd pkg/apis/application/v1alpha1/types.go SyncStatusCode Unknown, Synced,
    //   OutOfSync (read 2026-11-30).
    // Rollout phase: argo-rollouts pkg/apis/rollouts/v1alpha1/types.go RolloutPhase Healthy,
    //   Degraded, Progressing, Paused (read 2026-11-30).
    // Flux Ready: fluxcd.io/flux/components/kustomize/kustomizations/ "Ready Condition": status
    //   True, False, Unknown; reasons such as ReconciliationSucceeded (read 2026-11-30).

    #[test]
    fn argo_health_table() {
        let table = [
            ("Healthy", ArgoHealth::Healthy),
            ("Progressing", ArgoHealth::Progressing),
            ("Degraded", ArgoHealth::Degraded),
            ("Suspended", ArgoHealth::Suspended),
            ("Missing", ArgoHealth::Missing),
            ("Unknown", ArgoHealth::Unknown),
        ];
        for (text, want) in table {
            assert_eq!(ArgoHealth::parse(text), Ok(want), "{text}");
            assert_eq!(want.as_str(), text);
        }
    }

    #[test]
    fn argo_sync_table() {
        for (text, want) in [
            ("Synced", ArgoSync::Synced),
            ("OutOfSync", ArgoSync::OutOfSync),
            ("Unknown", ArgoSync::Unknown),
        ] {
            assert_eq!(ArgoSync::parse(text), Ok(want), "{text}");
            assert_eq!(want.as_str(), text);
        }
    }

    #[test]
    fn rollout_phase_table() {
        for (text, want) in [
            ("Healthy", RolloutPhase::Healthy),
            ("Progressing", RolloutPhase::Progressing),
            ("Paused", RolloutPhase::Paused),
            ("Degraded", RolloutPhase::Degraded),
        ] {
            assert_eq!(RolloutPhase::parse(text), Ok(want), "{text}");
            assert_eq!(want.as_str(), text);
        }
    }

    #[test]
    fn flux_ready_table() {
        assert_eq!(
            FluxReady::parse(Some(("True", Some("ReconciliationSucceeded")))),
            Ok(FluxReady::True {
                reason: Some("ReconciliationSucceeded".into())
            })
        );
        assert_eq!(
            FluxReady::parse(Some(("False", Some("BuildFailed")))),
            Ok(FluxReady::False {
                reason: Some("BuildFailed".into())
            })
        );
        assert_eq!(
            FluxReady::parse(Some(("Unknown", Some("Progressing")))),
            Ok(FluxReady::Unknown {
                reason: Some("Progressing".into())
            })
        );
        assert_eq!(
            FluxReady::parse(Some(("True", None))),
            Ok(FluxReady::True { reason: None })
        );
        assert_eq!(FluxReady::parse(None), Ok(FluxReady::Absent));
    }

    #[test]
    fn unknown_strings_are_errors_never_the_nearest_value() {
        // derived: wave-10.md "Done when": `unknown <field> '<value>'`; a near miss such as a
        // different case or a trailing space is not the value (rule A3).
        let err = ArgoHealth::parse("healthy").unwrap_err();
        assert_eq!(err.reason(), "unknown argo cd health 'healthy'");
        assert_eq!(
            ArgoSync::parse("Out Of Sync").unwrap_err().reason(),
            "unknown argo cd sync status 'Out Of Sync'"
        );
        assert_eq!(
            RolloutPhase::parse("Aborted").unwrap_err().reason(),
            "unknown rollout phase 'Aborted'"
        );
        assert_eq!(
            FluxReady::parse(Some(("true", None))).unwrap_err().reason(),
            "unknown flux ready condition 'true'"
        );
        assert!(ArgoHealth::parse("").is_err());
        assert!(ArgoHealth::parse("Healthy ").is_err());
    }
}
