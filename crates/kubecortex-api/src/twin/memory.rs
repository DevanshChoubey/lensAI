//! Memory operations (rules A1, D7): facts need a source, text the user types or imports passes the
//! masking list and a hit is refused (not stored), Forget leaves a tombstone with the key only.

use super::data::TwinData;
use crate::assistant::mask_lines;
use kubecortex_core::{
    ActivityKind, ContextId, Fact, FactHow, IncidentId, MemoryKey, Runbook, Subject, Tombstone,
    TwinError,
};
use std::time::SystemTime;

/// The longest runbook the twin keeps.
pub(crate) const MAX_RUNBOOK_BYTES: usize = 64 * 1024;
const MAX_FACT_CHARS: usize = 2_000;
const MAX_TITLE_CHARS: usize = 200;

fn refused(reason: &str) -> TwinError {
    TwinError::Refused {
        reason: reason.to_owned(),
    }
}

/// Whether `text` holds something the masking list would mask or withhold. The list is a
/// heuristic and says so on screen; a hit is refused with the reason, never stored (rule D7).
pub(crate) fn has_secret(text: &str) -> bool {
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let masked = mask_lines(&lines);
    masked.withheld > 0 || masked.lines != lines
}

fn refuse_secret(text: &str, what: &str) -> Result<(), TwinError> {
    if has_secret(text) {
        return Err(refused(&format!(
            "{what} looks like it holds a credential (a token, password, key or URL with a \
             password). Memory never stores one. Remove it and add it again."
        )));
    }
    Ok(())
}

fn next_id(data: &mut TwinData) -> u64 {
    let id = data.next_item;
    data.next_item += 1;
    id
}

pub(crate) fn add_fact(
    data: &mut TwinData,
    now: SystemTime,
    context: &ContextId,
    text: &str,
) -> Result<Fact, TwinError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(refused("a fact needs text"));
    }
    if text.chars().count() > MAX_FACT_CHARS {
        return Err(refused("a fact is at most 2000 characters"));
    }
    refuse_secret(text, "The fact")?;
    let fact = Fact {
        id: next_id(data),
        context: context.clone(),
        text: text.to_owned(),
        source: "you".to_owned(),
        how: FactHow::YouToldIt,
        added: now,
    };
    data.memory.facts.push(fact.clone());
    data.note(
        now,
        Subject::Local,
        ActivityKind::Noted,
        context,
        None,
        "Added a fact to Memory.",
    );
    Ok(fact)
}

pub(crate) fn import_runbook(
    data: &mut TwinData,
    now: SystemTime,
    context: &ContextId,
    title: &str,
    source_label: &str,
    text: &str,
) -> Result<Runbook, TwinError> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
        return Err(refused("a runbook needs a title of at most 200 characters"));
    }
    if text.trim().is_empty() {
        return Err(refused("the runbook is empty"));
    }
    if text.len() > MAX_RUNBOOK_BYTES {
        return Err(refused("a runbook is at most 64 KiB"));
    }
    refuse_secret(text, "The runbook")?;
    refuse_secret(title, "The title")?;
    let ask_first = text
        .lines()
        .any(|l| l.trim_start().to_lowercase().starts_with("ask first"));
    let runbook = Runbook {
        id: next_id(data),
        context: context.clone(),
        title: title.to_owned(),
        source_label: source_label.trim().chars().take(MAX_TITLE_CHARS).collect(),
        text: text.to_owned(),
        ask_first,
        read_at: now,
        used_by: Vec::new(),
    };
    data.memory.runbooks.push(runbook.clone());
    data.note(
        now,
        Subject::Local,
        ActivityKind::Noted,
        context,
        None,
        "Imported a runbook into Memory.",
    );
    Ok(runbook)
}

