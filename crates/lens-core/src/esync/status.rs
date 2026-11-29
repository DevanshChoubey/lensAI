//! Readiness and refresh state of one External Secrets object (rule A1: absent, unknown and
//! unparseable values are states of their own, never "ready" or "fresh").

use super::time::{parse_go_duration, parse_rfc3339};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, SystemTime};

/// The longest condition message kept (rule D7: a message is shown, never an object dump).
const MESSAGE_CAP: usize = 512;

/// The `Ready` condition of a store or an ExternalSecret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ready {
    /// `Ready` is `True`.
    Ready {
        /// The condition's `reason`, for example `SecretSynced`; empty if none.
        reason: String,
        /// The condition's `message`.
        message: String,
    },
    /// `Ready` is `False`.
    NotReady {
        /// The condition's `reason`.
        reason: String,
        /// The condition's `message`.
        message: String,
    },
    /// `Ready` is `Unknown`: the controller has not decided.
    Unknown {
        /// The condition's `reason`.
        reason: String,
        /// The condition's `message`.
        message: String,
    },
    /// The object has no `Ready` condition (the controller has not reported yet).
    NoCondition,
    /// The condition's status is none of `True`, `False`, `Unknown`.
    Unsupported {
        /// `unknown Ready status '<value>'`.
        reason: String,
    },
}

impl Ready {
    /// Reads `status.conditions` of an object's `status` field (the whole `status` value).
    pub fn from_status(status: Option<&Value>) -> Self {
        let condition = status
            .and_then(|s| s.get("conditions"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|c| c.get("type").and_then(Value::as_str) == Some("Ready"));
        let Some(condition) = condition else {
            return Self::NoCondition;
        };
        let text = |key: &str| {
            let raw = condition.get(key).and_then(Value::as_str).unwrap_or("");
            raw.chars().take(MESSAGE_CAP).collect::<String>()
        };
        let (reason, message) = (text("reason"), text("message"));
        match condition.get("status").and_then(Value::as_str) {
            Some("True") => Self::Ready { reason, message },
            Some("False") => Self::NotReady { reason, message },
            Some("Unknown") => Self::Unknown { reason, message },
            Some(other) => Self::Unsupported {
                reason: format!(
                    "unknown Ready status '{}'",
                    other.chars().take(64).collect::<String>()
                ),
            },
            None => Self::Unsupported {
                reason: "the Ready condition has no status".to_owned(),
            },
        }
    }

    /// The condition in words, for a sentence: `<reason>, <message>` or what is missing.
    pub fn describe(&self) -> String {
        match self {
            Self::Ready { reason, message }
            | Self::NotReady { reason, message }
            | Self::Unknown { reason, message } => format!("{reason}: {message}"),
            Self::NoCondition => "no Ready condition yet".to_owned(),
            Self::Unsupported { reason } => reason.clone(),
        }
    }

    /// Whether the object is known to be Ready.
    pub fn is_ready(&self) -> bool {
        match self {
            Self::Ready { .. } => true,
            Self::NotReady { .. }
            | Self::Unknown { .. }
            | Self::NoCondition
            | Self::Unsupported { .. } => false,
        }
    }
}

/// Why an ExternalSecret is not refreshed on a schedule, so "older than its interval" does not
/// apply to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotPeriodic {
    /// `spec.refreshInterval` is zero: "May be set to zero to fetch and create it once".
    IntervalZero,
    /// `spec.refreshPolicy` is `CreatedOnce`.
    CreatedOnce,
    /// `spec.refreshPolicy` is `OnChange`: it syncs when metadata or spec changes.
    OnChange,
}

/// How recently an ExternalSecret was refreshed against its refresh interval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefreshState {
    /// Refreshed within its interval.
    Fresh {
        /// Time since `status.refreshTime`.
        age: Duration,
        /// `spec.refreshInterval`.
        interval: Duration,
    },
    /// Refreshed longer ago than its interval.
    Stale {
        /// Time since `status.refreshTime`.
        age: Duration,
        /// `spec.refreshInterval`.
        interval: Duration,
    },
    /// Not refreshed on a schedule, so it cannot be late.
    NotPeriodic(NotPeriodic),
    /// The interval, the policy or the refresh time is missing or not understood.
    Unknown {
        /// What is missing or not understood.
        reason: String,
    },
}

