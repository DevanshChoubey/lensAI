//! A proposal tool's arguments read into a closed [`McpChange`]. Nothing here prepares or runs
//! anything: the change waits in the registry until the user opens it (rules A4, A10).

use super::args::Args;
use super::tools::ProposeTool;
use crate::assistant::MASK;
use kubecortex_core::{
    Action, ContextId, DeliveryTarget, FluxResourceKind, HelmOp, McpChange, ObjectRef, RefreshKind,
    ReleaseRef, ResourceKind, RolloutAction, SyncOptions,
};
use serde_json::Value;

/// A change read from a call, with the client's reasons and, for a rollback, the revision the
/// client says it read.
#[derive(Debug)]
pub(crate) struct Draft {
    pub(crate) change: McpChange,
    pub(crate) why: String,
    pub(crate) seen_revision: Option<i64>,
}

fn keys(tool: ProposeTool) -> &'static [&'static str] {
    match tool {
        ProposeTool::DeletePod | ProposeTool::Restart | ProposeTool::HelmUninstall => {
            &["context", "namespace", "name", "why"]
        }
        ProposeTool::Scale => &["context", "namespace", "name", "replicas", "why"],
        ProposeTool::Cordon | ProposeTool::Uncordon | ProposeTool::Drain => {
            &["context", "name", "why"]
        }
        ProposeTool::HelmRollback => &[
            "context",
            "namespace",
            "name",
            "to",
            "current_revision",
            "why",
        ],
        ProposeTool::EditYaml => &["context", "kind", "namespace", "name", "yaml", "why"],
        ProposeTool::ArgoRefresh => &["context", "namespace", "name", "hard", "why"],
        ProposeTool::ArgoSync => &[
            "context",
            "namespace",
            "name",
            "prune",
            "dry_run",
            "apply_only",
            "force",
            "replace",
            "server_side_apply",
            "why",
        ],
        ProposeTool::FluxReconcile | ProposeTool::FluxSuspend | ProposeTool::FluxResume => {
            &["context", "flux_kind", "namespace", "name", "why"]
        }
        ProposeTool::RolloutAction => &["context", "namespace", "name", "action", "why"],
    }
}

/// Reads the call's arguments. `Err` says what was wrong, never repeating a value.
pub(crate) fn parse(tool: ProposeTool, arguments: Option<&Value>) -> Result<Draft, String> {
    let args = Args::new(arguments, keys(tool))?;
    let context = args.context()?;
    let why = args.why()?;
    let mut seen_revision = None;
    let change = match tool {
        ProposeTool::DeletePod => cluster(&args, &context, Action::DeletePod)?,
        ProposeTool::Scale => {
            let replicas = u32::try_from(args.u64("replicas")?)
                .map_err(|_| "replicas is too large".to_owned())?;
            cluster(&args, &context, Action::ScaleDeployment { replicas })?
        }
        ProposeTool::Restart => cluster(&args, &context, Action::RestartDeployment)?,
        ProposeTool::Cordon => cluster(&args, &context, Action::CordonNode)?,
        ProposeTool::Uncordon => cluster(&args, &context, Action::UncordonNode)?,
        ProposeTool::Drain => cluster(&args, &context, Action::DrainNode)?,
        ProposeTool::HelmRollback => {
            let to = i64::try_from(args.u64("to")?).map_err(|_| "to is too large".to_owned())?;
            let seen = i64::try_from(args.u64("current_revision")?)
                .map_err(|_| "current_revision is too large".to_owned())?;
            seen_revision = Some(seen);
            McpChange::Helm {
                release: release(&args, &context)?,
                op: HelmOp::Rollback { to },
            }
        }
        ProposeTool::HelmUninstall => McpChange::Helm {
            release: release(&args, &context)?,
            op: HelmOp::Uninstall,
        },
        ProposeTool::EditYaml => edit_yaml(&args, &context)?,
        ProposeTool::ArgoRefresh
        | ProposeTool::ArgoSync
        | ProposeTool::FluxReconcile
        | ProposeTool::FluxSuspend
        | ProposeTool::FluxResume
        | ProposeTool::RolloutAction => delivery(tool, &args, &context)?,
    };
    Ok(Draft {
        change,
        why,
        seen_revision,
    })
}

fn cluster(args: &Args, context: &ContextId, action: Action) -> Result<McpChange, String> {
    let kind = action.target_kind();
    let namespace = if kind.is_namespaced() {
        Some(args.need_namespace()?)
    } else {
        None
    };
    Ok(McpChange::Cluster {
        action,
        target: ObjectRef {
            context: context.clone(),
            namespace,
            kind,
            name: args.name()?,
        },
    })
}

fn release(args: &Args, context: &ContextId) -> Result<ReleaseRef, String> {
    Ok(ReleaseRef {
        context: context.clone(),
        namespace: args.need_namespace()?,
        name: args.name()?,
    })
}

fn edit_yaml(args: &Args, context: &ContextId) -> Result<McpChange, String> {
    let kind = args.kind()?;
    if kind == ResourceKind::Secret {
        // Secret values must not pass through an editor, and the app refuses it too (rule D7).
        return Err("a Secret cannot be edited as YAML".to_owned());
    }
    let yaml = args.str("yaml")?;
    if yaml.contains(MASK) {
        // read_yaml masks credentials; sending the mask back would write it into the object.
        return Err(format!(
            "the YAML holds the mask {MASK}; propose only text whose values you have in full"
        ));
    }
    let namespace = if kind.is_namespaced() {
        Some(args.need_namespace()?)
    } else {
        None
    };
    Ok(McpChange::EditYaml {
        target: ObjectRef {
            context: context.clone(),
            namespace,
            kind,
            name: args.name()?,
        },
        yaml: yaml.to_owned(),
    })
}

