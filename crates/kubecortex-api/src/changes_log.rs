//! The change recorder (Wave 37, the History tab): what this app saw an object do while it was
//! open, kept in memory. It diffs each object's `spec` and `status` between two reads, names the
//! field manager whose `managedFields` entry covers the changed paths, and keeps Warning events.
//! It records nothing before it started ("Spec and status changes before this are not known"), keeps
//! no Secret (they are never read), masks values whose path names a credential, and is bounded per
//! object and overall. Nothing here is persisted.

use crate::history_store::StoredChange;
use kubecortex_core::sre::{ChangeEvent, ChangeSource};
use kubecortex_core::{ContextId, ObjectRef, ResourceKind, SecretRow};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::time::SystemTime;

/// Most changes kept per object.
pub const PER_OBJECT: usize = 100;
/// Most objects remembered per context.
pub const MOST_OBJECTS: usize = 5000;
/// Longest value kept in a diff line, in characters.
const LONGEST: usize = 200;

/// The kinds whose changes are recorded: the ones the History tab is on.
pub const RECORDED_KINDS: [ResourceKind; 8] = [
    ResourceKind::Deployment,
    ResourceKind::StatefulSet,
    ResourceKind::DaemonSet,
    ResourceKind::Service,
    ResourceKind::Ingress,
    ResourceKind::ConfigMap,
    ResourceKind::PersistentVolumeClaim,
    ResourceKind::Pod,
];

/// What a recorded row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeKind {
    /// A change under `spec`.
    Spec,
    /// A change under `status`.
    Status,
    /// A Warning event about the object.
    Warning,
}

/// One changed field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    /// Where, with dots and `[name]` or `[index]` for lists.
    pub path: String,
    /// The value before; `None` when the field was added.
    pub before: Option<String>,
    /// The value after; `None` when the field was removed.
    pub after: Option<String>,
}

/// One row of an object's history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// When the app saw it (not when the cluster did it).
    pub at: SystemTime,
    /// What it is.
    pub kind: ChangeKind,
    /// One line.
    pub what: String,
    /// The changed fields; empty for a warning.
    pub diff: Vec<DiffLine>,
    /// The field manager that wrote the changed fields, `None` when no entry covers them.
    pub by: Option<String>,
}

/// An object's history: when recording began, and the rows, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    /// When the app began watching this context.
    pub started: SystemTime,
    /// The rows, newest first.
    pub rows: Vec<Recorded>,
    /// Why Warning events are missing, when the last read could not list them.
    pub events_note: Option<String>,
}

#[derive(Debug, Default)]
struct ContextLog {
    started: Option<SystemTime>,
    last: BTreeMap<ObjectRef, Value>,
    rows: BTreeMap<ObjectRef, VecDeque<Recorded>>,
    seen_events: std::collections::BTreeSet<String>,
    events_note: Option<String>,
    /// Each Secret's key names and value sizes at the last read; never a value (rule D7).
    last_secrets: BTreeMap<ObjectRef, BTreeMap<String, u64>>,
    /// Spec and status changes found since the last [`ChangeRecorder::take_fresh`].
    fresh: Vec<StoredChange>,
}

/// The recorder, for all contexts.
#[derive(Debug, Default)]
pub struct ChangeRecorder {
    contexts: BTreeMap<ContextId, ContextLog>,
}

fn secret_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    [
        "password",
        "passwd",
        "secret",
        "token",
        "apikey",
        "api_key",
        "credential",
        "private",
    ]
    .iter()
    .any(|w| p.contains(w))
}

fn show(v: &Value) -> String {
    let text = match v {
        Value::String(s) => s.clone(),
        other @ (Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::Array(_)
        | Value::Object(_)) => other.to_string(),
    };
    let mut out: String = text.chars().take(LONGEST).collect();
    if text.chars().count() > LONGEST {
        out.push_str("...");
    }
    out
}

fn segment(item: &Value, index: usize) -> String {
    item.get("name")
        .and_then(Value::as_str)
        .map_or_else(|| format!("[{index}]"), |n| format!("[{n}]"))
}

