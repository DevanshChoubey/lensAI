//! Vulnerabilities (Wave 40, area 3): Trivy Operator's `VulnerabilityReport` summaries joined to
//! the images of running containers. The CRD's schema is recorded in [`super::vulns_wire`].
//!
//! Only images of running containers are rows. An image without a matching report is a row that
//! says "no report", never zero findings (rule A1). A report older than [`STALE_AFTER`] is stale:
//! 24 hours, the operator's default re-scan interval (plan, Decisions, 2026-12-12).

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime};

/// A report older than this is stale: Trivy Operator re-scans every 24 hours by default
/// (`OPERATOR_SCANNER_REPORT_TTL`, observed 2026-12-12 on the Trivy Operator configuration page,
/// pending a live check), and the plan fixes the threshold at 24 h.
pub const STALE_AFTER: Duration = Duration::from_hours(24);

/// A report's age as a screen words it: minutes under an hour, whole hours (rounded) under 48
/// hours, then whole days. Integer arithmetic only (rule A8).
#[must_use]
pub fn age_words(age: Duration) -> String {
    let secs = age.as_secs();
    if secs < 3_600 {
        format!("{} min", secs / 60)
    } else if secs < 48 * 3_600 {
        format!("{} h", (secs + 1_800) / 3_600)
    } else {
        format!("{} d", secs / 86_400)
    }
}

/// A finding's severity, as the CRD's `severity` enum spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VulnSeverity {
    /// `CRITICAL`.
    Critical,
    /// `HIGH`.
    High,
    /// `MEDIUM`.
    Medium,
    /// `LOW`.
    Low,
    /// `UNKNOWN`.
    Unknown,
}

impl VulnSeverity {
    /// Reads the CRD's spelling; any other text is `None` (the report is then Unsupported).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "CRITICAL" => Some(Self::Critical),
            "HIGH" => Some(Self::High),
            "MEDIUM" => Some(Self::Medium),
            "LOW" => Some(Self::Low),
            "UNKNOWN" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// An image reference split and normalised so a pod's `image` and a report's artifact compare.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageRef {
    /// The registry host, `docker.io` for Docker Hub.
    pub registry: String,
    /// The repository path (`library/nginx` for a bare `nginx`).
    pub repository: String,
    /// The tag; `latest` when neither a tag nor a digest is written.
    pub tag: Option<String>,
    /// The `sha256:` digest when the reference has one.
    pub digest: Option<String>,
}

impl ImageRef {
    /// Splits a reference the way the container image reference grammar reads it (derived from
    /// the distribution reference rules: the first path part is a registry only when it holds a
    /// `.` or `:` or is `localhost`; Docker Hub is `docker.io`, with `library/` for one-part
    /// names). `None` for text that cannot be an image reference.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() || text.chars().any(char::is_whitespace) {
            return None;
        }
        let (name, digest) = match text.split_once('@') {
            Some((n, d)) => (n, Some(d.to_owned())),
            None => (text, None),
        };
        let (path, tag) = match name.rsplit_once(':') {
            Some((p, t)) if !t.contains('/') => (p, Some(t.to_owned())),
            _ => (name, None),
        };
        let (registry, repository) = match path.split_once('/') {
            Some((first, rest))
                if first.contains('.') || first.contains(':') || first == "localhost" =>
            {
                (first.to_owned(), rest.to_owned())
            }
            _ => ("docker.io".to_owned(), path.to_owned()),
        };
        Self::from_parts(&registry, &repository, tag.as_deref(), digest.as_deref())
    }

    /// From the parts a report writes (`registry.server`, `artifact.repository`, `artifact.tag`,
    /// `artifact.digest`). An empty registry is Docker Hub.
    #[must_use]
    pub fn from_parts(
        registry: &str,
        repository: &str,
        tag: Option<&str>,
        digest: Option<&str>,
    ) -> Option<Self> {
        if repository.is_empty() {
            return None;
        }
        let registry = match registry {
            "" | "index.docker.io" | "registry-1.docker.io" | "docker.io" => "docker.io",
            other => other,
        };
        let repository = if registry == "docker.io" && !repository.contains('/') {
            format!("library/{repository}")
        } else {
            repository.to_owned()
        };
        let tag = tag.filter(|t| !t.is_empty()).map(str::to_owned);
        let digest = digest.filter(|d| !d.is_empty()).map(str::to_owned);
        let tag = if tag.is_none() && digest.is_none() {
            Some("latest".to_owned())
        } else {
            tag
        };
        Some(Self {
            registry: registry.to_owned(),
            repository,
            tag,
            digest,
        })
    }

    /// The reference as a screen shows it: without the registry's host when it is the first path
    /// part, as `name:tag`.
    #[must_use]
    pub fn short(&self) -> String {
        let name = self
            .repository
            .rsplit('/')
            .next()
            .unwrap_or(&self.repository);
        match (&self.tag, &self.digest) {
            (Some(t), _) => format!("{name}:{t}"),
            (None, Some(d)) => format!("{name}@{d}"),
            (None, None) => name.to_owned(),
        }
    }

    /// The full reference, `registry/repository:tag`.
    #[must_use]
    pub fn full(&self) -> String {
        let mut out = format!("{}/{}", self.registry, self.repository);
        if let Some(t) = &self.tag {
            out.push(':');
            out.push_str(t);
        }
        if let Some(d) = &self.digest {
            out.push('@');
            out.push_str(d);
        }
        out
    }

    /// Whether a report for `report` covers this image: same registry, repository and tag, or the
    /// same digest when both have one.
    #[must_use]
    pub fn matches(&self, report: &Self) -> bool {
        if let (Some(a), Some(b)) = (&self.digest, &report.digest) {
            return a == b;
        }
        self.registry == report.registry
            && self.repository == report.repository
            && self.tag.is_some()
            && self.tag == report.tag
    }
}

