//! Cost (Wave 40, area 3): `OpenCost`'s allocation figures as exact integers. Money is [`Cents`]
//! (rule A8); CPU is millicores and memory is bytes. A row whose figures are not usable is
//! [`CostRowValue::Unsupported`] and is left out of the total, never counted as $0.00.

use super::money::Cents;

/// The window asked of `OpenCost`. `OpenCost`'s `window` parameter accepts `24h`, `7d` and `30d`
/// (duration forms, documented on opencost.io/docs/integrations/api, read 2026-12-12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum CostWindow {
    /// The last 24 hours.
    Day,
    /// The last 7 days.
    #[default]
    Week,
    /// The last 30 days.
    Month,
}

impl CostWindow {
    /// Every window, shortest first.
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    /// The value of `OpenCost`'s `window` parameter.
    #[must_use]
    pub fn param(self) -> &'static str {
        match self {
            Self::Day => "24h",
            Self::Week => "7d",
            Self::Month => "30d",
        }
    }

    /// The short label of a segment.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "24 h",
            Self::Week => "7 days",
            Self::Month => "30 days",
        }
    }

    /// The window in words, for a sentence ("the last 7 days").
    #[must_use]
    pub fn phrase(self) -> &'static str {
        match self {
            Self::Day => "last 24 hours",
            Self::Week => "last 7 days",
            Self::Month => "last 30 days",
        }
    }
}

/// What the rows are grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum CostGroup {
    /// One row per namespace.
    #[default]
    Namespace,
    /// One row per controller (workload).
    Workload,
}

impl CostGroup {
    /// The value of `OpenCost`'s `aggregate` parameter. `controllerKind` and `controller` are
    /// aggregation properties of `OpenCost`'s allocation API (pending: read from its source, not
    /// from the docs page, which lists `namespace` and `controller` as examples).
    #[must_use]
    pub fn aggregate(self) -> &'static str {
        match self {
            Self::Namespace => "namespace",
            Self::Workload => "namespace,controllerKind,controller",
        }
    }
}

/// Where `OpenCost`'s API is: a Service reached through the API server's service proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCostService {
    /// The Service's namespace.
    pub namespace: String,
    /// The Service's name.
    pub service: String,
    /// The Service port (9003, `OpenCost`'s API port in the docs' examples).
    pub port: u16,
    /// `app.kubernetes.io/version` of the Service when it carries one (pending: `OpenCost` has no
    /// documented version endpoint, so this is the chart's label, not what the server says).
    pub version: Option<String>,
}

/// Whether the account may use `services/proxy` there, from a `SelfSubjectAccessReview`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyAccess {
    /// The review said denied: the 403 is a permission.
    Denied,
    /// The review said allowed although the proxy answered 403 (something else refused it).
    Allowed,
    /// Not asked, or the review itself failed: never treated as either.
    NotChecked,
}

/// The state of the cost source (rule A1: each failure is its own state).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CostSourceStatus {
    /// No Service labelled `app.kubernetes.io/name=opencost` was found.
    NotInstalled,
    /// The API server answered 403 for the service proxy.
    ProxyForbidden {
        /// The Service.
        service: OpenCostService,
        /// The API server's message.
        detail: String,
        /// What the access review said.
        review: ProxyAccess,
    },
    /// `OpenCost` answered, with no allocation for the window.
    NoData {
        /// The Service.
        service: OpenCostService,
    },
    /// `OpenCost` answered with allocations.
    Reachable {
        /// The Service.
        service: OpenCostService,
    },
    /// Something else went wrong reaching it (or its answer is not `OpenCost`'s).
    Unreachable {
        /// The Service, when one was found.
        service: Option<OpenCostService>,
        /// What failed.
        detail: String,
    },
}

/// Cost split into CPU, memory and storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostAmounts {
    /// `cpuCost`.
    pub cpu: Cents,
    /// `ramCost`.
    pub memory: Cents,
    /// `pvCost`.
    pub storage: Cents,
}