fn walk(path: &str, old: Option<&Value>, new: Option<&Value>, out: &mut Vec<DiffLine>) {
    match (old, new) {
        (None, None) => {}
        (Some(a), Some(b)) if a == b => {}
        (Some(Value::Object(a)), Some(Value::Object(b))) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let next = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                walk(&next, a.get(k), b.get(k), out);
            }
        }
        (Some(Value::Array(a)), Some(Value::Array(b))) => {
            for i in 0..a.len().max(b.len()) {
                let item = b.get(i).or_else(|| a.get(i));
                let seg = item.map_or_else(|| format!("[{i}]"), |it| segment(it, i));
                walk(&format!("{path}{seg}"), a.get(i), b.get(i), out);
            }
        }
        (a, b) => {
            // Bookkeeping times (`lastTransitionTime`, `lastProbeTime`) move without a change.
            let last = path.rsplit('.').next().unwrap_or("");
            if last.starts_with("last") && last.ends_with("Time") {
                return;
            }
            let hide = secret_path(path);
            let f =
                |v: Option<&Value>| v.map(|v| if hide { "(hidden)".to_owned() } else { show(v) });
            out.push(DiffLine {
                path: path.to_owned(),
                before: f(a),
                after: f(b),
            });
        }
    }
}

/// The changed fields of `spec` and `status` between two copies of an object.
pub fn diff(old: &Value, new: &Value) -> (Vec<DiffLine>, Vec<DiffLine>) {
    let (mut spec, mut status) = (Vec::new(), Vec::new());
    walk("spec", old.get("spec"), new.get("spec"), &mut spec);
    walk("status", old.get("status"), new.get("status"), &mut status);
    // A ConfigMap's keys are its spec; a value under a credential name is hidden by `walk`.
    walk("data", old.get("data"), new.get("data"), &mut spec);
    (spec, status)
}

fn covers(node: &Value, segs: &[&str]) -> bool {
    let Some(map) = node.as_object() else {
        return false;
    };
    if map.is_empty() {
        return true; // a leaf: this field is owned, and so is everything under it
    }
    let Some((first, rest)) = segs.split_first() else {
        return true; // the whole path was reached inside an owned subtree
    };
    let key = if let Some(name) = first.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        map.keys()
            .find(|k| k.starts_with("k:") && k.contains(&format!("\"name\":\"{name}\"")))
            .cloned()
    } else {
        Some(format!("f:{first}"))
    };
    key.and_then(|k| map.get(&k))
        .is_some_and(|child| covers(child, rest))
}

fn segments(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in path.split('.') {
        let (name, mut rest) = part.split_once('[').map_or((part, ""), |(n, r)| (n, r));
        if !name.is_empty() {
            out.push(name.to_owned());
        }
        while let Some((inner, tail)) = rest.split_once(']') {
            out.push(format!("[{inner}]"));
            rest = tail.strip_prefix('[').unwrap_or("");
        }
    }
    out
}

/// The manager whose `managedFields` entry covers every changed path, the latest if several do.
pub fn manager_of(object: &Value, lines: &[DiffLine]) -> Option<String> {
    let entries = object.get("metadata")?.get("managedFields")?.as_array()?;
    let mut best: Option<(&str, &str)> = None;
    for e in entries {
        let Some(fields) = e.get("fieldsV1") else {
            continue;
        };
        let all = lines.iter().all(|l| {
            let segs = segments(&l.path);
            let refs: Vec<&str> = segs.iter().map(String::as_str).collect();
            covers(fields, &refs)
        });
        let time = e.get("time").and_then(Value::as_str).unwrap_or("");
        let manager = e.get("manager").and_then(Value::as_str);
        if let (true, Some(m)) = (all && !lines.is_empty(), manager)
            && best.is_none_or(|(_, t)| time >= t)
        {
            best = Some((m, time));
        }
    }
    best.map(|(m, _)| m.to_owned())
}