/// The finding counts of one report (`report.summary`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VulnCounts {
    /// `criticalCount`.
    pub critical: u64,
    /// `highCount`.
    pub high: u64,
    /// `mediumCount`.
    pub medium: u64,
    /// `lowCount`.
    pub low: u64,
    /// `unknownCount`.
    pub unknown: u64,
}

/// A workload by kind and name (a Deployment, `StatefulSet`, `DaemonSet`, `CronJob`, Job or Pod).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkloadName {
    /// The kind.
    pub kind: String,
    /// The namespace.
    pub namespace: String,
    /// The name.
    pub name: String,
}

/// Which report object: its namespace and name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReportKey {
    /// The namespace.
    pub namespace: String,
    /// The `VulnerabilityReport`'s name.
    pub name: String,
}

/// One report's summary: no findings list (that is read when the report is opened).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportSummary {
    /// The report object.
    pub key: ReportKey,
    /// The image it scanned.
    pub image: ImageRef,
    /// The counts.
    pub counts: VulnCounts,
    /// `report.updateTimestamp`: when it was scanned. `None` when the report has none, in which
    /// case its age is unknown, not zero.
    pub scanned: Option<SystemTime>,
    /// Scanner name and version, e.g. `Trivy 0.58.0`.
    pub scanner: Option<String>,
}

/// One running container, reduced to what the join needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningContainer {
    /// The workload that owns its pod (resolved through owner references, never by name); a bare
    /// pod is its own workload with kind `Pod`.
    pub workload: WorkloadName,
    /// The image as the pod spec writes it.
    pub image: String,
    /// The digest the runtime resolved it to (`status.imageID`), when it says.
    pub digest: Option<String>,
}

/// What the Vulnerabilities read returned (rule A1: each outcome is its own state).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VulnRead {
    /// The CRD is not served: Trivy Operator is not installed.
    NotInstalled {
        /// The CRD looked for.
        crd: String,
    },
    /// The CRD is there but the reports cannot be read.
    NotReadable {
        /// Why.
        reason: String,
    },
    /// The reports, and the running containers to join them to.
    Reports {
        /// One summary per report.
        reports: Vec<ReportSummary>,
        /// The containers running now.
        running: Vec<RunningContainer>,
        /// Reports the app could not read, one line each (partial, never dropped silently).
        unreadable: Vec<String>,
    },
}

/// One image of a running container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VulnImageRow {
    /// The image as shown (`name:tag`).
    pub short: String,
    /// The full reference.
    pub full: String,
    /// The report used, `None` when the image has none.
    pub report: Option<ReportKey>,
    /// The counts; `None` when there is no report (never zeros).
    pub counts: Option<VulnCounts>,
    /// The workloads running it, sorted.
    pub workloads: Vec<WorkloadName>,
    /// How long ago it was scanned; `None` when there is no report or no scan time.
    pub age: Option<Duration>,
    /// Older than [`STALE_AFTER`].
    pub stale: bool,
    /// Scanner text of the report.
    pub scanner: Option<String>,
}

