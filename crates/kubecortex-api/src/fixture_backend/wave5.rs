//! The fixture backend's Wave 5 behaviour: Edit YAML apply, scripted exec, node shells and port
//! forwards (rules A4, A5, D3, D4). Fictional (rule E7): nothing here claims to be observed
//! cluster behaviour except where a test says so.

use super::{FixtureBackend, Scenario, fixture_epoch};
use crate::actions::target_of;
use crate::apply::{ReplaceOutcome, ReplacePreview, parse, resource_version};
use crate::backend::BoxFuture;
use crate::node_shell::{NODE_SHELL_NAMESPACE, NodeShellSpec};
use crate::terminal::{
    Attempt, ExecCommand, ExecError, ExecFailure, ExecRequest, Selection, TermInput, TermIo,
    TermSink, classify, first_shell, no_shell_state, tidy,
};
use kubecortex_core::ContextId;
use kubecortex_core::{
    DryRun, NodeShellPod, ObjectRef, QueryError, QueryErrorKind, QueryResult, ResourceKind,
    ResultScope, Snapshot,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

/// How a context answers an Edit YAML apply (the mock's three states).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ApplyBehavior {
    /// The dry run is accepted and the replace succeeds for the version the editor opened.
    #[default]
    Accept,
    /// The dry run is rejected with this message (the mock's admission webhook), and so would
    /// the real replace be.
    Reject(String),
    /// The object moved before the editor was prepared: the cluster has `objects_now`, so the
    /// plan is out of date and the dry run is a conflict.
    MovedBeforePrepare,
    /// The plan is up to date and the dry run accepted, but the object moves before the real
    /// replace: it ends as a conflict carrying `objects_now`.
    MovedAfterPrepare,
}

/// A scripted terminal: what it shows first and how it answers each typed line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExecScript {
    /// What the session prints when it opens, usually the prompt, for example `/app $ `.
    pub greeting: String,
    /// The prompt printed after each answer.
    pub prompt: String,
    /// The answer to each command line, by exact text. Any other line answers
    /// `sh: <line>: not found`.
    pub replies: Vec<(String, String)>,
    /// End the session after this many commands, with the reason (for example "the pod ... was
    /// deleted"). `None` keeps it open until the user closes it.
    pub end_after: Option<(usize, String)>,
    /// The shells this container has, by path. `None` means every shell in `SHELLS` exists. A
    /// shell not listed is answered the way the container runtime answers a missing program
    /// (observed wording: `exec: "<shell>": stat <shell>: no such file or directory`).
    pub installed_shells: Option<Vec<String>>,
    /// The runtime's failure for a shell that exists but cannot start (for example
    /// `exec: "/bin/sh": permission denied`). `None` means it starts.
    pub start_error: Option<String>,
}

/// What the fixture knows about node-shell pods that its tests and demo create and delete.
#[derive(Debug, Default)]
pub(super) struct ShellState {
    created: Vec<NodeShellPod>,
    deleted: Vec<ObjectRef>,
    /// Every program a shell exec asked for, as `(pod, program)`, in order.
    exec_attempts: Vec<(String, String)>,
}

pub(super) type SharedShells = Arc<Mutex<ShellState>>;

fn other(target: &ObjectRef, kind: QueryErrorKind, message: String) -> QueryError {
    QueryError {
        kind,
        target: target_of(target),
        message,
    }
}

fn key(target: &ObjectRef) -> (ResourceKind, Option<String>, String) {
    (target.kind, target.namespace.clone(), target.name.clone())
}

fn object_text<'a>(
    map: &'a BTreeMap<(ResourceKind, Option<String>, String), String>,
    target: &ObjectRef,
) -> Result<&'a String, Box<QueryError>> {
    map.get(&key(target)).ok_or_else(|| {
        Box::new(other(
            target,
            QueryErrorKind::Other,
            format!(
                "the fixture has no {} {} on {}",
                target.kind, target.name, target.context
            ),
        ))
    })
}

fn version_of(text: &str) -> Option<String> {
    parse(text).ok().and_then(|doc| resource_version(&doc))
}

fn conflict_message(target: &ObjectRef) -> String {
    format!(
        "Operation cannot be fulfilled on {} \"{}\": the object has been modified; please \
         apply your changes to the latest version and try again",
        target.kind.as_str().to_lowercase(),
        target.name
    )
}