fn trimmed(kind: ResourceKind, object: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for k in ["spec", "status"] {
        if let Some(v) = object.get(k) {
            out.insert(k.to_owned(), v.clone());
        }
    }
    if kind == ResourceKind::ConfigMap
        && let Some(v) = object.get("data")
    {
        out.insert("data".to_owned(), v.clone());
    }
    if let Some(m) = object.get("metadata").and_then(|m| m.get("managedFields")) {
        out.insert(
            "metadata".to_owned(),
            serde_json::json!({ "managedFields": m }),
        );
    }
    Value::Object(out)
}

impl ChangeRecorder {
    /// Records what changed between the copies seen before and `objects`, a full list of one
    /// kind (or all kinds read together). An object seen for the first time is remembered, not
    /// recorded. `kinds` are the kinds the list covered, so objects of other kinds are kept.
    pub fn observe(
        &mut self,
        context: &ContextId,
        now: SystemTime,
        kinds: &[ResourceKind],
        objects: Vec<(ObjectRef, Value)>,
    ) {
        let log = self.contexts.entry(context.clone()).or_default();
        log.started.get_or_insert(now);
        let present: std::collections::BTreeSet<ObjectRef> =
            objects.iter().map(|(o, _)| o.clone()).collect();
        log.last
            .retain(|o, _| !kinds.contains(&o.kind) || present.contains(o));
        for (of, object) in objects {
            if of.kind == ResourceKind::Secret {
                continue; // never read, never kept
            }
            let now_copy = trimmed(of.kind, &object);
            if let Some(before) = log.last.get(&of) {
                let (spec, status) = diff(before, &now_copy);
                for (kind, lines) in [(ChangeKind::Spec, spec), (ChangeKind::Status, status)] {
                    if lines.is_empty() {
                        continue;
                    }
                    let by = manager_of(&now_copy, &lines);
                    let what = summary(&lines);
                    log.fresh
                        .push(stored(&of, now, kind, &what, &lines, by.clone()));
                    let q = log.rows.entry(of.clone()).or_default();
                    q.push_front(Recorded {
                        at: now,
                        kind,
                        what,
                        diff: lines,
                        by,
                    });
                    q.truncate(PER_OBJECT);
                }
            }
            if log.last.len() < MOST_OBJECTS || log.last.contains_key(&of) {
                log.last.insert(of, now_copy);
            }
        }
    }

    /// Records what changed in each Secret's key names and value sizes between the last read and
    /// `rows`. A row holds no value (rule D7), so none can be recorded. A Secret seen for the
    /// first time is remembered, not recorded. A value changed to another of the same size is not
    /// seen: sizes are all that is read.
    pub fn observe_secrets(&mut self, context: &ContextId, now: SystemTime, rows: &[SecretRow]) {
        let log = self.contexts.entry(context.clone()).or_default();
        log.started.get_or_insert(now);
        let mut seen = BTreeMap::new();
        for row in rows {
            let of = ObjectRef {
                context: context.clone(),
                namespace: Some(row.namespace.clone()),
                kind: ResourceKind::Secret,
                name: row.name.clone(),
            };
            let sizes: BTreeMap<String, u64> =
                row.keys.iter().map(|k| (k.name.clone(), k.bytes)).collect();
            if let Some(before) = log.last_secrets.get(&of) {
                let (lines, what) = secret_diff(before, &sizes);
                if !lines.is_empty() {
                    log.fresh
                        .push(stored(&of, now, ChangeKind::Spec, &what, &lines, None));
                    let q = log.rows.entry(of.clone()).or_default();
                    q.push_front(Recorded {
                        at: now,
                        kind: ChangeKind::Spec,
                        what,
                        diff: lines,
                        by: None,
                    });
                    q.truncate(PER_OBJECT);
                }
            }
            seen.insert(of, sizes);
        }
        log.last_secrets = seen;
    }

    /// The spec and status changes found since the last call, oldest first, for the saved
    /// history.
    pub fn take_fresh(&mut self, context: &ContextId) -> Vec<StoredChange> {
        self.contexts
            .get_mut(context)
            .map_or_else(Vec::new, |log| std::mem::take(&mut log.fresh))
    }