/// The screen's content: rows and the counts above them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VulnOverview {
    /// One row per image of a running container, sorted by name.
    pub rows: Vec<VulnImageRow>,
    /// Images with no report.
    pub no_report: usize,
    /// Rows whose report is stale.
    pub stale: usize,
    /// Critical findings across rows that have a report.
    pub critical: u64,
    /// High findings across rows that have a report.
    pub high: u64,
    /// Images with a report.
    pub with_report: usize,
    /// Reports that could not be read, one line each.
    pub unreadable: Vec<String>,
    /// The scanner text of the newest report (for the one-line summary).
    pub scanner: Option<String>,
}

/// One image being joined: its reference, the digests running containers resolved it to, and
/// the workloads running it.
struct Seen {
    image: ImageRef,
    digests: BTreeSet<String>,
    workloads: Vec<WorkloadName>,
}

impl Seen {
    /// Whether `report` describes what runs. A report that names a digest is compared by digest
    /// whenever the runtime told us one (a moved tag must not borrow an old image's report);
    /// otherwise by registry, repository and tag.
    fn covered_by(&self, report: &ReportSummary) -> bool {
        match (&report.image.digest, self.digests.is_empty()) {
            (Some(d), false) => self.digests.contains(d),
            (Some(_) | None, _) => self.image.matches(&report.image),
        }
    }
}

/// Joins reports to running images. For an image with several reports (one per workload that
/// runs it) the newest is used, because an older one describes an older database; a report with
/// no scan time loses to one with a time.
#[must_use]
pub fn vulnerability_overview(
    reports: &[ReportSummary],
    running: &[RunningContainer],
    unreadable: &[String],
    now: SystemTime,
) -> VulnOverview {
    let mut images: BTreeMap<String, Seen> = BTreeMap::new();
    for c in running {
        let parsed = ImageRef::parse(&c.image);
        let key = parsed
            .as_ref()
            .map_or_else(|| c.image.clone(), ImageRef::full);
        let entry = images.entry(key).or_insert_with(|| Seen {
            image: parsed.unwrap_or_else(|| ImageRef {
                registry: String::new(),
                repository: c.image.clone(),
                tag: None,
                digest: None,
            }),
            digests: BTreeSet::new(),
            workloads: Vec::new(),
        });
        if let Some(d) = &c.digest {
            entry.digests.insert(d.clone());
        }
        if !entry.workloads.contains(&c.workload) {
            entry.workloads.push(c.workload.clone());
        }
    }
    let mut rows = Vec::new();
    for (_, mut seen) in images {
        seen.workloads.sort();
        let newest = reports
            .iter()
            .filter(|r| seen.covered_by(r))
            .max_by_key(|r| r.scanned);
        let age = newest
            .and_then(|r| r.scanned)
            .and_then(|at| now.duration_since(at).ok());
        rows.push(VulnImageRow {
            short: seen.image.short(),
            full: seen.image.full(),
            report: newest.map(|r| r.key.clone()),
            counts: newest.map(|r| r.counts),
            workloads: seen.workloads,
            age,
            stale: age.is_some_and(|a| a > STALE_AFTER),
            scanner: newest.and_then(|r| r.scanner.clone()),
        });
    }
    rows.sort_by(|a, b| a.full.cmp(&b.full));
    let total = |pick: fn(&VulnCounts) -> u64| {
        rows.iter()
            .filter_map(|r| r.counts.as_ref())
            .fold(0_u64, |n, c| n.saturating_add(pick(c)))
    };
    VulnOverview {
        no_report: rows.iter().filter(|r| r.counts.is_none()).count(),
        stale: rows.iter().filter(|r| r.stale).count(),
        critical: total(|c| c.critical),
        high: total(|c| c.high),
        with_report: rows.iter().filter(|r| r.counts.is_some()).count(),
        scanner: rows.iter().find_map(|r| r.scanner.clone()),
        unreadable: unreadable.to_vec(),
        rows,
    }
}

#[cfg(test)]
mod tests;
