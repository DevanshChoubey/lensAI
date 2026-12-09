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

fn span(d: Duration) -> String {
    let secs = d.as_secs();
    let (n, unit) = if secs >= 86_400 && secs.is_multiple_of(86_400) {
        (secs / 86_400, "day")
    } else if secs >= 3_600 && secs.is_multiple_of(3_600) {
        (secs / 3_600, "hour")
    } else if secs >= 60 && secs.is_multiple_of(60) {
        (secs / 60, "minute")
    } else {
        (secs, "second")
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

impl Thresholds {
    /// The thresholds a person can read: what each detector or the lifecycle waits for, in words,
    /// from the values this build runs with (Settings > SRE agent shows them; they are not yet
    /// editable, so they are not drawn as inputs).
    pub fn rows(&self) -> Vec<(&'static str, String)> {
        vec![
            (
                "Pending pod becomes a finding after",
                span(self.pending_grace),
            ),
            (
                "Pending pod becomes an issue after",
                span(self.pending_incident),
            ),
            ("Node not ready, held for", span(self.node_down_hold)),
            (
                "Node under pressure, held for",
                span(self.node_pressure_hold),
            ),
            (
                "Deployment unavailable, held for",
                span(self.unavailable_hold),
            ),
            (
                "Container killed for memory",
                format!("{} kills in {}", self.oom_kills, span(self.oom_window)),
            ),
            (
                "Probe failing",
                format!(
                    "{} events in {}",
                    self.probe_events,
                    span(self.probe_window)
                ),
            ),
            (
                "Helm release pending or failed, held for",
                span(self.helm_pending),
            ),
            ("Certificate expiring within", span(self.certificate_window)),
            ("Stuck deleting after", span(self.stuck_deleting)),
            (
                "Load balancer with no address for",
                span(self.load_balancer),
            ),
            (
                "Disruption budget allowing none for",
                span(self.budget_blocking),
            ),
            (
                "Operator condition false, held for",
                span(self.operator_hold),
            ),
            (
                "Scheduled pod not started after",
                span(self.scheduled_grace),
            ),
            ("What changed before looks back", span(self.change_window)),
            (
                "An issue clears after findings are gone for",
                span(self.quiet_period),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// derived: the defaults written above (stuck deleting 10 min, certificate 30 days, change
    /// window 15 min, quiet period 5 min, OOM 3 kills in 2 hours); the words are plain
    /// arithmetic on them.
    #[test]
    fn rows_say_the_values_this_build_runs_with() {
        let rows = Thresholds::default().rows();
        let get = |what: &str| {
            rows.iter()
                .find(|(l, _)| *l == what)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("Stuck deleting after"), Some("10 minutes"));
        assert_eq!(get("Certificate expiring within"), Some("30 days"));
        assert_eq!(get("What changed before looks back"), Some("15 minutes"));
        assert_eq!(
            get("An issue clears after findings are gone for"),
            Some("5 minutes")
        );
        assert_eq!(
            get("Container killed for memory"),
            Some("3 kills in 2 hours")
        );
        assert_eq!(get("Node not ready, held for"), Some("1 minute"));
    }
}
