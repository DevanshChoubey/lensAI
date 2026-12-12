//! Reading Trivy Operator's `VulnerabilityReport` JSON (Wave 40).
//!
//! Provenance of the shape (observed 2026-12-12): the CRD
//! `aquasecurity.github.io_vulnerabilityreports.yaml` in the `aquasecurity/trivy-operator`
//! repository, `deploy/helm/crds/` on its main branch (`controller-gen` v0.18.0). It serves
//! `v1alpha1`, namespaced. `report` holds `artifact` (`digest`, `mimeType`, `repository`, `tag`),
//! `registry.server`, `scanner` (`name`, `vendor`, `version`), `summary` (`criticalCount`,
//! `highCount`, `lowCount`, `mediumCount`, `noneCount`, `unknownCount`, integers, minimum 0),
//! `updateTimestamp` (date-time) and `vulnerabilities[]` (`vulnerabilityID`, `resource`,
//! `installedVersion`, `fixedVersion`, `severity` one of CRITICAL, HIGH, MEDIUM, LOW, UNKNOWN,
//! `title`, `score`, `primaryLink`, and more). Its printer columns are Repository, Tag, Scanner,
//! Age (`metadata.creationTimestamp`) and the five counts.
//!
//! Pending (not confirmed against a live operator): what `registry.server` and `repository` hold
//! for Docker Hub images (`index.docker.io` and `library/...` are assumed and normalised in
//! [`super::ImageRef`]); whether a report with no `updateTimestamp` ever occurs; the labels the
//! operator puts on a report, which this code does not use (the join is by image, not by label).
//!
//! The summaries parse never reads the `vulnerabilities` array: a field the types do not name is
//! skipped by the deserializer, so listing many reports does not hold their findings.

use super::vulns::{ImageRef, ReportKey, ReportSummary, VulnCounts, VulnSeverity};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::time::SystemTime;
use thiserror::Error;

/// Why a body is not a usable `VulnerabilityReport` answer.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WireError {
    /// The body is not the JSON the CRD describes.
    #[error("the answer is not a VulnerabilityReport list: {0}")]
    Shape(String),
    /// A finding's severity is not one of the CRD's five.
    #[error("a finding has the severity {0:?}, which the CRD does not list")]
    VulnSeverity(String),
}

#[derive(Deserialize)]
struct List<'a> {
    #[serde(borrow, default)]
    items: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
struct Meta {
    name: String,
    #[serde(default)]
    namespace: String,
}

#[derive(Deserialize)]
struct Artifact {
    #[serde(default)]
    repository: String,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    digest: String,
}

#[derive(Deserialize, Default)]
struct Registry {
    #[serde(default)]
    server: String,
}