/// What a dry-run replace of `yaml` at `opened` returns.
pub(super) fn preview(
    scenario: &Scenario,
    target: &ObjectRef,
    yaml: &str,
    opened: &str,
) -> Result<ReplacePreview, Box<QueryError>> {
    let opened_copy = object_text(&scenario.objects, target)?;
    let (live, moved) = match scenario.apply {
        ApplyBehavior::MovedBeforePrepare => (
            scenario
                .objects_now
                .get(&key(target))
                .unwrap_or(opened_copy)
                .clone(),
            true,
        ),
        ApplyBehavior::Accept | ApplyBehavior::Reject(_) | ApplyBehavior::MovedAfterPrepare => {
            (opened_copy.clone(), false)
        }
    };
    let live_version = version_of(&live).unwrap_or_default();
    let stale = moved || live_version != opened;
    let dry_run = if let ApplyBehavior::Reject(message) = &scenario.apply {
        DryRun::Rejected(other(target, QueryErrorKind::Other, message.clone()))
    } else if stale {
        DryRun::Rejected(other(
            target,
            QueryErrorKind::Conflict,
            conflict_message(target),
        ))
    } else {
        DryRun::Accepted {
            // The mock's first sentence; `Api` adds how many fields differ.
            summary: "The cluster accepted your edit as field manager kubecortex.".to_owned(),
        }
    };
    let server_result = matches!(dry_run, DryRun::Accepted { .. }).then(|| yaml.to_owned());
    Ok(ReplacePreview {
        live,
        dry_run,
        server_result,
    })
}

/// What the real replace of `yaml` at `opened` returns.
pub(super) fn replace(scenario: &Scenario, target: &ObjectRef, opened: &str) -> ReplaceOutcome {
    let opened_copy = match object_text(&scenario.objects, target) {
        Ok(text) => text,
        Err(error) => return ReplaceOutcome::Failed(*error),
    };
    match &scenario.apply {
        ApplyBehavior::Reject(message) => {
            ReplaceOutcome::Failed(other(target, QueryErrorKind::Other, message.clone()))
        }
        ApplyBehavior::MovedBeforePrepare | ApplyBehavior::MovedAfterPrepare => {
            let now = scenario
                .objects_now
                .get(&key(target))
                .unwrap_or(opened_copy)
                .clone();
            ReplaceOutcome::Conflict {
                now_version: version_of(&now).unwrap_or_default(),
                cluster_now: now,
            }
        }
        ApplyBehavior::Accept => {
            if version_of(opened_copy).as_deref() == Some(opened) {
                ReplaceOutcome::Done {
                    summary: format!(
                        "replaced {} {} (was resourceVersion {opened})",
                        target.kind.as_str().to_lowercase(),
                        target.name
                    ),
                }
            } else {
                ReplaceOutcome::Conflict {
                    now_version: version_of(opened_copy).unwrap_or_default(),
                    cluster_now: opened_copy.clone(),
                }
            }
        }
    }
}

/// The one-byte-at-a-time terminal behind a script: echoes typed bytes, answers each line.
pub(super) fn run_exec(script: ExecScript, io: TermIo) -> BoxFuture<Result<(), QueryError>> {
    Box::pin(async move {
        let TermIo { mut input, output } = io;
        output.opened();
        output.bytes(script.greeting.as_bytes());
        let mut line: Vec<u8> = Vec::new();
        let mut commands = 0usize;
        while let Some(next) = input.recv().await {
            let bytes = match next {
                TermInput::Bytes(bytes) => bytes,
                TermInput::Resize(_) => continue,
            };
            for byte in bytes {
                if byte == b'\r' || byte == b'\n' {
                    output.bytes(b"\r\n");
                    let text = String::from_utf8_lossy(&line).trim().to_owned();
                    line.clear();
                    if !text.is_empty() {
                        commands = commands.saturating_add(1);
                        answer(&output, &script, &text);
                    }
                    output.bytes(script.prompt.as_bytes());
                    if let Some((after, reason)) = &script.end_after
                        && commands >= *after
                    {
                        output.ended(reason.clone());
                        return Ok(());
                    }
                } else {
                    line.push(byte);
                    output.bytes(&[byte]);
                }
            }
        }
        Ok(())
    })
}

fn answer(output: &TermSink, script: &ExecScript, text: &str) {
    let reply = script
        .replies
        .iter()
        .find(|(command, _)| command == text)
        .map_or_else(
            || format!("sh: {text}: not found"),
            |(_, reply)| reply.clone(),
        );
    output.bytes(reply.as_bytes());
    output.bytes(b"\r\n");
}

/// What the runtime answers when `shell` is asked for in a container made like `script`, or
/// `None` when it starts.
fn runtime_answer(script: &ExecScript, shell: &str) -> Option<String> {
    let present = script
        .installed_shells
        .as_ref()
        .is_none_or(|shells| shells.iter().any(|s| s == shell));
    if !present {
        return Some(format!(
            "Internal error occurred: Internal error occurred: error executing command in container: failed to exec in container: failed to start exec \"0\": OCI runtime exec failed: exec failed: unable to start container process: exec: \"{shell}\": stat {shell}: no such file or directory: unknown"
        ));
    }
    script.start_error.clone()
}

