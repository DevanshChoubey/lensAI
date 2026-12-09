//! Detector thresholds. Product choices (design: "Exact thresholds and their defaults" are left
//! to the builder), passed in and never read from a global (rule C6). Settings will edit them.

use std::time::Duration;

/// Every threshold the detectors and the lifecycle use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thresholds {
    /// A pending pod becomes a finding after this long (`kubecortex_core::PENDING_GRACE`).
    pub pending_grace: Duration,
    /// A pending pod becomes an issue after this long.
    pub pending_incident: Duration,
    /// A node's Ready condition must hold this long before `NodeDown`.
    pub node_down_hold: Duration,
    /// A pressure condition must hold this long before `NodePressure`.
    pub node_pressure_hold: Duration,
    /// An unavailable Deployment must hold this long before `RolloutStuck`.
    pub unavailable_hold: Duration,
    /// Kills of one container needed for `OomKill`.
    pub oom_kills: usize,
    /// The window for `oom_kills`.
    pub oom_window: Duration,
    /// Unhealthy events needed for `ProbeFailing`.
    pub probe_events: u32,
    /// The window for `probe_events`.
    pub probe_window: Duration,
    /// A pending or failed Helm release must hold this long before `HelmReleaseStuck`.
    pub helm_pending: Duration,
    /// A certificate expiring within this long is a finding.
    pub certificate_window: Duration,
    /// ... and a High one within this long.
    pub certificate_high: Duration,
    /// Warning events per hour that `EventSpike` needs at least.
    pub spike_floor: u32,
    /// `EventSpike` needs the rate above this many times the baseline's upper bound.
    pub spike_factor: u32,
    /// Days of readings a restart baseline needs.
    pub baseline_days: u32,
    /// An end of support within this long is a `VersionSupport` finding.
    pub version_window: Duration,
    /// A deletion older than this is stuck.
    pub stuck_deleting: Duration,
    /// A load balancer without an address for this long is a finding.
    pub load_balancer: Duration,
    /// A disruption budget allowing none for this long is a finding.
    pub budget_blocking: Duration,
    /// A false operator condition must hold this long.
    pub operator_hold: Duration,
    /// A refusal event counts while it is this recent.
    pub admission_recent: Duration,
    /// A scheduled pod that has not started after this long is stuck.
    pub scheduled_grace: Duration,
    /// The window before an issue's first finding that "What changed before" looks at.
    pub change_window: Duration,
    /// Findings must be gone this long before an issue clears.
    pub quiet_period: Duration,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            pending_grace: kubecortex_core::PENDING_GRACE,
            pending_incident: Duration::from_mins(15),
            node_down_hold: Duration::from_secs(60),
            node_pressure_hold: Duration::from_mins(5),
            unavailable_hold: Duration::from_mins(2),
            oom_kills: 3,
            oom_window: Duration::from_hours(2),
            probe_events: 10,
            probe_window: Duration::from_mins(10),
            helm_pending: Duration::from_mins(10),
            certificate_window: Duration::from_hours(30 * 24),
            certificate_high: Duration::from_hours(3 * 24),
            spike_floor: 20,
            spike_factor: 3,
            baseline_days: 7,
            version_window: Duration::from_hours(90 * 24),
            stuck_deleting: Duration::from_mins(10),
            load_balancer: Duration::from_mins(5),
            budget_blocking: Duration::from_mins(15),
            operator_hold: Duration::from_mins(5),
            admission_recent: Duration::from_mins(30),
            scheduled_grace: Duration::from_mins(5),
            change_window: Duration::from_mins(15),
            quiet_period: Duration::from_mins(5),
        }
    }
}