    /// Records Warning events (each `(object, key, reason, message, when the cluster says)`), once
    /// per `key`.
    pub fn observe_warnings(
        &mut self,
        context: &ContextId,
        now: SystemTime,
        events: Vec<(ObjectRef, String, String, String, SystemTime)>,
    ) {
        let log = self.contexts.entry(context.clone()).or_default();
        log.started.get_or_insert(now);
        for (of, key, reason, message, at) in events {
            if !log.seen_events.insert(key) {
                continue;
            }
            let q = log.rows.entry(of).or_default();
            q.push_front(Recorded {
                at,
                kind: ChangeKind::Warning,
                what: format!("{reason}: {message}"),
                diff: Vec::new(),
                by: None,
            });
            q.make_contiguous().sort_by_key(|r| std::cmp::Reverse(r.at));
            q.truncate(PER_OBJECT);
        }
    }

    /// An object's history; `None` before the recorder started on its context.
    pub fn history(&self, of: &ObjectRef) -> Option<History> {
        let log = self.contexts.get(&of.context)?;
        Some(History {
            started: log.started?,
            rows: log
                .rows
                .get(of)
                .map_or_else(Vec::new, |q| q.iter().cloned().collect()),
            events_note: log.events_note.clone(),
        })
    }

    /// Says why Warning events could not be listed in the last read (`None`: they were).
    pub fn set_events_note(&mut self, context: &ContextId, note: Option<String>) {
        self.contexts
            .entry(context.clone())
            .or_default()
            .events_note = note;
    }

    /// Spec changes of the context as Wave 32 change events, oldest first; `None` before the
    /// recorder started.
    pub fn spec_changes(&self, context: &ContextId) -> Option<Vec<ChangeEvent>> {
        let log = self.contexts.get(context)?;
        log.started?;
        let mut out: Vec<ChangeEvent> = log
            .rows
            .iter()
            .flat_map(|(of, q)| {
                q.iter()
                    .filter(|r| r.kind == ChangeKind::Spec)
                    .map(|r| ChangeEvent {
                        source: ChangeSource::SpecChange,
                        subject: of.clone(),
                        name: of.name.clone(),
                        revision: None,
                        at: r.at,
                    })
            })
            .collect();
        out.sort_by_key(|c| c.at);
        Some(out)
    }
}

fn stored(
    of: &ObjectRef,
    at: SystemTime,
    change: ChangeKind,
    what: &str,
    diff: &[DiffLine],
    by: Option<String>,
) -> StoredChange {
    StoredChange {
        at_ms: at
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
        namespace: of.namespace.clone(),
        kind: of.kind,
        name: of.name.clone(),
        change,
        what: what.to_owned(),
        diff: diff.to_vec(),
        by,
    }
}

/// The key-level difference of two Secret reads: names and sizes in bytes, never a value.
fn secret_diff(
    before: &BTreeMap<String, u64>,
    after: &BTreeMap<String, u64>,
) -> (Vec<DiffLine>, String) {
    let bytes = |n: u64| format!("{n} bytes");
    let (mut lines, mut words) = (Vec::new(), Vec::new());
    let keys: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for key in keys {
        let (a, b) = (before.get(key), after.get(key));
        let word = match (a, b) {
            (Some(x), Some(y)) if x == y => continue,
            (None, Some(_)) => "added",
            (Some(_), None) => "removed",
            (Some(_), Some(_)) | (None, None) => "changed size",
        };
        words.push(format!("key {key} {word}"));
        lines.push(DiffLine {
            path: format!("data[{key}]"),
            before: a.map(|n| bytes(*n)),
            after: b.map(|n| bytes(*n)),
        });
    }
    let what = if words.is_empty() {
        String::new()
    } else {
        format!("{} (values are not stored)", words.join(", "))
    };
    (lines, what)
}

fn summary(lines: &[DiffLine]) -> String {
    let first = lines.first().map_or_else(String::new, |l| l.path.clone());
    match lines.len() {
        1 => format!("{first} changed"),
        n => format!("{first} and {} more fields changed", n - 1),
    }
}

#[cfg(test)]
mod tests;
