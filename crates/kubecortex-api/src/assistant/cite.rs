//! Citations (rules A1, A2): which reads an answer rests on, and what is stale.
//!
//! The model writes `[s1]` or `[s1, s2]` after a claim. The engine, not the model, decides what
//! that means: a claim is sourced only when every id in its marker is in this turn's
//! [`ReadLog`]; any other sentence is shown as unsourced. The freshness on the answer is worked
//! out here from the reads that were cited, never from the model's words.

use kubecortex_core::{
    Answer, AnswerBlock, Freshness, ResultScope, Source, SourceId, SourceKind, SourceTarget,
};
use std::time::SystemTime;

/// The reads one turn made, in order. Ids are made here, from 1, and are unique within the turn.
#[derive(Debug, Default, Clone)]
pub struct ReadLog {
    sources: Vec<Source>,
}

impl ReadLog {
    /// Records a read and returns the source it is cited as.
    pub fn push(
        &mut self,
        kind: SourceKind,
        target: SourceTarget,
        label: String,
        freshness: Freshness,
        scope: ResultScope,
        read_at: SystemTime,
    ) -> Source {
        let n = u32::try_from(self.sources.len()).unwrap_or(u32::MAX);
        let source = Source {
            id: SourceId(n.saturating_add(1)),
            kind,
            target,
            label,
            freshness,
            scope,
            read_at,
        };
        self.sources.push(source.clone());
        source
    }

    /// The source with `id`, if this turn read it.
    pub fn get(&self, id: SourceId) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == id)
    }

    /// Every read, in order.
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }
}

/// A `[s1]` or `[s1, s2]` group at the start of `rest`: the ids and the length consumed.
fn marker(rest: &str) -> Option<(Vec<SourceId>, usize)> {
    let inner_end = rest.strip_prefix('[').and_then(|r| r.find(']'))?;
    let inner = rest.get(1..=inner_end)?;
    let mut ids = Vec::new();
    for part in inner.split(',') {
        let digits = part.trim().strip_prefix('s')?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        ids.push(SourceId(digits.parse().ok()?));
    }
    Some((ids, inner_end.saturating_add(2)))
}

const NOT_ESTABLISHED: &str = "not established";

fn is_not_established(line: &str) -> bool {
    let plain = line.trim_start_matches(['*', '_', ' ']);
    plain
        .get(..NOT_ESTABLISHED.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(NOT_ESTABLISHED))
}

fn flush(blocks: &mut Vec<AnswerBlock>, log: &ReadLog, text: &mut String, ids: &mut Vec<SourceId>) {
    let clean = text.trim().to_owned();
    text.clear();
    let found = std::mem::take(ids);
    if clean.is_empty() {
        return;
    }
    if !found.is_empty() && found.iter().all(|id| log.get(*id).is_some()) {
        let mut sources = found;
        sources.sort();
        sources.dedup();
        blocks.push(AnswerBlock::Claim {
            text: clean,
            sources,
        });
    } else {
        blocks.push(AnswerBlock::Unsourced { text: clean });
    }
}

/// Splits `reply` into blocks. A claim runs up to and including a marker group; text after the
/// last marker on a line, and any line without a marker, is [`AnswerBlock::Unsourced`]; a line
/// that starts "Not established" is [`AnswerBlock::NotEstablished`].
pub(crate) fn blocks_of(reply: &str, log: &ReadLog) -> Vec<AnswerBlock> {
    let mut blocks = Vec::new();
    for line in reply.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if is_not_established(line) {
            // The panel draws the "Not established:" heading, so the model's own is dropped.
            let plain = line.trim_start_matches(['*', '_', ' ']);
            let body = plain
                .get(NOT_ESTABLISHED.len()..)
                .unwrap_or_default()
                .trim_start_matches([':', '*', '_', '-', ' '])
                .trim_end();
            if !body.is_empty() {
                blocks.push(AnswerBlock::NotEstablished {
                    text: body.to_owned(),
                });
            }
            continue;
        }
        let mut text = String::new();
        let mut ids: Vec<SourceId> = Vec::new();
        let mut after_marker = false;
        let mut rest = line;
        while let Some(ch) = rest.chars().next() {
            if let Some((found, used)) = marker(rest) {
                text.truncate(text.trim_end().len());
                ids.extend(found);
                rest = rest.get(used..).unwrap_or_default();
                after_marker = true;
                continue;
            }
            if after_marker {
                // Punctuation right after a marker belongs to the claim it closes.
                if ch.is_ascii_punctuation() && ch != '[' {
                    text.push(ch);
                    rest = rest.get(ch.len_utf8()..).unwrap_or_default();
                    continue;
                }
                flush(&mut blocks, log, &mut text, &mut ids);
                after_marker = false;
            }
            text.push(ch);
            rest = rest.get(ch.len_utf8()..).unwrap_or_default();
        }
        flush(&mut blocks, log, &mut text, &mut ids);
    }
    blocks
}

/// The least fresh of the reads `blocks` cite, or `None` when nothing is cited.
pub(crate) fn oldest_cited(blocks: &[AnswerBlock], log: &ReadLog) -> Option<Freshness> {
    blocks
        .iter()
        .flat_map(|b| match b {
            AnswerBlock::Claim { sources, .. } => sources.clone(),
            AnswerBlock::Unsourced { .. } | AnswerBlock::NotEstablished { .. } => Vec::new(),
        })
        .filter_map(|id| log.get(id).map(|s| s.freshness))
        .reduce(Freshness::least_fresh)
}

