//! The logs of a whole workload as one stream (Wave 24): every container of its pods, merged by
//! the time the node recorded each line, each line knowing where it came from.
//!
//! One task owns the container streams; dropping [`WorkloadLogs`] drops them all (rule D4). At
//! most [`MAX_LOG_CONTAINERS`] are read, newest pods first, and the status says how many are not
//! (rule A1). Lines wait a moment so that lines of other containers can be put in front of them;
//! a line that arrives later than that is added where it arrives, never dropped.

use crate::backend::{BoxFuture, ClusterBackend, Repaint};
use crate::logs::{DEFAULT_LOG_CAPACITY, LogRequest, LogSink, LogStream};
use crate::ops::PodContainer;
use kubecortex_core::{LineFrom, ObjectRef, QueryError, QueryErrorKind, StreamState};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use tokio::sync::Notify;
use tokio::time::Instant;

/// How many containers one merged stream reads at most.
pub const MAX_LOG_CONTAINERS: usize = 20;
/// How many of the newest lines of each container it starts from.
pub const WORKLOAD_TAIL: u32 = 500;
/// How long a line waits for earlier lines of other containers.
const HOLD: Duration = Duration::from_millis(600);
/// How often the merged lines are handed on.
const TICK: Duration = Duration::from_millis(150);
/// How often the workload's pods are looked up again: pods come and go during a rollout.
const LOOK_AGAIN: Duration = Duration::from_secs(10);

/// A pod of a workload, as the merged stream needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogPod {
    /// Its name.
    pub name: String,
    /// When it was created.
    pub created: Option<SystemTime>,
    /// Its containers, in the pod's order.
    pub containers: Vec<PodContainer>,
}

/// One container the merged stream reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSource {
    /// Its pod.
    pub pod: String,
    /// Its name.
    pub container: String,
    /// How its stream is.
    pub state: StreamState,
    /// When its last line was recorded.
    pub last: Option<SystemTime>,
}

/// What the merged stream reads and what it does not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkloadLogStatus {
    /// The containers read. A line's [`LineFrom::source`] is an index into this list; entries are
    /// only added, so the index stays true after a pod is gone.
    pub sources: Vec<LogSource>,
    /// Every pod of the workload now, newest first.
    pub pods: Vec<String>,
    /// How many containers the pods have now. More than are read means a part is missing.
    pub containers: usize,
    /// How many containers of the pods that are there now are read.
    pub reading: usize,
    /// Whether the pods have been looked up at least once.
    pub found: bool,
    /// Why they could not be looked up the last time.
    pub error: Option<QueryError>,
    /// Lines that were dropped because a container wrote faster than they could be read.
    pub dropped: u64,
}

impl WorkloadLogStatus {
    /// The first container that cannot be read although its pod is there, and why.
    pub fn failing(&self) -> Option<(&LogSource, &QueryError)> {
        self.sources
            .iter()
            .filter(|s| self.pods.contains(&s.pod))
            .find_map(|s| match &s.state {
                StreamState::Failed(error) => Some((s, error)),
                StreamState::Connecting | StreamState::Open | StreamState::Ended => None,
            })
    }

    /// Whether nothing can be read because the account may not.
    pub fn no_access(&self) -> Option<&QueryError> {
        let refused = |e: &QueryError| e.kind == QueryErrorKind::Forbidden;
        if let Some(error) = self.error.as_ref().filter(|e| !self.found && refused(e)) {
            return Some(error);
        }
        let all = self.sources.iter().all(
            |s| matches!(&s.state, StreamState::Failed(e) if e.kind == QueryErrorKind::Forbidden),
        );
        self.failing().filter(|_| all).map(|(_, error)| error)
    }
}

type SharedStatus = Arc<Mutex<WorkloadLogStatus>>;

/// The merged logs of a workload, running. Dropping it closes every connection.
pub struct WorkloadLogs {
    /// The merged lines, read like any other log stream.
    pub stream: LogStream,
    status: SharedStatus,
}

