//! The MCP server's state: registered clients and their tokens, the exposed contexts, the
//! activity log, the proposal registry and the open connections. `Api` owns one [`McpState`];
//! a running server shares it with its tasks through [`Deps`].

use super::McpError;
use super::limits::ActivityLog;
#[cfg(any(unix, test))]
use super::limits::RateLimiter;
use super::names::check_mcp_client_name;
use super::registry::Registry;
use super::token::McpToken;
#[cfg(any(unix, test))]
use crate::actions::ContextGate;
#[cfg(any(unix, test))]
use crate::backend::{ClusterBackend, Repaint};
#[cfg(any(unix, test))]
use crate::reads::LiveReads;
#[cfg(any(unix, test))]
use crate::settings::SettingsStore;
#[cfg(any(unix, test))]
use kubecortex_core::{Clock, McpCallResult};
use kubecortex_core::{ContextId, McpActivity, McpClientId, McpClientRow};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::SystemTime;
use tokio::sync::Notify;
use tokio::task::AbortHandle;

pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One registered client.
pub(crate) struct Client {
    pub(crate) name: String,
    pub(crate) token: McpToken,
    #[cfg(any(unix, test))]
    pub(crate) limiter: RateLimiter,
    pub(crate) calls: u64,
    pub(crate) last_call: Option<SystemTime>,
    /// When the user added it, or last rotated its token.
    pub(crate) created: SystemTime,
    /// Whether the user turned Claude Code channel push on for this client (Wave 35).
    pub(crate) channel_push: bool,
}

/// The token is never printed (rule D7).
impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("name", &self.name)
            .field("token", &self.token)
            .field("calls", &self.calls)
            .finish_non_exhaustive()
    }
}

/// One open connection.
#[derive(Debug)]
pub(crate) struct Connection {
    pub(crate) client: McpClientId,
    /// Ends the session: it stops reading, drops its calls in flight and closes.
    pub(crate) stop: Arc<Notify>,
    /// Why the user ended it, when the client is to be told before it closes ("token revoked").
    pub(crate) farewell: Arc<OnceLock<&'static str>>,
    /// When the client connected (its hello was accepted).
    pub(crate) since: SystemTime,
    /// Hands the session an issue to push (Wave 35).
    #[cfg(any(unix, test))]
    pub(crate) push: tokio::sync::mpsc::Sender<super::channel::PushJob>,
    /// Whether the session declared the channel capability in its `initialize` answer.
    #[cfg(any(unix, test))]
    pub(crate) declared: Arc<std::sync::atomic::AtomicBool>,
}

/// The sessions a push can go to.
#[cfg(any(unix, test))]
#[derive(Debug, Default)]
pub(crate) struct PushTargets {
    /// Open sessions of clients with push on.
    pub(crate) connected: usize,
    /// The senders of those that declared the channel capability.
    pub(crate) senders: Vec<tokio::sync::mpsc::Sender<super::channel::PushJob>>,
}

/// The listener, while the server runs.
#[derive(Debug, Default)]
pub(crate) struct Listening {
    pub(crate) socket: Option<PathBuf>,
    pub(crate) accept: Option<AbortHandle>,
    pub(crate) failed: Option<String>,
}

/// Everything the server's tasks and `Api` share.
#[derive(Debug, Default)]
pub(crate) struct Core {
    pub(crate) clients: Mutex<BTreeMap<McpClientId, Client>>,
    next_client: AtomicU64,
    pub(crate) exposed: Mutex<BTreeSet<ContextId>>,
    pub(crate) activity: Mutex<ActivityLog>,
    pub(crate) registry: Mutex<Registry>,
    pub(crate) connections: Mutex<BTreeMap<u64, Connection>>,
    #[cfg(any(unix, test))]
    next_connection: AtomicU64,
    pub(crate) listening: Mutex<Listening>,
    /// The SRE agent's issues, which the issue tools and prompts read (Wave 32). The engine that
    /// makes them writes through `Api::with_sre_issues`.
    pub(crate) issues: Mutex<crate::sre::IssueBook>,
}

