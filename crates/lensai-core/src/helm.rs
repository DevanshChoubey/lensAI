//! Helm releases (Wave 6): the rows read from Helm's storage Secrets, the history, the diff, the
//! reasons write actions are off, and how a rollback or uninstall ended.
//!
//! Nothing here holds a chart value or a rendered manifest (rule D7). A diff line is a line of a
//! rendered manifest that the engine has already screened: a Secret object carries key names
//! only, and a line whose name looks sensitive is [`ManifestLineKind::Redacted`] with no value.
//! `Debug` of the detail, the diff and the outcome prints names, revisions and counts only.

use crate::{ActionRisk, ContextId, ObjectDetails, QueryError, Tone};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::SystemTime;

/// A Helm release status (Helm's strings). `Other` keeps a status a later Helm adds visible
/// instead of folding it into another one (rule A3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReleaseStatus {
    /// `unknown`.
    Unknown,
    /// `deployed`.
    Deployed,
    /// `uninstalled` (kept by `--keep-history`).
    Uninstalled,
    /// `superseded`: an older revision.
    Superseded,
    /// `failed`.
    Failed,
    /// `uninstalling`.
    Uninstalling,
    /// `pending-install`.
    PendingInstall,
    /// `pending-upgrade`.
    PendingUpgrade,
    /// `pending-rollback`.
    PendingRollback,
    /// A status this build does not know, as Helm wrote it.
    Other(String),
}

impl ReleaseStatus {
    /// Reads Helm's status string.
    pub fn from_helm(text: &str) -> Self {
        match text {
            "unknown" => Self::Unknown,
            "deployed" => Self::Deployed,
            "uninstalled" => Self::Uninstalled,
            "superseded" => Self::Superseded,
            "failed" => Self::Failed,
            "uninstalling" => Self::Uninstalling,
            "pending-install" => Self::PendingInstall,
            "pending-upgrade" => Self::PendingUpgrade,
            "pending-rollback" => Self::PendingRollback,
            other => Self::Other(other.to_owned()),
        }
    }

    /// Helm's word for it, as the mock shows it.
    pub fn label(&self) -> &str {
        match self {
            Self::Unknown => "unknown",
            Self::Deployed => "deployed",
            Self::Uninstalled => "uninstalled",
            Self::Superseded => "superseded",
            Self::Failed => "failed",
            Self::Uninstalling => "uninstalling",
            Self::PendingInstall => "pending-install",
            Self::PendingUpgrade => "pending-upgrade",
            Self::PendingRollback => "pending-rollback",
            Self::Other(text) => text,
        }
    }

    /// Whether another operation may be running on the release: the three `pending-*` statuses
    /// and `uninstalling`. Write actions are off for these (the mock's "release pending-upgrade").
    pub fn is_pending(&self) -> bool {
        match self {
            Self::PendingInstall
            | Self::PendingUpgrade
            | Self::PendingRollback
            | Self::Uninstalling => true,
            Self::Unknown
            | Self::Deployed
            | Self::Uninstalled
            | Self::Superseded
            | Self::Failed
            | Self::Other(_) => false,
        }
    }

    /// The colour of the status pill (rule C5).
    pub fn tone(&self) -> Tone {
        match self {
            Self::Deployed => Tone::Ok,
            Self::Superseded | Self::Uninstalled => Tone::Idle,
            Self::Failed => Tone::Bad,
            Self::Unknown
            | Self::Uninstalling
            | Self::PendingInstall
            | Self::PendingUpgrade
            | Self::PendingRollback
            | Self::Other(_) => Tone::Warn,
        }
    }
}

/// The name of the Secret Helm stores one revision in: `sh.helm.release.v1.NAME.vN`.
pub fn release_secret_name(name: &str, revision: i64) -> String {
    format!("sh.helm.release.v1.{name}.v{revision}")
}

/// One release: where it is and which context. The identity every Helm call is aimed at.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ReleaseRef {
    /// The context the release is in.
    pub context: ContextId,
    /// The release's namespace.
    pub namespace: String,
    /// The release's name.
    pub name: String,
}

impl fmt::Display for ReleaseRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "release {} in {} on {}",
            self.name, self.namespace, self.context
        )
    }
}

