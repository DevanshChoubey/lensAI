//! The parts of a stored release document this backend reads (rule D7).
//!
//! The struct names only what is needed. `config` and `chart.values` are not declared, so serde
//! parses past them without keeping them; the manifest and the notes are read only when the type
//! parameters ask for them (`String`), and are `IgnoredAny` otherwise. Field names are Helm's
//! json tags (`pkg/release/release.go` in Helm 3.19.0 and `pkg/release/v1/release.go` in Helm
//! 4.0.0, `info.go`, `chart/metadata.go`).

use kubecortex_core::ReleaseStatus;
use kubecortex_kube::k8s_openapi::serde_json;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

/// A release document. `M` is the manifest's type and `N` the notes'.
#[derive(Deserialize)]
pub(super) struct StoredDoc<M, N> {
    pub(super) name: Option<String>,
    pub(super) namespace: Option<String>,
    pub(super) version: Option<i64>,
    info: Option<Info<N>>,
    chart: Option<Chart>,
    pub(super) manifest: Option<M>,
}

#[derive(Deserialize)]
struct Info<N> {
    last_deployed: Option<String>,
    description: Option<String>,
    status: Option<String>,
    notes: Option<N>,
}

#[derive(Deserialize)]
struct Chart {
    metadata: Option<ChartMeta>,
}

#[derive(Deserialize)]
struct ChartMeta {
    name: Option<String>,
    version: Option<String>,
    #[serde(rename = "appVersion")]
    app_version: Option<String>,
}

impl<M, N> std::fmt::Debug for StoredDoc<M, N> {
    /// Names and the revision only: the document can hold notes and a manifest (rule D7).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredDoc")
            .field("name", &self.name)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// List and history reads: no manifest, no notes.
pub(super) type Summary = StoredDoc<IgnoredAny, IgnoredAny>;
/// The detail read: the notes too.
pub(super) type WithNotes = StoredDoc<IgnoredAny, String>;
/// The diff and plan reads: the manifest.
pub(super) type WithManifest = StoredDoc<String, IgnoredAny>;

fn non_empty(text: Option<&str>) -> Option<String> {
    text.filter(|t| !t.is_empty()).map(str::to_owned)
}

impl<M, N> StoredDoc<M, N> {
    /// Helm's status string, `None` when the document has none.
    pub(super) fn status(&self) -> Option<ReleaseStatus> {
        let text = self.info.as_ref()?.status.as_deref()?;
        (!text.is_empty()).then(|| ReleaseStatus::from_helm(text))
    }

    pub(super) fn chart_name(&self) -> Option<String> {
        non_empty(self.chart.as_ref()?.metadata.as_ref()?.name.as_deref())
    }

    pub(super) fn chart_version(&self) -> Option<String> {
        non_empty(self.chart.as_ref()?.metadata.as_ref()?.version.as_deref())
    }

    pub(super) fn app_version(&self) -> Option<String> {
        non_empty(
            self.chart
                .as_ref()?
                .metadata
                .as_ref()?
                .app_version
                .as_deref(),
        )
    }

    pub(super) fn last_deployed(&self) -> Option<&str> {
        self.info.as_ref()?.last_deployed.as_deref()
    }

    pub(super) fn description(&self) -> Option<String> {
        non_empty(self.info.as_ref()?.description.as_deref())
    }
}

impl<M> StoredDoc<M, String> {
    /// The chart's notes of this revision ("" when it has none).
    pub(super) fn take_notes(&mut self) -> String {
        self.info
            .as_mut()
            .and_then(|i| i.notes.take())
            .unwrap_or_default()
    }
}

/// What a pane shows of the chart and the revision: the dates and `Chart.yaml`. The notes, the
/// values, the templates and the manifest are not declared.
#[derive(Deserialize)]
pub(super) struct AboutDoc {
    pub(super) info: Option<AboutInfo>,
    pub(super) chart: Option<AboutChart>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct AboutInfo {
    first_deployed: Option<String>,
    last_deployed: Option<String>,
    deleted: Option<String>,
    description: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct AboutChart {
    pub(super) metadata: Option<serde_json::Value>,
}

/// The values document: only `config`, the values the user supplied.
#[derive(Deserialize)]
pub(super) struct ValuesDoc {
    pub(super) config: Option<serde_json::Value>,
}
