//! Insights (Wave 40): what optional tools in the cluster report. Vulnerabilities come from Trivy
//! Operator's `VulnerabilityReport` objects and cost from `OpenCost`'s allocation API. The app
//! scans nothing and prices nothing itself: these modules parse what the tools wrote, at the
//! boundary, into exact integer types (rule A8), and judge freshness and totals once so every
//! screen shows the same numbers (rule C5).

mod cost;
mod cost_wire;
mod money;
mod vulns;
mod vulns_wire;

pub use cost::{
    CostAmounts, CostGroup, CostReply, CostRow, CostRowValue, CostSourceStatus, CostTotals,
    CostUsage, CostWindow, OpenCostService, ProxyAccess, cores_text, gib_text, used_percent,
};
pub use cost_wire::{CostParseError, parse_allocations};
pub use money::{Cents, NumberError, scaled_from_json};
pub use vulns::{
    ImageRef, ReportKey, ReportSummary, RunningContainer, STALE_AFTER, VulnCounts, VulnImageRow,
    VulnOverview, VulnRead, VulnSeverity, WorkloadName, age_words, vulnerability_overview,
};
pub use vulns_wire::{ReportDetail, VulnFinding, WireError, parse_report, parse_summaries};