impl FixtureBackend {
    /// Every `(pod, program)` a shell exec asked for so far, in order.
    pub fn exec_attempts(&self) -> Vec<(String, String)> {
        self.shells
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .exec_attempts
            .clone()
    }

    fn shell_exec(
        &self,
        request: ExecRequest,
        script: ExecScript,
        io: TermIo,
    ) -> BoxFuture<Result<(), QueryError>> {
        let shells = Arc::clone(&self.shells);
        Box::pin(async move {
            let container = request.container.clone();
            let walk = first_shell(&container, |shell| {
                shells
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .exec_attempts
                    .push((request.target.name.clone(), shell.to_owned()));
                let answer = runtime_answer(&script, shell);
                async move {
                    Ok(match answer {
                        Some(text) if classify(shell, &text) == ExecFailure::ExecutableNotFound => {
                            Attempt::Missing
                        }
                        other => Attempt::Ran(other),
                    })
                }
            })
            .await?;
            match walk {
                Selection::Running(None) => run_exec(script, io).await,
                Selection::Running(Some(text)) => {
                    io.output.ended(tidy(&text));
                    Ok(())
                }
                Selection::NoShell(ExecError::NoShell { container, tried }) => {
                    io.output
                        .no_shell(no_shell_state(&request.target, &container, tried));
                    Ok(())
                }
            }
        })
    }

    pub(super) fn exec_script(
        &self,
        request: &ExecRequest,
        io: TermIo,
    ) -> BoxFuture<Result<(), QueryError>> {
        let target = &request.target;
        let created = self
            .shells
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .created
            .iter()
            .find(|pod| pod.object() == *target)
            .cloned();
        let attach_failure = self
            .scenario(&target.context)
            .and_then(|scenario| scenario.node_shell_attach_failure.clone());
        if let (Some(_), Some(message)) = (&created, attach_failure) {
            let error = other(target, QueryErrorKind::ConnectionFailed, message);
            return Box::pin(async move { Err(error) });
        }
        let script = if let Some(pod) = created {
            let host = pod.node.split('.').next().unwrap_or(&pod.node).to_owned();
            let prompt = format!("root@{host}:/# ");
            Some(ExecScript {
                greeting: prompt.clone(),
                prompt,
                replies: vec![(
                    "systemctl is-active kubelet".to_owned(),
                    "active".to_owned(),
                )],
                end_after: None,
                installed_shells: None,
                start_error: None,
            })
        } else if self.ops.is_debug(target, &request.container) {
            Some(ExecScript {
                greeting: "/ # ".to_owned(),
                prompt: "/ # ".to_owned(),
                ..ExecScript::default()
            })
        } else {
            self.scenario(&target.context).and_then(|scenario| {
                scenario
                    .exec
                    .get(&(
                        target.namespace.clone().unwrap_or_default(),
                        target.name.clone(),
                    ))
                    .cloned()
            })
        };
        if let Some(script) = script {
            match &request.command {
                ExecCommand::Shell => self.shell_exec(request.clone(), script, io),
                ExecCommand::Explicit(_) => run_exec(script, io),
            }
        } else {
            let error = other(
                target,
                QueryErrorKind::Other,
                "the fixture has no terminal script for this pod".to_owned(),
            );
            Box::pin(async move { Err(error) })
        }
    }
}

impl FixtureBackend {
    pub(super) fn w5_create_shell(
        &self,
        spec: &NodeShellSpec,
        dry_run: bool,
    ) -> Result<DryRun, Box<QueryError>> {
        let pod = spec.pod();
        let Some(scenario) = self.scenario(&spec.context) else {
            return Err(Box::new(super::unknown_context_error(target_of(&pod))));
        };
        let mut state = self.shells.lock().unwrap_or_else(PoisonError::into_inner);
        let exists = state.created.iter().any(|p| p.object() == pod)
            || scenario
                .leftover_node_shell_pods
                .iter()
                .any(|p| p.object() == pod && !state.deleted.contains(&pod));
        if exists {
            return Err(Box::new(other(
                &pod,
                QueryErrorKind::Conflict,
                format!("pods \"{}\" already exists", pod.name),
            )));
        }
        if dry_run {
            return Ok(DryRun::Accepted {
                summary: format!(
                    "dry run: pod {} would be created in {NODE_SHELL_NAMESPACE} on node {}",
                    spec.name, spec.node
                ),
            });
        }
        state.created.push(NodeShellPod {
            context: spec.context.clone(),
            namespace: NODE_SHELL_NAMESPACE.to_owned(),
            name: spec.name.clone(),
            node: spec.node.clone(),
            created: Some(fixture_epoch()),
        });
        Ok(DryRun::Accepted {
            summary: format!("created pod {}", spec.name),
        })
    }