impl Core {
    pub(crate) fn add_client(&self, name: String, token: McpToken, now: SystemTime) -> McpClientId {
        let mut clients = locked(&self.clients);
        self.insert_client(&mut clients, name, token, now)
    }

    /// Adds a client named in Settings: the name is checked against the names in use under the
    /// same lock that adds it, so two adds cannot both take one name.
    pub(crate) fn add_named_client(
        &self,
        name: &str,
        token: McpToken,
        now: SystemTime,
    ) -> Result<(McpClientId, String), McpError> {
        let mut clients = locked(&self.clients);
        let in_use: Vec<&str> = clients.values().map(|c| c.name.as_str()).collect();
        let name = check_mcp_client_name(name, &in_use)?;
        let id = self.insert_client(&mut clients, name.clone(), token, now);
        Ok((id, name))
    }

    fn insert_client(
        &self,
        clients: &mut BTreeMap<McpClientId, Client>,
        name: String,
        token: McpToken,
        now: SystemTime,
    ) -> McpClientId {
        let id = McpClientId(
            self.next_client
                .fetch_add(1, Ordering::SeqCst)
                .saturating_add(1),
        );
        clients.insert(
            id,
            Client {
                name,
                token,
                #[cfg(any(unix, test))]
                limiter: RateLimiter::default(),
                calls: 0,
                last_call: None,
                created: now,
                channel_push: false,
            },
        );
        id
    }

    /// Removes `client`: its connections close, its open proposals expire with `reason`, its
    /// token stops working. Returns whether it was registered.
    pub(crate) fn remove_client(&self, client: McpClientId, reason: &str) -> bool {
        self.disconnect(Some(client));
        let removed = locked(&self.clients).remove(&client).is_some();
        if removed {
            locked(&self.registry).expire_where(reason, |p| p.client == client);
        }
        removed
    }

    /// Gives `client` a new token: the old one stops working at once and its connections close.
    /// Returns whether it was registered.
    pub(crate) fn replace_token(
        &self,
        client: McpClientId,
        token: McpToken,
        now: SystemTime,
    ) -> bool {
        let replaced = match locked(&self.clients).get_mut(&client) {
            Some(entry) => {
                entry.token = token;
                entry.created = now;
                true
            }
            None => false,
        };
        if replaced {
            self.disconnect(Some(client));
        }
        replaced
    }

    /// The client whose token is `presented`. Every client's token is compared, whatever
    /// matched first, so the time taken does not say which one matched.
    #[cfg(any(unix, test))]
    pub(crate) fn authenticate(&self, presented: &[u8]) -> Option<McpClientId> {
        let clients = locked(&self.clients);
        let mut found = None;
        for (id, client) in clients.iter() {
            if client.token.matches(presented) && found.is_none() {
                found = Some(*id);
            }
        }
        found
    }

    /// Whether channel push is on for `client`.
    pub(crate) fn channel_push(&self, client: McpClientId) -> bool {
        locked(&self.clients)
            .get(&client)
            .is_some_and(|c| c.channel_push)
    }

    /// Whether any client has push on, and the sessions of those clients: how many are open and
    /// the senders of those that declared the capability.
    #[cfg(any(unix, test))]
    pub(crate) fn push_targets(&self) -> (bool, PushTargets) {
        let on: BTreeSet<McpClientId> = locked(&self.clients)
            .iter()
            .filter(|(_, c)| c.channel_push)
            .map(|(id, _)| *id)
            .collect();
        let mut targets = PushTargets::default();
        for conn in locked(&self.connections)
            .values()
            .filter(|c| on.contains(&c.client))
        {
            targets.connected = targets.connected.saturating_add(1);
            if conn.declared.load(Ordering::SeqCst) {
                targets.senders.push(conn.push.clone());
            }
        }
        (!on.is_empty(), targets)
    }

    /// Turns channel push on or off for `client`; `false` when it is not registered.
    pub(crate) fn set_channel_push(&self, client: McpClientId, on: bool) -> bool {
        locked(&self.clients)
            .get_mut(&client)
            .map(|c| c.channel_push = on)
            .is_some()
    }

    pub(crate) fn client_name(&self, id: McpClientId) -> Option<String> {
        locked(&self.clients).get(&id).map(|c| c.name.clone())
    }