/// The answer for a finished reply.
pub(crate) fn build_answer(
    reply: &str,
    log: &ReadLog,
    host: &str,
    sent_bytes: u64,
    cut_off: bool,
) -> Answer {
    let blocks = blocks_of(reply, log);
    Answer {
        oldest: oldest_cited(&blocks, log),
        blocks,
        reads: log.sources().to_vec(),
        sent_bytes,
        host: host.to_owned(),
        cut_off,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::ContextId;
    use std::time::{Duration, UNIX_EPOCH};

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secs)
    }

    fn log_of(fresh: &[Freshness]) -> ReadLog {
        let mut log = ReadLog::default();
        for f in fresh {
            log.push(
                SourceKind::Pods,
                SourceTarget::Context(ContextId("staging-eu".to_owned())),
                "Pods".to_owned(),
                *f,
                ResultScope::Complete,
                at(0),
            );
        }
        log
    }

    #[test]
    fn a_claim_is_sourced_only_when_every_id_was_read() {
        // provenance: derived from rule A1 and the module doc: `[s1, s2]` needs both reads.
        let log = log_of(&[Freshness::Live, Freshness::Live]);
        let blocks = blocks_of("Two pods crash [s1, s2]. A guess [s1, s7].", &log);
        assert_eq!(
            blocks,
            vec![
                AnswerBlock::Claim {
                    text: "Two pods crash.".to_owned(),
                    sources: vec![SourceId(1), SourceId(2)],
                },
                AnswerBlock::Unsourced {
                    text: "A guess.".to_owned()
                },
            ]
        );
    }

    #[test]
    fn text_without_a_marker_is_unsourced_and_not_established_is_its_own_block() {
        // provenance: derived from the mock's "Not established:" paragraph and rule A1.
        let log = log_of(&[Freshness::Live]);
        let blocks = blocks_of(
            "It is probably the network.\n**Not established:** why the kubelet stopped.",
            &log,
        );
        assert!(matches!(blocks[0], AnswerBlock::Unsourced { .. }));
        assert_eq!(
            blocks[1],
            AnswerBlock::NotEstablished {
                text: "why the kubelet stopped.".to_owned()
            }
        );
    }

    #[test]
    fn the_models_own_not_established_heading_is_stripped_so_the_panel_draws_it_once() {
        // provenance: derived from the mock's single "Not established:" lead on the paragraph
        // (the panel draws the heading; the block holds only what follows it) and rule A1: the
        // model's own heading, in any of its usual spellings, is not kept in the text.
        let log = log_of(&[Freshness::Live]);
        for reply in [
            "Not established: why it stopped.",
            "**Not established:** why it stopped.",
            "**Not established**: why it stopped.",
            "NOT ESTABLISHED - why it stopped.",
            "__Not established:__ why it stopped.",
        ] {
            assert_eq!(
                blocks_of(reply, &log),
                vec![AnswerBlock::NotEstablished {
                    text: "why it stopped.".to_owned()
                }],
                "{reply}"
            );
        }
        // A bare heading says nothing, so it makes no block.
        assert_eq!(blocks_of("**Not established:**", &log).len(), 0);
        // A later "not established" inside the text is the model's sentence and stays.
        assert_eq!(
            blocks_of(
                "Not established: that it is not established elsewhere.",
                &log
            ),
            vec![AnswerBlock::NotEstablished {
                text: "that it is not established elsewhere.".to_owned()
            }]
        );
    }

    #[test]
    fn a_model_cannot_invent_a_source_by_writing_an_id() {
        // provenance: derived from rule A1: id 0 and an id past the log are not sources.
        let log = log_of(&[Freshness::Live]);
        for reply in ["Fine [s0].", "Fine [s2].", "Fine [s].", "Fine [sx]."] {
            let blocks = blocks_of(reply, &log);
            assert!(
                blocks
                    .iter()
                    .all(|b| matches!(b, AnswerBlock::Unsourced { .. })),
                "{reply}: {blocks:?}"
            );
        }
    }

    #[test]
    fn oldest_is_the_least_fresh_cited_source_and_none_when_nothing_is_cited() {
        // provenance: derived from rule A2 and `Freshness::least_fresh`: stale beats snapshot
        // beats live; an uncited read does not count.
        let stale = Freshness::Stale { since: at(10) };
        let snap = Freshness::Snapshot { at: at(20) };
        let log = log_of(&[Freshness::Live, snap, stale]);
        let answer = build_answer("A [s1]. B [s2]. C [s3].", &log, "h", 0, false);
        assert_eq!(answer.oldest, Some(stale));
        assert_eq!(answer.stale_since(), Some(at(10)));
        let only_live = build_answer("A [s1].", &log, "h", 0, false);
        assert_eq!(only_live.oldest, Some(Freshness::Live));
        let none = build_answer("No claims here.", &log, "h", 0, false);
        assert_eq!(none.oldest, None);
        assert_eq!(none.reads.len(), 3);
    }
}
