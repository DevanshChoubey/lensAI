//! The revisions of a release history that did not decode, counted by the engine so a screen
//! counts nothing itself (rule A1: "N of M stored revisions could not be read" is a fact about
//! Helm's storage, not about what a screen happened to draw).

use crate::ReleaseDetail;

/// The stored revisions of a release whose Secret did not decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadableRevisions {
    /// Their numbers, in the history's order (newest first).
    pub revisions: Vec<i64>,
    /// How many revisions Helm stored for the release, readable or not.
    pub stored: usize,
}

impl UnreadableRevisions {
    /// "2 of 5 stored revisions could not be read".
    pub fn title(&self) -> String {
        format!(
            "{} of {} stored revisions could not be read",
            self.revisions.len(),
            self.stored
        )
    }

    /// The numbers as the notice lists them: `12` or `12, 9`.
    pub fn numbers(&self) -> String {
        self.revisions
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl ReleaseDetail {
    /// The revisions that did not decode, or `None` when every stored revision did.
    pub fn unreadable_revisions(&self) -> Option<UnreadableRevisions> {
        let revisions: Vec<i64> = self
            .history
            .iter()
            .filter(|entry| !entry.readable)
            .map(|entry| entry.revision)
            .collect();
        if revisions.is_empty() {
            return None;
        }
        Some(UnreadableRevisions {
            revisions,
            stored: self.history.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReleaseRow, ReleaseStatus, RevisionEntry};

    fn entry(revision: i64, readable: bool) -> RevisionEntry {
        RevisionEntry {
            revision,
            readable,
            status: readable.then_some(ReleaseStatus::Superseded),
            chart_version: None,
            updated: None,
            description: None,
        }
    }

    fn detail(history: Vec<RevisionEntry>) -> ReleaseDetail {
        ReleaseDetail {
            row: ReleaseRow {
                name: "payments-gateway".to_owned(),
                namespace: "payments".to_owned(),
                revision: 15,
                status: ReleaseStatus::Deployed,
                chart: None,
                chart_version: None,
                app_version: None,
                updated: None,
                pods_failing: None,
            },
            history,
            notes: String::new(),
            details: crate::ObjectDetails::default(),
        }
    }

    #[test]
    fn the_mock_history_has_one_unreadable_revision_of_four() {
        // provenance: the mock's payments-gateway history (revisions 15, 14, 13 and 12, where
        // revision 12's Secret does not decode), design/mock/index.html read 2026-11-29: the
        // notice says "1 of 4 stored revisions could not be read" over revision 12.
        let d = detail(vec![
            entry(15, true),
            entry(14, true),
            entry(13, true),
            entry(12, false),
        ]);
        let u = d.unreadable_revisions().expect("one is unreadable");
        assert_eq!(u.revisions, [12]);
        assert_eq!(u.stored, 4);
        assert_eq!(u.title(), "1 of 4 stored revisions could not be read");
        assert_eq!(u.numbers(), "12");
    }

    #[test]
    fn several_are_listed_newest_first_and_none_is_none() {
        // derived: the count is the entries with `readable == false`, over every entry.
        let d = detail(vec![entry(9, false), entry(8, true), entry(7, false)]);
        let u = d.unreadable_revisions().expect("two are unreadable");
        assert_eq!(u.numbers(), "9, 7");
        assert_eq!(u.title(), "2 of 3 stored revisions could not be read");
        assert_eq!(detail(vec![entry(1, true)]).unreadable_revisions(), None);
        assert_eq!(detail(Vec::new()).unreadable_revisions(), None);
    }
}