impl RefreshState {
    /// Judges `spec` and `status` of an ExternalSecret at `now`. Derived (external-secrets.io
    /// ExternalSecret API page, read 2026-11-30): `refreshPolicy` is `Periodic` (the default when
    /// unset), `CreatedOnce` or `OnChange`; with `Periodic` a zero `refreshInterval` fetches once.
    pub fn judge(spec: Option<&Value>, status: Option<&Value>, now: SystemTime) -> Self {
        let policy = spec.and_then(|s| s.get("refreshPolicy"));
        match policy.map(Value::as_str) {
            None | Some(Some("Periodic")) => {}
            Some(Some("CreatedOnce")) => return Self::NotPeriodic(NotPeriodic::CreatedOnce),
            Some(Some("OnChange")) => return Self::NotPeriodic(NotPeriodic::OnChange),
            Some(Some(other)) => {
                return Self::unknown(format!(
                    "unknown spec.refreshPolicy '{}'",
                    other.chars().take(64).collect::<String>()
                ));
            }
            Some(None) => return Self::unknown("spec.refreshPolicy is not a string"),
        }
        let Some(raw) = spec
            .and_then(|s| s.get("refreshInterval"))
            .and_then(Value::as_str)
        else {
            return Self::unknown("spec.refreshInterval is not set");
        };
        let Some(interval) = parse_go_duration(raw) else {
            return Self::unknown(format!(
                "spec.refreshInterval '{}' is not a duration",
                raw.chars().take(64).collect::<String>()
            ));
        };
        if interval.is_zero() {
            return Self::NotPeriodic(NotPeriodic::IntervalZero);
        }
        let Some(text) = status
            .and_then(|s| s.get("refreshTime"))
            .and_then(Value::as_str)
        else {
            return Self::unknown("status.refreshTime is not set");
        };
        let Some(at) = parse_rfc3339(text) else {
            return Self::unknown("status.refreshTime is not a timestamp");
        };
        let Ok(age) = now.duration_since(at) else {
            return Self::unknown("status.refreshTime is in the future");
        };
        if age > interval {
            Self::Stale { age, interval }
        } else {
            Self::Fresh { age, interval }
        }
    }