    pub(super) fn w5_delete_shell(&self, pod: &ObjectRef) -> Result<(), Box<QueryError>> {
        let mut state = self.shells.lock().unwrap_or_else(PoisonError::into_inner);
        let before = state.created.len();
        state.created.retain(|p| p.object() != *pod);
        let was_created = state.created.len() != before;
        let leftover = self.scenario(&pod.context).is_some_and(|s| {
            s.leftover_node_shell_pods
                .iter()
                .any(|p| p.object() == *pod && !state.deleted.contains(pod))
        });
        if !was_created && !leftover {
            return Err(Box::new(other(
                pod,
                QueryErrorKind::Other,
                format!("pods \"{}\" not found", pod.name),
            )));
        }
        state.deleted.push(pod.clone());
        Ok(())
    }

    pub(super) fn w5_list_shells(&self, context: &ContextId) -> QueryResult<Vec<NodeShellPod>> {
        let Some(scenario) = self.scenario(context) else {
            return QueryResult::Error(super::unknown_context_error(kubecortex_core::Target {
                context: context.clone(),
                namespace: Some(NODE_SHELL_NAMESPACE.to_owned()),
                kind: "Pod".to_owned(),
                name: None,
            }));
        };
        let state = self.shells.lock().unwrap_or_else(PoisonError::into_inner);
        let mut pods: Vec<NodeShellPod> = scenario
            .leftover_node_shell_pods
            .iter()
            .filter(|p| !state.deleted.contains(&p.object()))
            .cloned()
            .collect();
        pods.extend(
            state
                .created
                .iter()
                .filter(|p| &p.context == context)
                .cloned(),
        );
        QueryResult::Value(Snapshot {
            value: pods,
            freshness: kubecortex_core::Freshness::Snapshot {
                at: fixture_epoch(),
            },
            scope: ResultScope::Complete,
        })
    }

    pub(super) fn w5_forward_pods(
        &self,
        target: &ObjectRef,
        remote_port: u16,
    ) -> Result<Vec<crate::ForwardPod>, Box<QueryError>> {
        let scenario = self
            .scenario(&target.context)
            .ok_or_else(|| Box::new(super::unknown_context_error(target_of(target))))?;
        let namespace = target.namespace.clone().unwrap_or_default();
        if target.kind == ResourceKind::Service {
            let key = (namespace, target.name.clone());
            let ports = scenario.forward_service_ports.get(&key);
            let Some(port) = ports.and_then(|p| p.get(&remote_port)).copied() else {
                let have: Vec<String> = ports
                    .into_iter()
                    .flat_map(|p| p.keys())
                    .map(u16::to_string)
                    .collect();
                return Err(Box::new(other(
                    target,
                    QueryErrorKind::Unsupported,
                    format!(
                        "service {} has no port {remote_port}; its ports are: {}",
                        target.name,
                        if have.is_empty() {
                            "none".to_owned()
                        } else {
                            have.join(", ")
                        }
                    ),
                )));
            };
            let names = scenario.forward_pods.get(&key).into_iter().flatten();
            Ok(names
                .map(|name| crate::ForwardPod {
                    name: name.clone(),
                    port,
                })
                .collect())
        } else if target.kind == ResourceKind::Pod {
            Ok(if super::io::has_pod(scenario, &namespace, &target.name) {
                vec![crate::ForwardPod {
                    name: target.name.clone(),
                    port: remote_port,
                }]
            } else {
                Vec::new()
            })
        } else {
            Err(Box::new(other(
                target,
                QueryErrorKind::Other,
                format!("a port cannot be forwarded to a {}", target.kind),
            )))
        }
    }

    /// The names of the node-shell pods that exist now on `context` (created and not deleted,
    /// plus leftovers not deleted). For tests to check nothing was left behind.
    pub fn node_shell_pod_names(&self, context: &ContextId) -> Vec<String> {
        match self.w5_list_shells(context) {
            QueryResult::Value(snapshot) => snapshot.value.into_iter().map(|p| p.name).collect(),
            QueryResult::Unsupported { .. } | QueryResult::Error(_) => Vec::new(),
        }
    }

    /// How many node-shell pod deletes the fixture accepted.
    pub fn node_shell_pods_deleted(&self) -> usize {
        self.shells
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .deleted
            .len()
    }
}