impl WorkloadLogs {
    pub(crate) fn start(
        handle: Option<&tokio::runtime::Handle>,
        backend: Arc<dyn ClusterBackend>,
        repaint: Repaint,
        workload: ObjectRef,
        pick: Option<BTreeSet<String>>,
    ) -> Self {
        let status = SharedStatus::default();
        let shared = Arc::clone(&status);
        let span = tracing::info_span!(
            "workload_logs", context = %workload.context, kind = %workload.kind,
            namespace = ?workload.namespace, name = %workload.name
        );
        let start = move |sink| -> BoxFuture {
            Box::pin(async move {
                let merge = Merge {
                    backend,
                    workload,
                    pick,
                    status: shared,
                    wake: Arc::new(Notify::new()),
                    streams: Vec::new(),
                    waiting: BTreeMap::new(),
                    count: 0,
                };
                merge.run(sink).await;
            })
        };
        Self {
            stream: LogStream::spawn(handle, DEFAULT_LOG_CAPACITY, repaint, start, span),
            status,
        }
    }

    /// What is read and what is not.
    pub fn status(&self) -> WorkloadLogStatus {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// One container's own stream.
struct Reading {
    pod: String,
    container: String,
    stream: Option<LogStream>,
    seen: u64,
    /// The time of the last line taken; a stream that is opened again skips what it repeats.
    last: Option<SystemTime>,
    /// The lines up to here were already shown by an earlier stream of this container.
    skip_to: Option<SystemTime>,
}

/// Lines in order: by time, then by container, then by arrival.
type Key = (Option<SystemTime>, u16, u64);

struct Merge {
    backend: Arc<dyn ClusterBackend>,
    workload: ObjectRef,
    pick: Option<BTreeSet<String>>,
    status: SharedStatus,
    wake: Arc<Notify>,
    streams: Vec<Reading>,
    waiting: BTreeMap<Key, (Instant, String)>,
    count: u64,
}

/// The time the node put in front of a line, and the rest of it. An empty line is the time alone.
fn split_time(line: &str) -> (Option<SystemTime>, &str) {
    let (stamp, rest) = line.split_once(' ').unwrap_or((line, ""));
    match stamp.parse::<jiff::Timestamp>() {
        Ok(at) => (SystemTime::try_from(at).ok(), rest),
        Err(_) => (None, line),
    }
}

/// The pods to read, newest first (then by name), and their containers up to the limit.
fn choose(pods: &mut [LogPod], pick: Option<&BTreeSet<String>>) -> Vec<(String, PodContainer)> {
    pods.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.name.cmp(&b.name)));
    pods.iter()
        .filter(|p| pick.is_none_or(|pick| pick.contains(&p.name)))
        .flat_map(|p| p.containers.iter().map(|c| (p.name.clone(), c.clone())))
        .take(MAX_LOG_CONTAINERS)
        .collect()
}

