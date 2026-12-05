//! The view-side copy of a log stream: rows in arrival order, bounded to the stream's capacity
//! (rule D2), with a marker row wherever the stream dropped lines (rule D3).
//!
//! The ring in `kubecortex-api` is the source; this copy is what the view filters and draws, so a frame
//! costs the new lines only. Row ids count up from 0 and never repeat, so a paused view can say
//! "everything before id N" while lines keep arriving and old ones leave.

use super::filter::{Filter, LevelHit};
use super::look::{Look, Shown};
use kubecortex_core::LogLine;
use std::collections::VecDeque;
use std::sync::Arc;

/// One row of the list.
#[derive(Debug, Clone)]
pub(super) enum Row {
    /// A log line with the level hint read from it, and how it is drawn where that is not as it
    /// came (`level` is then a place in that text).
    Line {
        line: Arc<LogLine>,
        level: Option<LevelHit>,
        shown: Option<Box<Shown>>,
    },
    /// The stream dropped this many lines here because the view fell behind.
    Dropped(u64),
}

impl Row {
    /// The text it draws.
    pub(super) fn text(&self) -> &str {
        match self {
            Self::Line {
                shown: Some(shown), ..
            } => &shown.text,
            Self::Line { line, .. } => &line.text,
            Self::Dropped(_) => "",
        }
    }

    /// The JSON line a click opens.
    pub(super) fn json(&self) -> Option<&str> {
        match self {
            Self::Line {
                shown: Some(shown),
                line,
                ..
            } if shown.json => Some(&line.text),
            Self::Line { .. } | Self::Dropped(_) => None,
        }
    }

    /// Whether `filter` lets it through: a JSON line by what is shown or by what it is.
    fn passes(&self, filter: &Filter, look: &Look) -> bool {
        let Self::Line { line, level, .. } = self else {
            return true;
        };
        let level = level.as_ref().map(|hit| hit.level);
        look.keeps(line) && (filter.keeps(&line.text, level) || filter.keeps(self.text(), level))
    }
}

/// The rows, which of them pass the filter, and the counts the header states.
#[derive(Debug)]
pub(super) struct Buffer {
    look: Look,
    rows: VecDeque<Row>,
    /// The id of `rows[0]`; the row at index `i` has id `first_id + i`.
    first_id: u64,
    /// Ids of the rows that pass the filter, ascending. Markers always pass.
    visible: VecDeque<u64>,
    capacity: usize,
    /// The `seq` of the last line taken from the stream; the next pull asks for lines after it.
    last_seq: u64,
    /// Line rows held (markers excluded).
    lines: usize,
    /// Line rows held that pass the filter.
    visible_lines: usize,
    /// Lines the stream dropped before this view read them, in total.
    dropped: u64,
    /// Lines this view held and let go because it holds at most `capacity`.
    trimmed: u64,
}