/// "Remember outcome": a fact built by the engine from an incident, kept only because the user
/// pressed the button (AI proposes, the human confirms). Needs a diagnosis to rest on.
pub(crate) fn remember_outcome(
    data: &mut TwinData,
    now: SystemTime,
    incident: IncidentId,
) -> Result<Fact, TwinError> {
    let found = data
        .incidents
        .get(&incident)
        .ok_or(TwinError::UnknownIncident(incident))?;
    if found.diagnosis.is_none() {
        return Err(refused("there is no diagnosis to remember yet"));
    }
    let (context, code, text) = (
        found.context.clone(),
        found.code.clone(),
        format!("{}: {}", found.code, found.title),
    );
    refuse_secret(&text, "The outcome")?;
    let fact = Fact {
        id: next_id(data),
        context: context.clone(),
        text,
        source: code,
        how: FactHow::Confirmed,
        added: now,
    };
    data.memory.facts.push(fact.clone());
    data.note(
        now,
        Subject::Local,
        ActivityKind::Noted,
        &context,
        Some(incident),
        "Remembered the outcome.",
    );
    Ok(fact)
}

fn key_text(key: &MemoryKey) -> String {
    match key {
        MemoryKey::Baseline(text) => text.clone(),
        MemoryKey::Fact(id) => format!("fact:{id}"),
        MemoryKey::Runbook(id) => format!("runbook:{id}"),
    }
}

/// Forget: removes the item and leaves a tombstone with the key only, never the text.
pub(crate) fn forget(
    data: &mut TwinData,
    now: SystemTime,
    key: &MemoryKey,
) -> Result<(), TwinError> {
    let context = match key {
        MemoryKey::Baseline(text) => {
            let at = data
                .memory
                .baselines
                .iter()
                .position(|b| b.key() == MemoryKey::Baseline(text.clone()))
                .ok_or_else(|| refused("no such baseline"))?;
            data.memory.baselines.remove(at).context
        }
        MemoryKey::Fact(id) => {
            let at = data
                .memory
                .facts
                .iter()
                .position(|f| f.id == *id)
                .ok_or_else(|| refused("no such fact"))?;
            data.memory.facts.remove(at).context
        }
        MemoryKey::Runbook(id) => {
            let at = data
                .memory
                .runbooks
                .iter()
                .position(|r| r.id == *id)
                .ok_or_else(|| refused("no such runbook"))?;
            data.memory.runbooks.remove(at).context
        }
    };
    data.memory.tombstones.push(Tombstone {
        key: key_text(key),
        at: now,
    });
    data.note(
        now,
        Subject::Local,
        ActivityKind::Noted,
        &context,
        None,
        "Forgot an item from Memory.",
    );
    Ok(())
}

fn baseline_mut<'a>(
    data: &'a mut TwinData,
    key: &MemoryKey,
) -> Result<&'a mut kubecortex_core::Baseline, TwinError> {
    data.memory
        .baselines
        .iter_mut()
        .find(|b| b.key() == *key)
        .ok_or_else(|| refused("no such baseline"))
}

/// Edit: saves the user's range as "edited by you" and stops the engine updating it.
pub(crate) fn edit_baseline(
    data: &mut TwinData,
    now: SystemTime,
    key: &MemoryKey,
    low: i64,
    high: i64,
) -> Result<(), TwinError> {
    if low < 0 || high < low {
        return Err(refused(
            "a baseline is a range of counts, low at most high, not below 0",
        ));
    }
    let baseline = baseline_mut(data, key)?;
    baseline.low = low;
    baseline.high = high;
    baseline.edited_by_you = true;
    baseline.updated = now;
    let context = baseline.context.clone();
    data.note(
        now,
        Subject::Local,
        ActivityKind::Noted,
        &context,
        None,
        "Edited a baseline.",
    );
    Ok(())
}

/// Reset: the engine updates the baseline again from its next readings.
pub(crate) fn reset_baseline(
    data: &mut TwinData,
    now: SystemTime,
    key: &MemoryKey,
) -> Result<(), TwinError> {
    let baseline = baseline_mut(data, key)?;
    baseline.edited_by_you = false;
    let context = baseline.context.clone();
    data.note(
        now,
        Subject::Local,
        ActivityKind::Noted,
        &context,
        None,
        "Reset a baseline to engine updates.",
    );
    Ok(())
}

/// Whether Forget left a tombstone for this reading, so the engine must not learn it again.
#[allow(dead_code, reason = "used by the baseline learner (task D8)")]
pub(crate) fn is_forgotten(data: &TwinData, key: &MemoryKey) -> bool {
    let text = key_text(key);
    data.memory.tombstones.iter().any(|t| t.key == text)
}