impl Merge {
    async fn run(mut self, sink: LogSink) {
        let mut look = tokio::time::interval(LOOK_AGAIN);
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let wake = Arc::clone(&self.wake);
            tokio::select! {
                _ = look.tick() => self.look(&sink).await,
                _ = tick.tick() => self.pass_on(&sink),
                () = wake.notified() => self.take(),
            }
        }
    }

    fn edit<T>(&self, edit: impl FnOnce(&mut WorkloadLogStatus) -> T) -> T {
        edit(&mut self.status.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Looks up the pods, opens what is new and opens again what ended early.
    async fn look(&mut self, sink: &LogSink) {
        let mut pods = match self.backend.workload_log_pods(&self.workload).await {
            Ok(pods) => pods,
            Err(error) => {
                let found = self.edit(|s| {
                    s.error = Some(error.clone());
                    s.found
                });
                if !found {
                    sink.state(StreamState::Failed(error));
                }
                return;
            }
        };
        let chosen = choose(&mut pods, self.pick.as_ref());
        self.edit(|s| {
            s.containers = pods.iter().map(|p| p.containers.len()).sum();
            s.reading = chosen.len();
            s.pods = pods.iter().map(|p| p.name.clone()).collect();
            s.found = true;
            s.error = None;
        });
        for (pod, container) in chosen {
            self.open(&pod, &container);
        }
        for reading in &mut self.streams {
            // A pod that is gone has nothing more to say.
            if !pods.iter().any(|p| p.name == reading.pod) {
                reading.stream = None;
            }
        }
        sink.state(StreamState::Open);
    }

    fn open(&mut self, pod: &str, container: &PodContainer) {
        let at = self
            .streams
            .iter()
            .position(|r| r.pod == pod && r.container == container.name);
        let at = at.unwrap_or_else(|| {
            self.streams.push(Reading {
                pod: pod.to_owned(),
                container: container.name.clone(),
                stream: None,
                seen: 0,
                last: None,
                skip_to: None,
            });
            self.edit(|s| {
                s.sources.push(LogSource {
                    pod: pod.to_owned(),
                    container: container.name.clone(),
                    state: StreamState::Connecting,
                    last: None,
                });
            });
            self.streams.len().saturating_sub(1)
        });
        let Some(reading) = self.streams.get_mut(at) else {
            return;
        };
        let again = match reading.stream.as_ref().map(LogStream::state) {
            None => true,
            Some(StreamState::Connecting | StreamState::Open) => false,
            // A container that runs again after its log ended has new lines.
            Some(StreamState::Ended) => container.running,
            // Not started yet, or the connection dropped. A refusal does not change by asking.
            Some(StreamState::Failed(error)) => error.kind != QueryErrorKind::Forbidden,
        };
        if !again {
            return;
        }
        let request = LogRequest {
            context: self.workload.context.clone(),
            namespace: self.workload.namespace.clone().unwrap_or_default(),
            pod: pod.to_owned(),
            container: Some(container.name.clone()),
            previous: false,
            tail_lines: Some(WORKLOAD_TAIL),
            timestamps: true,
        };
        let backend = Arc::clone(&self.backend);
        let wake = Arc::clone(&self.wake);
        reading.skip_to = reading.last;
        reading.seen = 0;
        reading.stream = Some(LogStream::spawn(
            Some(&tokio::runtime::Handle::current()),
            DEFAULT_LOG_CAPACITY,
            Arc::new(move || wake.notify_one()),
            move |sink| backend.stream_logs(request, sink),
            tracing::Span::current(),
        ));
    }

    /// Takes what the containers wrote since the last time.
    fn take(&mut self) {
        let now = Instant::now();
        let mut states = Vec::new();
        let mut dropped = 0_u64;
        for (index, reading) in self.streams.iter_mut().enumerate() {
            let Some(stream) = &reading.stream else {
                continue;
            };
            let (lines, lost) = stream.lines_after(reading.seen);
            dropped = dropped.saturating_add(lost);
            let source = u16::try_from(index).unwrap_or(u16::MAX);
            for line in lines {
                reading.seen = line.seq;
                let (at, text) = split_time(&line.text);
                if at.is_some() && at <= reading.skip_to {
                    continue;
                }
                // A line without a time of its own belongs after the one before it.
                reading.last = at.or(reading.last);
                self.count = self.count.saturating_add(1);
                let key = (reading.last, source, self.count);
                self.waiting.insert(key, (now, text.to_owned()));
            }
            states.push((index, stream.state(), reading.last));
        }
        self.edit(|s| {
            s.dropped = s.dropped.saturating_add(dropped);
            for (index, state, last) in states {
                if let Some(source) = s.sources.get_mut(index) {
                    source.state = state;
                    source.last = last;
                }
            }
        });
    }

    /// Hands on the lines that waited long enough, and any that belong before them.
    fn pass_on(&mut self, sink: &LogSink) {
        self.take();
        let due = self
            .waiting
            .iter()
            .filter(|(_, (since, _))| since.elapsed() >= HOLD)
            .map(|(key, _)| *key)
            .next_back();
        let Some(due) = due else {
            return;
        };
        while let Some(entry) = self.waiting.first_entry() {
            let key = *entry.key();
            if key > due {
                break;
            }
            let (_, text) = entry.remove();
            let (at, source, _) = key;
            sink.line_from(text, Some(LineFrom { source, at }));
        }
    }
}

#[cfg(test)]
mod tests;
