//! The reads one turn made, with the ids they are cited by.

use kubecortex_core::{Freshness, ResultScope, Source, SourceId, SourceKind, SourceTarget};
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