/// One row of the Helm releases list: the newest revision of a release. A field Helm did not
/// store is `None`, never `""` or zero (rule A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseRow {
    /// The release's name.
    pub name: String,
    /// The release's namespace.
    pub namespace: String,
    /// The newest revision.
    pub revision: i64,
    /// Its status.
    pub status: ReleaseStatus,
    /// The chart's name, for example `payments-gateway`.
    pub chart: Option<String>,
    /// The chart's version, for example `7.0.0`.
    pub chart_version: Option<String>,
    /// The app version the chart declares.
    pub app_version: Option<String>,
    /// When this revision was last deployed.
    pub updated: Option<SystemTime>,
    /// How many pods of the release's workloads (Deployments, `StatefulSets` and `DaemonSets` named
    /// in its manifest) are not ready, for the list's "pods failing" badge. `None` when the
    /// engine could not read it (no manifest, no access to the workloads, a workload that is not
    /// there): never `Some(0)` for a number nobody read (rule A1). Helm's storage holds no pod
    /// status, so this is the live status joined to the manifest.
    pub pods_failing: Option<u32>,
}

impl ReleaseRow {
    /// The Secret this revision is stored in.
    pub fn secret_name(&self) -> String {
        release_secret_name(&self.name, self.revision)
    }

    /// The chart as the list shows it: `name-version`, or what Helm stored of it.
    pub fn chart_label(&self) -> Option<String> {
        match (&self.chart, &self.chart_version) {
            (Some(chart), Some(version)) => Some(format!("{chart}-{version}")),
            (Some(chart), None) => Some(chart.clone()),
            (None, Some(version)) => Some(version.clone()),
            (None, None) => None,
        }
    }
}

/// A release Secret that did not decode. Listed from its name, never dropped (rule A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreadableRelease {
    /// The release's namespace.
    pub namespace: String,
    /// The release's name, from the Secret's name.
    pub name: String,
    /// The revision, from the Secret's name, when it parsed.
    pub revision: Option<i64>,
    /// Why it could not be read, without any of its content (rule D7).
    pub reason: String,
}

/// The releases of a scope.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReleaseList {
    /// The readable releases, sorted by (namespace, name) (rule A7).
    pub rows: Vec<ReleaseRow>,
    /// Releases whose newest Secret did not decode, sorted the same way.
    pub unreadable: Vec<UnreadableRelease>,
}

/// One revision in a release's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionEntry {
    /// The revision number.
    pub revision: i64,
    /// Whether its Secret decoded. When `false`, every other field is `None`.
    pub readable: bool,
    /// Its status.
    pub status: Option<ReleaseStatus>,
    /// The chart version it deployed.
    pub chart_version: Option<String>,
    /// When it was deployed.
    pub updated: Option<SystemTime>,
    /// Helm's description, for example `Upgrade complete` or `Rollback to 14`.
    pub description: Option<String>,
}

/// One release with its history and notes. No values and no manifest (rule D7).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseDetail {
    /// The newest revision's row.
    pub row: ReleaseRow,
    /// Every stored revision, newest first.
    pub history: Vec<RevisionEntry>,
    /// The chart's notes of the newest revision. Shown openly; never logged or sent on.
    pub notes: String,
    /// What else Helm stores of the newest revision, as a pane's sections: the chart's metadata,
    /// the dates and the labels, never the values or the manifest. It serves panes only.
    pub details: ObjectDetails,
}

impl fmt::Debug for ReleaseDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReleaseDetail")
            .field("name", &self.row.name)
            .field("revision", &self.row.revision)
            .field("revisions", &self.history.len())
            .field("notes_bytes", &self.notes.len())
            .finish()
    }
}

impl ReleaseDetail {
    /// The revision Roll back goes to by default: the newest readable revision below the
    /// current one that is deployed or superseded. `None` is `HelmBlock::NoEarlierRevision`.
    pub fn previous_revision(&self) -> Option<i64> {
        self.history
            .iter()
            .filter(|entry| entry.revision < self.row.revision)
            .find(|entry| {
                entry.readable
                    && matches!(
                        entry.status,
                        Some(ReleaseStatus::Deployed | ReleaseStatus::Superseded)
                    )
            })
            .map(|entry| entry.revision)
    }