#[derive(Deserialize, Default)]
struct Scanner {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_field_names,
    reason = "the names are the report's own summary fields (criticalCount and so on)"
)]
struct Summary {
    critical_count: u64,
    high_count: u64,
    medium_count: u64,
    low_count: u64,
    #[serde(default)]
    unknown_count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Body {
    artifact: Artifact,
    #[serde(default)]
    registry: Registry,
    #[serde(default)]
    scanner: Scanner,
    summary: Summary,
    #[serde(default)]
    update_timestamp: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    metadata: Meta,
    report: Body,
}

fn scanner_text(s: &Scanner) -> Option<String> {
    match (s.name.is_empty(), s.version.is_empty()) {
        (true, _) => None,
        (false, true) => Some(s.name.clone()),
        (false, false) => Some(format!("{} {}", s.name, s.version)),
    }
}

fn time(text: Option<&str>) -> Result<Option<SystemTime>, String> {
    text.filter(|t| !t.is_empty())
        .map(|t| {
            t.parse::<jiff::Timestamp>()
                .map_err(|e| e.to_string())
                .and_then(|ts| SystemTime::try_from(ts).map_err(|e| e.to_string()))
                .map_err(|e| format!("updateTimestamp {t:?}: {e}"))
        })
        .transpose()
}

fn summary_of(item: Item) -> Result<ReportSummary, String> {
    let r = item.report;
    let image = ImageRef::from_parts(
        &r.registry.server,
        &r.artifact.repository,
        Some(&r.artifact.tag),
        Some(&r.artifact.digest),
    )
    .ok_or_else(|| "the report names no repository".to_owned())?;
    Ok(ReportSummary {
        key: ReportKey {
            namespace: item.metadata.namespace,
            name: item.metadata.name,
        },
        image,
        counts: VulnCounts {
            critical: r.summary.critical_count,
            high: r.summary.high_count,
            medium: r.summary.medium_count,
            low: r.summary.low_count,
            unknown: r.summary.unknown_count,
        },
        scanned: time(r.update_timestamp.as_deref())?,
        scanner: scanner_text(&r.scanner),
    })
}

/// Reads a `VulnerabilityReportList` body into summaries, sorted by namespace and name (rule A7).
/// A report that does not read is named in the second list, never dropped silently or counted as
/// clean; a body that is not a list at all is an error.
///
/// # Errors
///
/// [`WireError::Shape`] when the body is not a list.
pub fn parse_summaries(body: &str) -> Result<(Vec<ReportSummary>, Vec<String>), WireError> {
    let list: List<'_> = serde_json::from_str(body).map_err(|e| WireError::Shape(e.to_string()))?;
    let mut reports = Vec::new();
    let mut unreadable = Vec::new();
    for raw in list.items {
        match serde_json::from_str::<Item>(raw.get()) {
            Ok(item) => {
                let name = format!("{}/{}", item.metadata.namespace, item.metadata.name);
                match summary_of(item) {
                    Ok(summary) => reports.push(summary),
                    Err(why) => unreadable.push(format!("{name}: {why}")),
                }
            }
            Err(e) => unreadable.push(format!("a report: {e}")),
        }
    }
    reports.sort_by(|a, b| a.key.cmp(&b.key));
    Ok((reports, unreadable))
}

/// One Critical or High finding of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VulnFinding {
    /// `vulnerabilityID`.
    pub id: String,
    /// `severity`: Critical or High (the others are counted, not listed).
    pub severity: VulnSeverity,
    /// `resource`: the package.
    pub package: String,
    /// `installedVersion`.
    pub installed: String,
    /// `fixedVersion`; `None` when the report has none ("No fix available").
    pub fixed: Option<String>,
}

/// A full report, read when it is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportDetail {
    /// The report object.
    pub key: ReportKey,
    /// The scanner and version.
    pub scanner: Option<String>,
    /// When it was scanned.
    pub scanned: Option<SystemTime>,
    /// The report's own counts.
    pub counts: VulnCounts,
    /// Critical then High findings, by severity then id.
    pub findings: Vec<VulnFinding>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vuln {
    #[serde(rename = "vulnerabilityID")]
    id: String,
    #[serde(default)]
    resource: String,
    #[serde(default)]
    installed_version: String,
    #[serde(default)]
    fixed_version: String,
    severity: String,
}

#[derive(Deserialize)]
struct FullBody {
    #[serde(default)]
    vulnerabilities: Vec<Vuln>,
}

#[derive(Deserialize)]
struct Full {
    report: FullBody,
}

/// Reads one `VulnerabilityReport` body.
///
/// # Errors
///
/// [`WireError`] when the body is not a report or a finding has a severity the CRD does not list.
pub fn parse_report(body: &str) -> Result<ReportDetail, WireError> {
    let item: Item = serde_json::from_str(body).map_err(|e| WireError::Shape(e.to_string()))?;
    let full: Full = serde_json::from_str(body).map_err(|e| WireError::Shape(e.to_string()))?;
    let summary = summary_of(item).map_err(WireError::Shape)?;
    let mut findings = Vec::new();
    for v in full.report.vulnerabilities {
        let severity = VulnSeverity::parse(&v.severity)
            .ok_or_else(|| WireError::VulnSeverity(v.severity.clone()))?;
        if matches!(severity, VulnSeverity::Critical | VulnSeverity::High) {
            findings.push(VulnFinding {
                id: v.id,
                severity,
                package: v.resource,
                installed: v.installed_version,
                fixed: Some(v.fixed_version).filter(|f| !f.is_empty()),
            });
        }
    }
    findings.sort_by(|a, b| (a.severity, &a.id).cmp(&(b.severity, &b.id)));
    Ok(ReportDetail {
        key: summary.key,
        scanner: summary.scanner,
        scanned: summary.scanned,
        counts: summary.counts,
        findings,
    })
}

#[cfg(test)]
mod tests;