    fn unknown(reason: impl Into<String>) -> Self {
        Self::Unknown {
            reason: reason.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::UNIX_EPOCH;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    // 2026-11-30T00:00:00Z is 1_795_996_800 s (hand derivation in time.rs).
    const NOON: u64 = 1_795_996_800 + 12 * 3600;

    #[test]
    fn ready_is_read_from_the_ready_condition_only() {
        // derived: external-secrets.io ExternalSecret page: the `Ready` condition has status
        // True or False; "SecretSynced" is the reason when Ready is True. An object with no
        // Ready condition has not been reported on.
        let ok = json!({"conditions": [
            {"type": "Other", "status": "False"},
            {"type": "Ready", "status": "True", "reason": "SecretSynced", "message": "ok"}]});
        assert_eq!(
            Ready::from_status(Some(&ok)),
            Ready::Ready {
                reason: "SecretSynced".into(),
                message: "ok".into()
            }
        );
        let bad = json!({"conditions": [{"type": "Ready", "status": "False", "reason": "R", "message": "m"}]});
        assert!(matches!(
            Ready::from_status(Some(&bad)),
            Ready::NotReady { .. }
        ));
        let unk = json!({"conditions": [{"type": "Ready", "status": "Unknown"}]});
        assert!(matches!(
            Ready::from_status(Some(&unk)),
            Ready::Unknown { .. }
        ));
        assert_eq!(Ready::from_status(None), Ready::NoCondition);
        assert_eq!(
            Ready::from_status(Some(&json!({"conditions": []}))),
            Ready::NoCondition
        );
    }

    #[test]
    fn an_unknown_ready_status_is_unsupported_and_never_ready() {
        // derived: rule A3: a status that is not True, False or Unknown is shown as reported.
        let odd = json!({"conditions": [{"type": "Ready", "status": "Maybe"}]});
        let got = Ready::from_status(Some(&odd));
        assert_eq!(
            got,
            Ready::Unsupported {
                reason: "unknown Ready status 'Maybe'".into()
            }
        );
        assert!(!got.is_ready());
        assert!(!Ready::NoCondition.is_ready());
    }

    #[test]
    fn older_than_the_interval_is_stale_and_exactly_the_interval_is_not() {
        // derived: wave-11.md "older than its refresh interval". Interval 1h = 3600 s. Refreshed
        // 3h12m (11520 s) ago is stale; exactly 3600 s ago is not older than 1h; 59 min is fresh.
        let spec = json!({"refreshInterval": "1h"});
        let status = |ago: u64| {
            let t = jiff_free_rfc3339(NOON - ago);
            json!({"refreshTime": t})
        };
        assert_eq!(
            RefreshState::judge(Some(&spec), Some(&status(11_520)), at(NOON)),
            RefreshState::Stale {
                age: Duration::from_mins(192),
                interval: Duration::from_hours(1)
            }
        );
        assert!(matches!(
            RefreshState::judge(Some(&spec), Some(&status(3600)), at(NOON)),
            RefreshState::Fresh { .. }
        ));
        assert!(matches!(
            RefreshState::judge(Some(&spec), Some(&status(3540)), at(NOON)),
            RefreshState::Fresh { .. }
        ));
    }

    /// RFC 3339 for a second count on 2026-11-30 (the tests stay within that day).
    fn jiff_free_rfc3339(secs: u64) -> String {
        let day = secs - 1_795_996_800;
        format!(
            "2026-11-30T{:02}:{:02}:{:02}Z",
            day / 3600,
            day % 3600 / 60,
            day % 60
        )
    }

    #[test]
    fn non_periodic_policies_are_never_stale() {
        // derived: ExternalSecret page: refreshInterval zero "fetch and create it once";
        // refreshPolicy CreatedOnce syncs once, OnChange only when metadata or spec change.
        let status = json!({"refreshTime": "2026-11-30T00:00:00Z"});
        assert_eq!(
            RefreshState::judge(
                Some(&json!({"refreshInterval": "0s"})),
                Some(&status),
                at(NOON)
            ),
            RefreshState::NotPeriodic(NotPeriodic::IntervalZero)
        );
        assert_eq!(
            RefreshState::judge(
                Some(&json!({"refreshPolicy": "CreatedOnce", "refreshInterval": "1h"})),
                None,
                at(NOON)
            ),
            RefreshState::NotPeriodic(NotPeriodic::CreatedOnce)
        );
        assert_eq!(
            RefreshState::judge(Some(&json!({"refreshPolicy": "OnChange"})), None, at(NOON)),
            RefreshState::NotPeriodic(NotPeriodic::OnChange)
        );
    }

    #[test]
    fn missing_or_unparseable_inputs_are_unknown_never_fresh() {
        // derived: rule A1. The page does not state a default interval, so an unset
        // refreshInterval is unknown (pending: the controller's default is not verified); a
        // missing or bad refreshTime, an unknown policy and a future time are unknown too.
        let spec = json!({"refreshInterval": "1h"});
        let cases = [
            (
                json!({}),
                Some(json!({"refreshTime": "2026-11-30T00:00:00Z"})),
            ),
            (spec.clone(), None),
            (spec.clone(), Some(json!({"refreshTime": "yesterday"}))),
            (
                spec.clone(),
                Some(json!({"refreshTime": "2026-12-01T00:00:00Z"})),
            ),
            (
                json!({"refreshInterval": "soon"}),
                Some(json!({"refreshTime": "2026-11-30T00:00:00Z"})),
            ),
            (json!({"refreshPolicy": "Sometimes"}), None),
        ];
        for (spec, status) in cases {
            let got = RefreshState::judge(Some(&spec), status.as_ref(), at(NOON));
            assert!(
                matches!(got, RefreshState::Unknown { .. }),
                "{spec} -> {got:?}"
            );
        }
    }
}