    /// Why the history row of `to` cannot be a rollback target, or `None` when it can: it must
    /// be stored, readable, not the current revision, and neither failed nor pending.
    pub fn rollback_refusal(&self, to: i64) -> Option<String> {
        let Some(entry) = self.history.iter().find(|entry| entry.revision == to) else {
            return Some(format!(
                "revision {to} is not in the stored history (Helm keeps 10 revisions by default)"
            ));
        };
        if to == self.row.revision {
            return Some(format!("revision {to} is the current revision"));
        }
        let Some(status) = (if entry.readable {
            entry.status.as_ref()
        } else {
            None
        }) else {
            return Some(format!(
                "revision {to} could not be read, so its chart and status are unknown"
            ));
        };
        match status {
            ReleaseStatus::Failed => Some(format!("revision {to} failed, so it was not applied")),
            pending if pending.is_pending() => {
                Some(format!("revision {to} is {}", pending.label()))
            }
            ReleaseStatus::Unknown
            | ReleaseStatus::Deployed
            | ReleaseStatus::Uninstalled
            | ReleaseStatus::Superseded
            | ReleaseStatus::Uninstalling
            | ReleaseStatus::PendingInstall
            | ReleaseStatus::PendingUpgrade
            | ReleaseStatus::PendingRollback
            | ReleaseStatus::Other(_) => None,
        }
    }

    /// The name of the Secret of the history row `revision`.
    pub fn secret_name(&self, revision: i64) -> String {
        release_secret_name(&self.row.name, revision)
    }
}

/// How an object differs between two revisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeKind {
    /// Only in the newer revision.
    Added,
    /// Only in the older revision.
    Removed,
    /// In both, with different content.
    Changed,
    /// In both, the same.
    Unchanged,
}

/// How a line of a rendered manifest relates to the two revisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ManifestLineKind {
    /// In both revisions.
    Same,
    /// Only in the newer revision.
    Added,
    /// Only in the older revision.
    Removed,
    /// A value whose name looks sensitive changed; the text says so and holds no value.
    Redacted,
}

/// One screened line of a changed object (not [`crate::DiffLine`], which is the YAML editor's).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestLine {
    /// How it relates to the two revisions.
    pub kind: ManifestLineKind,
    /// The line, or for `Redacted` the sentence "changed, value not shown".
    pub text: String,
}

/// What the diff shows of one object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeBody {
    /// Screened lines of the object.
    Lines(Vec<ManifestLine>),
    /// A Secret: key names only. Values are compared in memory and never emitted.
    SecretKeys {
        /// Keys only in the newer revision, sorted.
        added: Vec<String>,
        /// Keys only in the older revision, sorted.
        removed: Vec<String>,
        /// Keys in both whose value differs, sorted.
        changed: Vec<String>,
    },
    /// Nothing to show (an added, removed or unchanged object with no body).
    None,
}

/// One object of the diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectChange {
    /// The object's kind, for example `Deployment`.
    pub kind: String,
    /// Its namespace, `None` for a cluster-scoped object.
    pub namespace: Option<String>,
    /// Its name.
    pub name: String,
    /// How it differs.
    pub change: ChangeKind,
    /// What to show of it.
    pub body: ChangeBody,
}

/// The rendered manifests of two revisions compared, newest against the one before.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseDiff {
    /// The older revision.
    pub from: i64,
    /// The newer revision.
    pub to: i64,
    /// The objects, sorted by (kind, namespace, name) (rule A7).
    pub objects: Vec<ObjectChange>,
}

impl fmt::Debug for ReleaseDiff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReleaseDiff")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("objects", &self.objects.len())
            .finish()
    }
}

impl ReleaseDiff {
    /// The mock's heading: `# rendered manifests, revision 14 to 15`.
    pub fn heading(&self) -> String {
        format!(
            "# rendered manifests, revision {} to {}",
            self.from, self.to
        )
    }
}

/// An object a Helm operation touches, named for the confirmation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ObjectKey {
    /// The kind, for example `Deployment`.
    pub kind: String,
    /// The namespace, `None` for a cluster-scoped object.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
}

/// Why write actions on a release are off (the reason is words, built in `lensai-api`, A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HelmBlock {
    /// The release is in a pending status: nothing runs and nothing is guessed.
    Pending(ReleaseStatus),
    /// No usable `helm` on PATH.
    NoHelm {
        /// What to install, for example "Install Helm 3 or 4", naming the version found when
        /// one was.
        install_hint: String,
    },
    /// The release has no readable earlier revision to roll back to.
    NoEarlierRevision,
}