    #[cfg(any(unix, test))]
    pub(crate) fn next_connection(&self) -> u64 {
        self.next_connection.fetch_add(1, Ordering::SeqCst)
    }

    pub(crate) fn connection_count(&self) -> usize {
        locked(&self.connections).len()
    }

    /// Ends every connection of `client`, or every connection when `None`.
    pub(crate) fn disconnect(&self, client: Option<McpClientId>) {
        self.disconnect_saying(client, None);
    }

    /// [`Core::disconnect`], telling each client `why` before its connection closes.
    pub(crate) fn disconnect_saying(&self, client: Option<McpClientId>, why: Option<&'static str>) {
        let mut connections = locked(&self.connections);
        let ids: Vec<u64> = connections
            .iter()
            .filter(|(_, c)| client.is_none_or(|want| c.client == want))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(conn) = connections.remove(&id) {
                if let Some(why) = why {
                    let _first = conn.farewell.set(why);
                }
                conn.stop.notify_one();
            }
        }
    }

    #[cfg(any(unix, test))]
    pub(crate) fn is_exposed(&self, context: &ContextId) -> bool {
        locked(&self.exposed).contains(context)
    }

    pub(crate) fn record(&self, line: McpActivity) {
        locked(&self.activity).push(line);
    }

    /// Records a call for the activity log, with the client's name as it is now.
    #[cfg(any(unix, test))]
    pub(crate) fn note(
        &self,
        at: SystemTime,
        client: McpClientId,
        tool: &str,
        target: String,
        result: McpCallResult,
    ) {
        let client_name = self.client_name(client).unwrap_or_default();
        self.record(McpActivity {
            at,
            client,
            client_name,
            tool: tool.to_owned(),
            target,
            result,
        });
    }

    pub(crate) fn client_rows(&self) -> Vec<McpClientRow> {
        let connections = locked(&self.connections);
        locked(&self.clients)
            .iter()
            .map(|(id, c)| {
                let mine = || connections.values().filter(|k| k.client == *id);
                McpClientRow {
                    id: *id,
                    name: c.name.clone(),
                    connections: mine().count(),
                    connected_since: mine().map(|k| k.since).min(),
                    created: c.created,
                    last_call: c.last_call,
                    calls: c.calls,
                }
            })
            .collect()
    }

    /// Counts a call against `client`'s budget; `false` when it is over.
    #[cfg(any(unix, test))]
    pub(crate) fn admit(&self, client: McpClientId, now: SystemTime) -> bool {
        let mut clients = locked(&self.clients);
        let Some(entry) = clients.get_mut(&client) else {
            return false;
        };
        entry.calls = entry.calls.saturating_add(1);
        entry.last_call = Some(now);
        entry.limiter.admit(now)
    }
}

/// The state `Api` holds. Dropping it stops the server and removes its socket.
#[derive(Debug, Default)]
pub(crate) struct McpState {
    pub(crate) core: Arc<Core>,
}

impl McpState {
    /// Stops the listener and every connection and removes the socket file. Idempotent.
    pub(crate) fn stop(&self) -> bool {
        let mut listening = locked(&self.core.listening);
        let was = listening.accept.is_some();
        if let Some(accept) = listening.accept.take() {
            accept.abort();
        }
        if let Some(socket) = listening.socket.take() {
            super::server::remove_socket(&socket);
        }
        drop(listening);
        self.core.disconnect(None);
        was
    }
}

impl Drop for McpState {
    fn drop(&mut self) {
        let _was_running = self.stop();
    }
}

/// What a running server's tasks read through: the same backend, clock, gate and proposal ids
/// the app uses, bound when the user starts the server.
#[cfg(any(unix, test))]
pub(crate) struct Deps {
    pub(crate) core: Arc<Core>,
    pub(crate) backend: Arc<dyn ClusterBackend>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) gate: Arc<ContextGate>,
    pub(crate) proposal_ids: Arc<AtomicU64>,
    pub(crate) settings: Arc<SettingsStore>,
    pub(crate) reads: Arc<LiveReads>,
    pub(crate) repaint: Repaint,
}
