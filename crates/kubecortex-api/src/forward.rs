//! Port forwards (rules A2, D3, D4): a loopback listener that carries each connection to a pod
//! through the backend. A [`Forward`] is a cheap handle the Port forwards screen reads each
//! frame; stopping it, or dropping the `Api`, closes the listener and every connection.

use crate::backend::{ClusterBackend, Repaint};
use kubecortex_core::{
    ForwardId, ForwardRequest, ForwardState, ForwardSummary, ObjectRef, QueryError, QueryErrorKind,
    ResourceKind, Target,
};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};

/// How many connections one forward carries at once. More are closed at once, not queued
/// (rule D3).
pub const MAX_FORWARD_CONNECTIONS: usize = 64;
/// How often a forward rechecks that its pod is still there.
pub const DEFAULT_FORWARD_RECHECK: Duration = Duration::from_secs(2);

/// The longest `stop` waits for the aborted task, and so the listener, to be dropped. The wait
/// ends at once in practice; the bound only keeps a stop from hanging if the runtime is gone or
/// is the very thread that called it.
const LISTENER_CLOSE_WAIT: Duration = Duration::from_secs(10);

struct Shared {
    id: ForwardId,
    request: ForwardRequest,
    opened_at: SystemTime,
    state: Mutex<ForwardState>,
    /// The loopback address the listener holds, once bound.
    held: Mutex<Option<SocketAddr>>,
    generation: AtomicU64,
    task: Mutex<Option<JoinHandle<()>>>,
    repaint: Repaint,
}

impl Shared {
    fn set(&self, state: ForwardState) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if *guard == ForwardState::Stopped {
            return;
        }
        *guard = state;
        drop(guard);
        self.generation.fetch_add(1, Ordering::AcqRel);
        (self.repaint)();
    }
}

/// A running or ended port forward. Cheap to clone; all clones are the same forward.
#[derive(Clone)]
pub struct Forward {
    shared: Arc<Shared>,
}