/// A button the Helm detail draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HelmButton {
    /// Upgrade (drawn disabled in Wave 6).
    Upgrade,
    /// Roll back.
    Rollback,
    /// Uninstall.
    Uninstall,
}

impl HelmBlock {
    /// Whether this block turns `button` off. `NoEarlierRevision` is the rollback's alone.
    pub fn disables(&self, button: HelmButton) -> bool {
        match self {
            Self::Pending(_) | Self::NoHelm { .. } => true,
            Self::NoEarlierRevision => match button {
                HelmButton::Rollback => true,
                HelmButton::Upgrade | HelmButton::Uninstall => false,
            },
        }
    }

    /// The reason, as the hover text and the notice say it. The Secret a pending release names
    /// is [`release_secret_name`] of the row, which the screen already has.
    pub fn reason(&self) -> String {
        match self {
            Self::Pending(status) => format!(
                "This release is {}. lensAI waits while a release is pending, because it \
                 cannot tell whether the earlier operation is still running. Helm itself would \
                 accept a rollback or an uninstall now (only an upgrade is refused), so lensAI \
                 is being more careful than Helm. Check that no operation is still running (a \
                 deploy job, for example) before you act outside lensAI. Upgrade, roll back \
                 and uninstall are off until the release is no longer pending. lensAI will not \
                 change it.",
                status.label()
            ),
            Self::NoHelm { install_hint } => format!(
                "Rolling back and uninstalling run the helm program. {install_hint} \
                 (helm.sh/docs/intro/install), then check again. Reading releases, values and \
                 history does not need it."
            ),
            Self::NoEarlierRevision => {
                "This release has no earlier revision to roll back to.".to_owned()
            }
        }
    }
}

/// What the user asked Helm to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HelmOp {
    /// `helm rollback NAME to`.
    Rollback {
        /// The revision whose content comes back.
        to: i64,
    },
    /// `helm uninstall NAME`.
    Uninstall,
}

impl HelmOp {
    /// Both are destructive (rule A4): a rollback replaces live objects and an uninstall deletes
    /// them and the stored revisions. This is A4 and the mock, not lensai's own mark.
    pub fn risk(self) -> ActionRisk {
        match self {
            Self::Rollback { .. } | Self::Uninstall => ActionRisk::Destructive,
        }
    }

    /// The verb for the dialog's title.
    pub fn verb(self) -> &'static str {
        match self {
            Self::Rollback { .. } => "Roll back release",
            Self::Uninstall => "Uninstall release",
        }
    }
}

/// What a confirmed operation would change, worked out from the stored manifests (the Helm dry
/// run only proves Helm would accept it; it prints no diff).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanChanges {
    /// A rollback: the objects that differ between the current revision and `to`.
    Rollback {
        /// Objects added, removed or changed, sorted.
        changed: Vec<ObjectKey>,
        /// How many objects are the same in both.
        unchanged: u32,
    },
    /// An uninstall: what Helm deletes and what stays.
    Uninstall {
        /// Objects of the current revision's manifest that Helm deletes, sorted.
        objects: Vec<ObjectKey>,
        /// Objects marked `helm.sh/resource-policy: keep`, which stay, sorted.
        kept: Vec<ObjectKey>,
        /// How many revisions are stored, all removed with the release.
        revisions: u32,
    },
}

/// The release moved between the dialog and the run (rule A5): nothing ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelmConflict {
    /// The revision the user confirmed.
    pub bound: i64,
    /// The revision it is at now.
    pub now: i64,
}

/// How a confirmed rollback or uninstall ended (rules A4, A5).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HelmOutcome {
    /// Helm ran and the release read again shows the effect.
    Done {
        /// The revision a rollback created; `None` for an uninstall.
        new_revision: Option<i64>,
        /// What happened, in words for the user.
        summary: String,
    },
    /// The release moved: nothing ran and nothing was retried against the newer revision.
    Conflict(HelmConflict),
    /// The gate refused before any call: context switched, dry run not accepted, name not typed.
    Cancelled {
        /// Why.
        reason: String,
    },
    /// Helm failed, or the release read again does not show the effect. Never reported as done.
    Failed {
        /// What failed. The message can quote Helm's own text: shown once, never logged.
        error: Box<QueryError>,
        /// The release read again, so the screen shows what it is now; `None` when it is gone
        /// or could not be read.
        release_now: Option<Box<ReleaseRow>>,
    },
}