impl CostAmounts {
    /// CPU + memory + storage, or `None` when the sum does not fit.
    #[must_use]
    pub fn total(&self) -> Option<Cents> {
        self.cpu
            .checked_add(self.memory)
            .and_then(|c| c.checked_add(self.storage))
    }
}

/// Requested against used, window averages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostUsage {
    /// CPU requested, millicores.
    pub cpu_requested_millis: u64,
    /// CPU used, millicores.
    pub cpu_used_millis: u64,
    /// Memory requested, bytes.
    pub memory_requested_bytes: u64,
    /// Memory used, bytes.
    pub memory_used_bytes: u64,
}

/// CPU in cores to two decimals from millicores, rounded half up: `1380` is `1.38`, `4500` is `4.50`.
#[must_use]
pub fn cores_text(millis: u64) -> String {
    let hundredths = millis.saturating_add(5) / 10;
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

/// Memory in GiB to one decimal from bytes, rounded half up.
#[must_use]
pub fn gib_text(bytes: u64) -> String {
    const GIB: u128 = 1 << 30;
    let tenths = (u128::from(bytes) * 10 + GIB / 2) / GIB;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// How much of the request was used, in whole percent rounded down (the mock's
/// `floor(used * 100 / requested)`); `None` when nothing was requested (no share to state).
#[must_use]
pub fn used_percent(used: u64, requested: u64) -> Option<u64> {
    (requested > 0)
        .then(|| u64::try_from(u128::from(used) * 100 / u128::from(requested)).unwrap_or(u64::MAX))
}

/// One row's figures, or why there are none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CostRowValue {
    /// Every figure read.
    Known {
        /// The money.
        amounts: CostAmounts,
        /// The requests and use.
        usage: CostUsage,
    },
    /// A figure was not usable; the row has no cost and is not in the total.
    Unsupported {
        /// Which figure and why, e.g. `ramCost is not a finite number`.
        reason: String,
    },
}

/// One namespace or workload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostRow {
    /// The namespace or workload name.
    pub name: String,
    /// The namespace, for a workload row.
    pub namespace: Option<String>,
    /// The controller kind, for a workload row.
    pub kind: Option<String>,
    /// The figures.
    pub value: CostRowValue,
}

/// The totals above the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostTotals {
    /// The sum over rows with figures; `None` when it does not fit.
    pub total: Option<Cents>,
    /// Rows counted.
    pub counted: usize,
    /// Rows left out as Unsupported.
    pub unsupported: usize,
}

/// What one cost read returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostReply {
    /// How the source answered.
    pub source: CostSourceStatus,
    /// The window asked.
    pub window: CostWindow,
    /// The grouping asked.
    pub group: CostGroup,
    /// The rows, sorted by cost (most first), then name; Unsupported rows last. Empty unless the
    /// source is `Reachable`.
    pub rows: Vec<CostRow>,
}

impl CostReply {
    /// The total over rows with figures (Unsupported rows are not in it).
    #[must_use]
    pub fn totals(&self) -> CostTotals {
        let mut total = Some(Cents::new(0));
        let mut counted = 0;
        let mut unsupported = 0;
        for row in &self.rows {
            match &row.value {
                CostRowValue::Known { amounts, .. } => {
                    counted += 1;
                    total = total.and_then(|t| amounts.total().and_then(|a| t.checked_add(a)));
                }
                CostRowValue::Unsupported { .. } => unsupported += 1,
            }
        }
        CostTotals {
            total,
            counted,
            unsupported,
        }
    }

    /// Sorts rows: most expensive first, Unsupported last, ties by name (rule A7).
    pub fn sort_rows(rows: &mut [CostRow]) {
        rows.sort_by(|a, b| {
            let cost = |r: &CostRow| match &r.value {
                CostRowValue::Known { amounts, .. } => amounts.total().map(Cents::get),
                CostRowValue::Unsupported { .. } => None,
            };
            cost(b).cmp(&cost(a)).then_with(|| a.name.cmp(&b.name))
        });
    }
}

#[cfg(test)]
mod tests;