fn delivery(tool: ProposeTool, args: &Args, context: &ContextId) -> Result<McpChange, String> {
    let object = DeliveryTarget {
        context: context.clone(),
        namespace: args.need_namespace()?,
        name: args.name()?,
    };
    let flux = || {
        args.named(
            "flux_kind",
            &FluxResourceKind::ALL,
            FluxResourceKind::kind_name,
        )
    };
    Ok(match tool {
        ProposeTool::ArgoRefresh => McpChange::ArgoRefresh {
            app: object,
            kind: if args.flag("hard")? {
                RefreshKind::Hard
            } else {
                RefreshKind::Normal
            },
        },
        ProposeTool::ArgoSync => McpChange::ArgoSync {
            app: object,
            options: SyncOptions {
                prune: args.flag("prune")?,
                dry_run: args.flag("dry_run")?,
                apply_only: args.flag("apply_only")?,
                force: args.flag("force")?,
                replace: args.flag("replace")?,
                server_side_apply: args.flag("server_side_apply")?,
            },
        },
        ProposeTool::FluxReconcile => McpChange::FluxReconcile {
            kind: flux()?,
            object,
        },
        ProposeTool::FluxSuspend => McpChange::FluxSuspend {
            kind: flux()?,
            object,
        },
        ProposeTool::FluxResume => McpChange::FluxResume {
            kind: flux()?,
            object,
        },
        ProposeTool::RolloutAction => McpChange::Rollout {
            action: rollout_action(args.str("action")?)?,
            rollout: object,
        },
        ProposeTool::DeletePod
        | ProposeTool::Scale
        | ProposeTool::Restart
        | ProposeTool::Cordon
        | ProposeTool::Uncordon
        | ProposeTool::Drain
        | ProposeTool::HelmRollback
        | ProposeTool::HelmUninstall
        | ProposeTool::EditYaml => return Err("not a delivery action".to_owned()),
    })
}

fn rollout_action(text: &str) -> Result<RolloutAction, String> {
    Ok(match text {
        "pause" => RolloutAction::Pause,
        "resume" => RolloutAction::Resume,
        "promote" => RolloutAction::Promote,
        "promote_full" => RolloutAction::PromoteFull,
        "abort" => RolloutAction::Abort,
        "retry" => RolloutAction::Retry,
        _ => return Err("action is not one of the Rollouts actions".to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_keys_read_are_the_keys_the_schema_offers() {
        // derived: this design (docs/plans/ai-tools.md): a key the schema offers is read and
        // a key it does not is refused, so the two lists must be the same.
        use super::super::tools::McpTool;
        for tool in McpTool::all() {
            let McpTool::Propose(p) = tool else { continue };
            let mut read: Vec<String> = keys(p).iter().map(|k| (*k).to_owned()).collect();
            let mut offered = McpTool::Propose(p).argument_names();
            read.sort();
            offered.sort();
            assert_eq!(read, offered, "{p:?}");
        }
    }

    #[test]
    fn a_proposal_names_its_context_and_a_valid_target() {
        // derived: decision P6 as built (every call names its context, checked for exposure) and
        // rule A1 (a malformed name is refused before anything is recorded).
        let ok = parse(
            ProposeTool::Scale,
            Some(
                &json!({"context": "staging-eu", "namespace": "payments", "name": "api",
                        "replicas": 0, "why": "drain traffic"}),
            ),
        )
        .unwrap();
        assert_eq!(
            ok.change,
            McpChange::Cluster {
                action: Action::ScaleDeployment { replicas: 0 },
                target: ObjectRef {
                    context: ContextId("staging-eu".to_owned()),
                    namespace: Some("payments".to_owned()),
                    kind: ResourceKind::Deployment,
                    name: "api".to_owned(),
                },
            }
        );
        let missing = parse(
            ProposeTool::Restart,
            Some(&json!({"context": "a", "name": "x", "why": "y"})),
        );
        assert_eq!(missing.unwrap_err(), "namespace is required");
        let node = parse(
            ProposeTool::Drain,
            Some(&json!({"context": "a", "name": "node-1", "why": "y"})),
        )
        .unwrap();
        assert!(
            matches!(node.change, McpChange::Cluster { target, .. } if target.namespace.is_none())
        );
    }

    #[test]
    fn secrets_and_masked_text_cannot_be_proposed_as_yaml() {
        // derived: rule D7 (Secrets never pass through an editor) and the mask of read_yaml.
        let secret = parse(
            ProposeTool::EditYaml,
            Some(
                &json!({"context": "a", "kind": "Secret", "namespace": "n", "name": "x",
                        "yaml": "kind: Secret", "why": "y"}),
            ),
        );
        assert!(secret.is_err());
        let masked = parse(
            ProposeTool::EditYaml,
            Some(
                &json!({"context": "a", "kind": "ConfigMap", "namespace": "n", "name": "x",
                        "yaml": format!("data:\n  url: {MASK}\n"), "why": "y"}),
            ),
        );
        assert!(masked.unwrap_err().contains("mask"));
    }

    #[test]
    fn a_rollback_carries_the_revision_the_client_read() {
        // derived: the assistant's rule (Wave 7): a rollback is bound to the revision read.
        let d = parse(
            ProposeTool::HelmRollback,
            Some(
                &json!({"context": "a", "namespace": "n", "name": "gw", "to": 14,
                        "current_revision": 15, "why": "y"}),
            ),
        )
        .unwrap();
        assert_eq!(d.seen_revision, Some(15));
    }
}