impl fmt::Debug for HelmOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Done { new_revision, .. } => f
                .debug_struct("Done")
                .field("new_revision", new_revision)
                .finish_non_exhaustive(),
            Self::Conflict(conflict) => f.debug_tuple("Conflict").field(conflict).finish(),
            Self::Cancelled { .. } => f.debug_struct("Cancelled").finish_non_exhaustive(),
            Self::Failed { error, release_now } => f
                .debug_struct("Failed")
                .field("kind", &error.kind)
                .field("message_bytes", &error.message.len())
                .field("release_now", &release_now.as_ref().map(|row| row.revision))
                .finish(),
        }
    }
}

/// What `helm version --short` found on PATH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelmInfo {
    /// Where the binary is.
    pub path: String,
    /// The major version: 3 and 4 are supported.
    pub major: u8,
    /// The version string, for example `v3.19.0`.
    pub version: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn row(revision: i64, status: ReleaseStatus) -> ReleaseRow {
        ReleaseRow {
            name: "payments-gateway".to_owned(),
            namespace: "payments".to_owned(),
            revision,
            status,
            chart: Some("payments-gateway".to_owned()),
            chart_version: Some("7.0.0".to_owned()),
            app_version: Some("7.0.0".to_owned()),
            updated: Some(UNIX_EPOCH),
            pods_failing: None,
        }
    }

    fn entry(revision: i64, status: Option<ReleaseStatus>) -> RevisionEntry {
        RevisionEntry {
            revision,
            readable: status.is_some(),
            status,
            chart_version: None,
            updated: None,
            description: None,
        }
    }

    fn detail() -> ReleaseDetail {
        ReleaseDetail {
            row: row(15, ReleaseStatus::Deployed),
            history: vec![
                entry(15, Some(ReleaseStatus::Deployed)),
                entry(14, Some(ReleaseStatus::Superseded)),
                entry(13, Some(ReleaseStatus::Failed)),
                entry(12, None),
            ],
            notes: "Gateway 7.0.0 is installed.".to_owned(),
            details: ObjectDetails::default(),
        }
    }

    #[test]
    fn pending_statuses_are_the_three_pending_and_uninstalling() {
        // provenance: derived from the Helm status list (helm.sh/docs, release status values,
        // read 2026-11-29) and the wave plan: is_pending is true for pending-install,
        // pending-upgrade, pending-rollback and uninstalling, and for no other status.
        let pending = [
            "pending-install",
            "pending-upgrade",
            "pending-rollback",
            "uninstalling",
        ];
        for text in pending {
            assert!(ReleaseStatus::from_helm(text).is_pending(), "{text}");
        }
        for text in [
            "deployed",
            "failed",
            "superseded",
            "uninstalled",
            "unknown",
            "x",
        ] {
            assert!(!ReleaseStatus::from_helm(text).is_pending(), "{text}");
        }
    }

    #[test]
    fn an_unknown_status_survives_as_other_with_its_words() {
        // provenance: derived from rule A3 (closed enum with an explicit Other).
        let status = ReleaseStatus::from_helm("pending-reboot");
        assert_eq!(status, ReleaseStatus::Other("pending-reboot".to_owned()));
        assert_eq!(status.label(), "pending-reboot");
        assert_eq!(ReleaseStatus::from_helm("deployed").label(), "deployed");
    }

    #[test]
    fn the_revision_secret_is_named_as_helm_names_it() {
        // provenance: derived from the mock (design/mock/index.html, helmDetail): the pending
        // notice names `sh.helm.release.v1.NAME.vN`.
        assert_eq!(
            release_secret_name("ledger-sync", 3),
            "sh.helm.release.v1.ledger-sync.v3"
        );
        assert_eq!(
            row(15, ReleaseStatus::Deployed).secret_name(),
            "sh.helm.release.v1.payments-gateway.v15"
        );
    }

    #[test]
    fn the_default_rollback_target_skips_failed_and_unreadable_revisions() {
        // provenance: mock helmView: prevRow is the first row after the newest that is
        // superseded or deployed. History 15 deployed, 14 superseded: 14.
        assert_eq!(detail().previous_revision(), Some(14));
        let mut only_bad = detail();
        only_bad.history.retain(|e| e.revision != 14);
        assert_eq!(only_bad.previous_revision(), None);
    }

    #[test]
    fn rollback_refusals_follow_the_mock_history_buttons() {
        // provenance: mock helmDetail disables Roll back for the current revision, a failed
        // one and a pending one, and for an unreadable one (a disabled button).
        let d = detail();
        assert_eq!(d.rollback_refusal(14), None);
        assert!(
            d.rollback_refusal(15)
                .is_some_and(|r| r.contains("current"))
        );
        assert!(d.rollback_refusal(13).is_some_and(|r| r.contains("failed")));
        assert!(
            d.rollback_refusal(12)
                .is_some_and(|r| r.contains("could not be read"))
        );
        assert!(
            d.rollback_refusal(2)
                .is_some_and(|r| r.contains("not in the stored history"))
        );
    }

    #[test]
    fn a_block_disables_the_buttons_the_mock_disables() {
        // provenance: mock helmDetail: pending and no helm disable Upgrade, Roll back and
        // Uninstall; "no earlier revision" disables Roll back only.
        for block in [
            HelmBlock::Pending(ReleaseStatus::PendingUpgrade),
            HelmBlock::NoHelm {
                install_hint: "Install Helm 3 or 4".to_owned(),
            },
        ] {
            for button in [
                HelmButton::Upgrade,
                HelmButton::Rollback,
                HelmButton::Uninstall,
            ] {
                assert!(block.disables(button));
            }
        }
        let none = HelmBlock::NoEarlierRevision;
        assert!(none.disables(HelmButton::Rollback));
        assert!(!none.disables(HelmButton::Uninstall));
        assert!(!none.disables(HelmButton::Upgrade));
    }

    #[test]
    fn rollback_and_uninstall_are_destructive() {
        // provenance: derived from rule A4 (docs/engineering-rules.md: rollback, uninstall).
        assert_eq!(HelmOp::Rollback { to: 14 }.risk(), ActionRisk::Destructive);
        assert_eq!(HelmOp::Uninstall.risk(), ActionRisk::Destructive);
    }

    #[test]
    fn debug_of_detail_diff_and_outcome_holds_no_text_from_the_cluster() {
        // provenance: derived from rule D7: notes, diff lines and Helm's message are shown on
        // screen once and never reach Debug.
        let mut d = detail();
        d.notes = "NOTE-SENTINEL-1".to_owned();
        let diff = ReleaseDiff {
            from: 14,
            to: 15,
            objects: vec![ObjectChange {
                kind: "Deployment".to_owned(),
                namespace: Some("payments".to_owned()),
                name: "payments-gateway".to_owned(),
                change: ChangeKind::Changed,
                body: ChangeBody::Lines(vec![ManifestLine {
                    kind: ManifestLineKind::Added,
                    text: "LINE-SENTINEL-2".to_owned(),
                }]),
            }],
        };
        let outcome = HelmOutcome::Failed {
            error: Box::new(QueryError {
                kind: crate::QueryErrorKind::Other,
                target: crate::Target {
                    context: ContextId("staging-eu".to_owned()),
                    namespace: Some("payments".to_owned()),
                    kind: "HelmRelease".to_owned(),
                    name: Some("payments-gateway".to_owned()),
                },
                message: "admission webhook SENTINEL-3 denied".to_owned(),
            }),
            release_now: None,
        };
        let done = HelmOutcome::Done {
            new_revision: Some(16),
            summary: "SUMMARY-SENTINEL-4".to_owned(),
        };
        let text = format!("{d:?} {diff:?} {outcome:?} {done:?}");
        for sentinel in ["SENTINEL-1", "SENTINEL-2", "SENTINEL-3", "SENTINEL-4"] {
            assert!(!text.contains(sentinel), "{sentinel} leaked into {text}");
        }
        assert!(text.contains("payments-gateway"));
    }

    #[test]
    fn the_chart_label_is_what_helm_stored_and_never_empty_text() {
        // provenance: derived from the plan: a field Helm did not store is None, not "".
        let mut r = row(1, ReleaseStatus::Deployed);
        assert_eq!(r.chart_label().as_deref(), Some("payments-gateway-7.0.0"));
        r.chart = None;
        r.chart_version = None;
        assert_eq!(r.chart_label(), None);
    }
}