impl Forward {
    pub(crate) fn new(
        id: ForwardId,
        request: ForwardRequest,
        opened_at: SystemTime,
        state: ForwardState,
        repaint: Repaint,
    ) -> Self {
        // A scripted Reconnecting forward (demo, tests) holds the port it asked for, as a real
        // one does: it keeps its local port while it looks for a pod.
        let held = match (&state, request.local_port) {
            (ForwardState::Reconnecting { .. }, Some(port)) => {
                Some(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
            }
            _ => None,
        };
        Self {
            shared: Arc::new(Shared {
                id,
                request,
                opened_at,
                state: Mutex::new(state),
                held: Mutex::new(held),
                generation: AtomicU64::new(0),
                task: Mutex::new(None),
                repaint,
            }),
        }
    }

    /// This forward's id, for stopping it.
    pub fn id(&self) -> ForwardId {
        self.shared.id
    }

    /// Where it is now.
    pub fn state(&self) -> ForwardState {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Goes up by one each time the state changes.
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }

    /// The row the screen shows.
    pub fn summary(&self) -> ForwardSummary {
        ForwardSummary {
            id: self.shared.id,
            target: self.shared.request.target.clone(),
            remote_port: self.shared.request.remote_port,
            requested_local_port: self.shared.request.local_port,
            state: self.state(),
            held_local: *self
                .shared
                .held
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            opened_at: self.shared.opened_at,
        }
    }

    /// The address to open, while the forward is active.
    pub fn url(&self) -> Option<String> {
        self.summary().url()
    }

    /// Stops the forward: the listener and every connection close. Idempotent. The state is
    /// `Stopped` only after the listener is closed, so a `Stopped` forward never still accepts a
    /// connection: `abort` only schedules the task (and with it the listener) to be dropped, so
    /// this waits, a few milliseconds when the machine is idle, until the task has finished.
    pub fn stop(&self) {
        let task = self
            .shared
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(task) = task {
            task.abort();
            let waited = std::time::Instant::now();
            while !task.is_finished() && waited.elapsed() < LISTENER_CLOSE_WAIT {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let mut guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *guard != ForwardState::Stopped {
            *guard = ForwardState::Stopped;
            drop(guard);
            self.shared.generation.fetch_add(1, Ordering::AcqRel);
            (self.shared.repaint)();
        }
    }

    pub(crate) fn attach(&self, task: Option<JoinHandle<()>>) {
        *self
            .shared
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = task;
    }

    pub(crate) fn run(
        &self,
        backend: Arc<dyn ClusterBackend>,
        recheck: Duration,
    ) -> impl std::future::Future<Output = ()> + Send + 'static {
        run(Arc::clone(&self.shared), backend, recheck)
    }
}

fn error(target: &ObjectRef, kind: QueryErrorKind, message: String) -> QueryError {
    QueryError {
        kind,
        target: Target {
            context: target.context.clone(),
            namespace: target.namespace.clone(),
            kind: target.kind.as_str().to_owned(),
            name: Some(target.name.clone()),
        },
        message,
    }
}

/// Whether trying again could help. A forbidden, unsupported or unserved request, expired sign-in or bad
/// kubeconfig will not fix itself; everything else may.
fn is_permanent(kind: QueryErrorKind) -> bool {
    match kind {
        QueryErrorKind::Forbidden
        | QueryErrorKind::Unsupported
        | QueryErrorKind::NotServed
        | QueryErrorKind::AuthExpired
        | QueryErrorKind::BadKubeconfig => true,
        QueryErrorKind::ConnectionFailed
        | QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Other => false,
    }
}

fn pod_ref(target: &ObjectRef, name: &str) -> ObjectRef {
    ObjectRef {
        context: target.context.clone(),
        namespace: target.namespace.clone(),
        kind: ResourceKind::Pod,
        name: name.to_owned(),
    }
}

/// Counts a live connection and releases its slot when the connection task ends or is aborted.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A forward's loopback listener. Dropping it stops the listening itself, not only this
/// process's descriptor: a child being started (helm, a shell) holds a copy of every descriptor
/// until its `exec`, and through that copy the port would still accept after `Stopped` is shown.
struct Loopback(TcpListener);

#[cfg(unix)]
impl Drop for Loopback {
    fn drop(&mut self) {
        use std::os::fd::AsFd as _;
        // `shutdown` acts on the socket, whoever holds it. The standard library offers it on
        // streams only, so the descriptor is viewed as one. Linux ends the listening. A system that
        // refuses to shut down a listener (macOS is not checked) is left with the plain close.
        if let Ok(socket) = self.0.as_fd().try_clone_to_owned() {
            let _ = std::net::TcpStream::from(socket).shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Binds the forward's loopback listener and records the address it holds. On failure the
/// forward is already `Failed` and `None` comes back.
async fn listen(shared: &Shared) -> Option<(Loopback, SocketAddr)> {
    let target = &shared.request.target;
    // Only the loopback address is ever bound (never 0.0.0.0): a forward is for this machine.
    let wanted = SocketAddr::from((Ipv4Addr::LOCALHOST, shared.request.local_port.unwrap_or(0)));
    let listener = match TcpListener::bind(wanted).await {
        Ok(listener) => Loopback(listener),
        Err(io) => {
            shared.set(ForwardState::Failed(error(
                target,
                QueryErrorKind::Other,
                format!("could not listen on {wanted}: {io}"),
            )));
            return None;
        }
    };
    let Ok(local) = listener.0.local_addr() else {
        shared.set(ForwardState::Failed(error(
            target,
            QueryErrorKind::Other,
            "the listener has no address".to_owned(),
        )));
        return None;
    };
    *shared.held.lock().unwrap_or_else(PoisonError::into_inner) = Some(local);
    Some((listener, local))
}

async fn run(shared: Arc<Shared>, backend: Arc<dyn ClusterBackend>, recheck: Duration) {
    let target = shared.request.target.clone();
    let remote = shared.request.remote_port;
    let Some((listener, local)) = listen(&shared).await else {
        return;
    };
    let live = Arc::new(AtomicUsize::new(0));
    let mut connections: JoinSet<()> = JoinSet::new();
    let mut pod: Option<crate::ForwardPod> = None;
    let mut tick = tokio::time::interval(recheck.max(Duration::from_millis(10)));
    loop {
        tokio::select! {
            _ = tick.tick() => {
                match backend.forward_pods(&target, remote).await {
                    Ok(pods) => {
                        let still_there = pod.as_ref().is_some_and(|p| pods.contains(p));
                        if !still_there {
                            pod = pods.into_iter().next();
                            match &pod {
                                Some(chosen) => shared.set(ForwardState::Active {
                                    local,
                                    pod: chosen.name.clone(),
                                }),
                                None => shared.set(ForwardState::Reconnecting {
                                    reason: "no ready pod".to_owned(),
                                }),
                            }
                        }
                    }
                    Err(failure) if is_permanent(failure.kind) => {
                        shared.set(ForwardState::Failed(failure));
                        return;
                    }
                    Err(failure) => {
                        pod = None;
                        shared.set(ForwardState::Reconnecting { reason: failure.message });
                    }
                }
            }
            accepted = listener.0.accept() => {
                let Ok((stream, _from)) = accepted else { continue };
                let Some(chosen) = pod.clone() else {
                    // Nothing to carry it to yet; closing is clearer than hanging.
                    drop(stream);
                    continue;
                };
                if live.fetch_add(1, Ordering::AcqRel) >= MAX_FORWARD_CONNECTIONS {
                    live.fetch_sub(1, Ordering::AcqRel);
                    drop(stream);
                    continue;
                }
                let slot = Slot(Arc::clone(&live));
                let backend = Arc::clone(&backend);
                let pod_port = chosen.port;
                let pod = pod_ref(&target, &chosen.name);
                connections.spawn(async move {
                    let _slot = slot;
                    // A connection that fails ends alone; the forward keeps listening.
                    let _ended = backend.port_forward(&pod, pod_port, stream).await;
                });
            }
            Some(_done) = connections.join_next(), if !connections.is_empty() => {}
        }
    }
}

/// Why a request to forward cannot start, found before anything is bound.
pub(crate) fn check_request(request: &ForwardRequest) -> Option<QueryError> {
    let target = &request.target;
    let kind_ok = matches!(target.kind, ResourceKind::Pod | ResourceKind::Service);
    let problem = if !kind_ok {
        Some(format!(
            "a port can be forwarded to a pod or a service, not a {}",
            target.kind
        ))
    } else if target.namespace.is_none() {
        Some(format!("a {} needs a namespace", target.kind))
    } else if request.remote_port == 0 {
        Some("the remote port must be between 1 and 65535".to_owned())
    } else if request.local_port == Some(0) {
        Some("the local port must be between 1 and 65535, or left empty to pick one".to_owned())
    } else {
        None
    };
    problem.map(|message| error(target, QueryErrorKind::Other, message))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::fd::AsFd as _;

    #[test]
    fn a_dropped_listener_refuses_while_a_starting_child_still_holds_its_descriptor() {
        // derived: rule A1 (`Stopped` says the port no longer accepts) and fork(2), read
        // 2026-12-05: a child has a copy of every open descriptor until exec(2) closes the
        // close-on-exec ones. The duplicate stands for that copy (the app starts helm, shells
        // and AI tools while forwards run).
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let listener = Loopback(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap());
                let local = listener.0.local_addr().unwrap();
                let in_the_child = listener.0.as_fd().try_clone_to_owned().unwrap();
                assert!(std::net::TcpStream::connect(local).is_ok());
                drop(listener);
                let refused = std::net::TcpStream::connect(local).map_err(|e| e.kind());
                assert_eq!(refused.err(), Some(std::io::ErrorKind::ConnectionRefused));
                drop(in_the_child);
            });
    }
}