impl Buffer {
    /// An empty buffer holding at most `capacity` lines (at least one).
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            look: Look::default(),
            rows: VecDeque::new(),
            first_id: 0,
            visible: VecDeque::new(),
            capacity: capacity.max(1),
            last_seq: 0,
            lines: 0,
            visible_lines: 0,
            dropped: 0,
            trimmed: 0,
        }
    }

    /// The `seq` to pass to `LogStream::lines_after`.
    pub(super) fn last_seq(&self) -> u64 {
        self.last_seq
    }

    /// The id the next row gets.
    pub(super) fn next_id(&self) -> u64 {
        self.first_id + self.rows.len() as u64
    }

    /// Line rows held.
    pub(super) fn line_count(&self) -> usize {
        self.lines
    }

    /// Line rows held that the filter hides.
    pub(super) fn hidden(&self) -> usize {
        self.lines.saturating_sub(self.visible_lines)
    }

    /// Lines the stream dropped before the view read them.
    pub(super) fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Lines the view let go to stay within its capacity.
    pub(super) fn trimmed(&self) -> u64 {
        self.trimmed
    }

    /// Adds what `lines_after(last_seq)` returned: a marker for `dropped` lines when it is above
    /// zero, then the lines. Rows past the capacity leave from the front.
    pub(super) fn ingest(&mut self, lines: &[Arc<LogLine>], dropped: u64, filter: &Filter) {
        if dropped > 0 {
            self.dropped = self.dropped.saturating_add(dropped);
            self.push(Row::Dropped(dropped), true);
            self.last_seq = self.last_seq.saturating_add(dropped);
        }
        for line in lines {
            let (shown, level) = self.look.of(line);
            let row = Row::Line {
                line: Arc::clone(line),
                level,
                shown,
            };
            self.last_seq = line.seq;
            let keep = row.passes(filter, &self.look);
            self.push(row, keep);
        }
        self.trim();
    }

    fn push(&mut self, row: Row, keep: bool) {
        let id = self.next_id();
        if matches!(row, Row::Line { .. }) {
            self.lines += 1;
            if keep {
                self.visible_lines += 1;
            }
        }
        if keep {
            self.visible.push_back(id);
        }
        self.rows.push_back(row);
    }

    /// Lets the oldest rows go until at most `capacity` lines are held.
    fn trim(&mut self) {
        while self.lines > self.capacity {
            let Some(row) = self.rows.pop_front() else {
                break;
            };
            let id = self.first_id;
            self.first_id += 1;
            if let Row::Line { .. } = row {
                self.lines -= 1;
                self.trimmed += 1;
                if self.visible.front() == Some(&id) {
                    self.visible_lines = self.visible_lines.saturating_sub(1);
                }
            }
            if self.visible.front() == Some(&id) {
                self.visible.pop_front();
            }
        }
    }

    /// What the lines are drawn with.
    pub(super) fn look(&self) -> &Look {
        &self.look
    }

    /// Draws every line again with `look`.
    pub(super) fn set_look(&mut self, look: Look, filter: &Filter) {
        self.look = look;
        for row in &mut self.rows {
            if let Row::Line { line, level, shown } = row {
                (*shown, *level) = self.look.of(line);
            }
        }
        self.refilter(filter);
    }

    /// The id of the `index`-th visible row: it stays the row's own while others come and go.
    pub(super) fn visible_id(&self, index: usize) -> Option<u64> {
        self.visible.get(index).copied()
    }

    /// Where the row `id` is among the visible ones.
    pub(super) fn visible_index(&self, id: u64) -> Option<usize> {
        self.visible.binary_search(&id).ok()
    }

    /// Works out again which rows pass `filter` (it changed). Markers always pass.
    pub(super) fn refilter(&mut self, filter: &Filter) {
        self.visible.clear();
        self.visible_lines = 0;
        for (index, row) in self.rows.iter().enumerate() {
            if row.passes(filter, &self.look) {
                self.visible.push_back(self.first_id + index as u64);
                if matches!(row, Row::Line { .. }) {
                    self.visible_lines += 1;
                }
            }
        }
    }

    /// How many visible rows come before id `limit` (all of them when `limit` is `None`).
    pub(super) fn visible_len(&self, limit: Option<u64>) -> usize {
        match limit {
            None => self.visible.len(),
            Some(limit) => self.visible.partition_point(|id| *id < limit),
        }
    }

    /// The `index`-th visible row.
    pub(super) fn visible_row(&self, index: usize) -> Option<&Row> {
        let id = *self.visible.get(index)?;
        let at = usize::try_from(id.checked_sub(self.first_id)?).ok()?;
        self.rows.get(at)
    }

    /// Whether any marker row is held.
    pub(super) fn has_marker(&self) -> bool {
        self.rows.iter().any(|r| matches!(r, Row::Dropped(_)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(range: std::ops::RangeInclusive<u64>) -> Vec<Arc<LogLine>> {
        range
            .map(|seq| {
                Arc::new(LogLine {
                    seq,
                    text: format!("INFO line {seq}"),
                    from: None,
                })
            })
            .collect()
    }

    fn texts(b: &Buffer, limit: Option<u64>) -> Vec<String> {
        (0..b.visible_len(limit))
            .filter_map(|i| b.visible_row(i))
            .map(|row| match row {
                Row::Line { line, .. } => line.text.clone(),
                Row::Dropped(n) => format!("dropped {n}"),
            })
            .collect()
    }

    // provenance: derived from the contract of `LogStream::lines_after` (kubecortex-api `logs.rs`, doc
    // comment): `dropped` counts lines after `seq` that left before the first line returned. A
    // view that had drawn up to seq 3 and is then given lines 7..=8 with dropped = 3 lost 4, 5, 6.
    #[test]
    fn a_marker_sits_where_the_stream_dropped_lines() {
        let f = Filter::new();
        let mut b = Buffer::new(100);
        b.ingest(&lines(1..=3), 0, &f);
        assert_eq!(b.last_seq(), 3);
        b.ingest(&lines(7..=8), 3, &f);
        assert_eq!(
            texts(&b, None),
            [
                "INFO line 1",
                "INFO line 2",
                "INFO line 3",
                "dropped 3",
                "INFO line 7",
                "INFO line 8"
            ]
        );
        assert_eq!((b.dropped(), b.last_seq(), b.line_count()), (3, 8, 5));
        assert!(b.has_marker());
    }

    #[test]
    fn the_buffer_holds_at_most_its_capacity_and_counts_what_left() {
        let f = Filter::new();
        let mut b = Buffer::new(3);
        b.ingest(&lines(1..=5), 0, &f);
        assert_eq!(
            texts(&b, None),
            ["INFO line 3", "INFO line 4", "INFO line 5"]
        );
        assert_eq!((b.line_count(), b.trimmed()), (3, 2));
        // The visible-line count stays in step with what is held.
        assert_eq!(b.hidden(), 0);
    }

    #[test]
    fn a_filter_hides_lines_counts_them_and_keeps_markers() {
        let mut f = Filter::new();
        let mut b = Buffer::new(100);
        b.ingest(&lines(1..=4), 0, &f);
        b.ingest(&lines(9..=9), 4, &f);
        f.set_text("line 9").unwrap();
        b.refilter(&f);
        assert_eq!(texts(&b, None), ["dropped 4", "INFO line 9"]);
        assert_eq!(b.hidden(), 4);
        // New lines are tested against the filter as they arrive.
        b.ingest(&lines(10..=10), 0, &f);
        assert_eq!(b.hidden(), 5);
        f.set_text("").unwrap();
        b.refilter(&f);
        assert_eq!(b.hidden(), 0);
    }

    #[test]
    fn trimming_keeps_the_hidden_count_right() {
        let mut f = Filter::new();
        f.set_text("line 2").unwrap();
        let mut b = Buffer::new(2);
        b.ingest(&lines(1..=2), 0, &f);
        assert_eq!(b.hidden(), 1);
        // Line 1 (hidden) leaves, then line 2 (visible) leaves.
        b.ingest(&lines(3..=4), 0, &f);
        assert_eq!((b.line_count(), b.hidden()), (2, 2));
        assert_eq!(texts(&b, None), Vec::<String>::new());
    }

    #[test]
    fn a_limit_shows_only_rows_before_it() {
        let f = Filter::new();
        let mut b = Buffer::new(100);
        b.ingest(&lines(1..=3), 0, &f);
        let paused_at = b.next_id();
        b.ingest(&lines(4..=6), 0, &f);
        assert_eq!(texts(&b, Some(paused_at)).len(), 3);
        assert_eq!(texts(&b, None).len(), 6);
    }

    #[test]
    fn a_marker_with_no_lines_after_it_still_moves_the_cursor() {
        let f = Filter::new();
        let mut b = Buffer::new(10);
        b.ingest(&[], 5, &f);
        assert_eq!((b.last_seq(), b.dropped()), (5, 5));
    }
}
