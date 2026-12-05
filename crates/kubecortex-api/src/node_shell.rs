//! The node shell: a privileged debug pod on a node and a root shell in it. Opening one is the
//! most dangerous thing the app does, so it goes through the confirmation gate like any write
//! (rule A4): `Api::prepare_node_shell` then `Api::open_node_shell`.

use crate::actions::{Confirmation, ContextGate, gate_refusal};
use kubecortex_core::{ActionRisk, ContextId, DryRun, ObjectRef, ResourceKind};
use serde_yaml::{Mapping, Value};
use std::fmt;

/// The namespace the debug pod runs in. It exists on every cluster and is where the mock's
/// leftover pod lives.
pub const NODE_SHELL_NAMESPACE: &str = "kube-system";
/// The image used when none is set: a small image with `sh` and `nsenter`.
pub const DEFAULT_NODE_SHELL_IMAGE: &str = "busybox:1.36";
/// The label every debug pod carries, so leftovers can be found. Its value is the node name.
pub const NODE_SHELL_LABEL: &str = "kubecortex/node-shell";
/// The standard label naming who manages the pod.
pub const MANAGED_BY_LABEL: &str = "app.kubernetes.io/managed-by";
/// The value of [`MANAGED_BY_LABEL`] on debug pods.
pub const MANAGED_BY_VALUE: &str = "kubecortex";
/// The managed-by value and node-shell label the app set under each name it had before
/// (lensAI, and lens-oss before that), newest first. Pods an older build made carry one pair, so
/// the leftover list still finds them. Each pair counts only whole.
pub(crate) const LEGACY_NODE_SHELL_PAIRS: [(&str, &str); 2] = [
    ("lensai", "lensai/node-shell"),
    ("lens-oss", "lens-oss/node-shell"),
];
const MAX_LABEL_VALUE: usize = 63;

/// What a backend needs to create the debug pod. Built by `Api::prepare_node_shell`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeShellSpec {
    /// The context.
    pub context: ContextId,
    /// The node the pod is pinned to.
    pub node: String,
    /// The pod's name, `lens-node-shell-<node>`.
    pub name: String,
    /// The image to run.
    pub image: String,
}

impl NodeShellSpec {
    /// The pod this spec creates.
    pub fn pod(&self) -> ObjectRef {
        ObjectRef {
            context: self.context.clone(),
            namespace: Some(NODE_SHELL_NAMESPACE.to_owned()),
            kind: ResourceKind::Pod,
            name: self.name.clone(),
        }
    }

    /// The command that opens the root shell: enter the node's namespaces through pid 1.
    pub fn attach_command() -> Vec<String> {
        [
            "nsenter", "-t", "1", "-m", "-u", "-i", "-n", "-p", "--", "sh",
        ]
        .iter()
        .map(|part| (*part).to_owned())
        .collect()
    }

    /// The pod manifest. Privileged with the host's pid, network and ipc namespaces, pinned to
    /// the node with `nodeName` (not a selector, so no scheduler can move it), tolerating every
    /// taint, never restarting.
    pub fn manifest(&self) -> Value {
        let text = |s: &str| Value::String(s.to_owned());
        let map = |pairs: Vec<(&str, Value)>| {
            Value::Mapping(
                pairs
                    .into_iter()
                    .map(|(k, v)| (text(k), v))
                    .collect::<Mapping>(),
            )
        };
        let container = map(vec![
            ("name", text("shell")),
            ("image", text(&self.image)),
            (
                "command",
                Value::Sequence(vec![text("sleep"), text("infinity")]),
            ),
            ("stdin", Value::Bool(true)),
            ("tty", Value::Bool(true)),
            (
                "securityContext",
                map(vec![("privileged", Value::Bool(true))]),
            ),
        ]);
        map(vec![
            ("apiVersion", text("v1")),
            ("kind", text("Pod")),
            (
                "metadata",
                map(vec![
                    ("name", text(&self.name)),
                    ("namespace", text(NODE_SHELL_NAMESPACE)),
                    (
                        "labels",
                        map(vec![
                            (MANAGED_BY_LABEL, text(MANAGED_BY_VALUE)),
                            (NODE_SHELL_LABEL, text(&self.node)),
                        ]),
                    ),
                ]),
            ),
            (
                "spec",
                map(vec![
                    ("nodeName", text(&self.node)),
                    ("hostPID", Value::Bool(true)),
                    ("hostNetwork", Value::Bool(true)),
                    ("hostIPC", Value::Bool(true)),
                    ("restartPolicy", text("Never")),
                    (
                        "tolerations",
                        Value::Sequence(vec![map(vec![("operator", text("Exists"))])]),
                    ),
                    ("containers", Value::Sequence(vec![container])),
                ]),
            ),
        ])
    }
}

/// A node shell ready to confirm. Opaque: only `Api::prepare_node_shell` makes one, so it always
/// carries the node's resource version and the context epoch it was prepared at (rule A5). Not
/// `Clone`: opening consumes it.
#[derive(Debug)]
pub struct NodeShellPlan {
    node: ObjectRef,
    resource_version: String,
    spec: NodeShellSpec,
    dry_run: DryRun,
    effect: String,
    epoch: u64,
    needs_typed_name: bool,
}

impl NodeShellPlan {
    pub(crate) fn new(
        node: ObjectRef,
        resource_version: String,
        spec: NodeShellSpec,
        dry_run: DryRun,
        epoch: u64,
        needs_typed_name: bool,
    ) -> Self {
        let effect = format!(
            "Creates a privileged pod {} in {NODE_SHELL_NAMESPACE} on node {}, running image {}, \
             and opens a root shell in it. The pod shares the node's processes and network. It is \
             deleted when the tab closes.",
            spec.name, node.name, spec.image
        );
        Self {
            node,
            resource_version,
            spec,
            dry_run,
            effect,
            epoch,
            needs_typed_name,
        }
    }

    /// The node.
    pub fn node(&self) -> &ObjectRef {
        &self.node
    }

    /// The pod that would be created.
    pub fn pod(&self) -> ObjectRef {
        self.spec.pod()
    }

    /// The image the pod would run.
    pub fn image(&self) -> &str {
        &self.spec.image
    }

    /// The node's resource version when the plan was prepared.
    pub fn resource_version(&self) -> &str {
        &self.resource_version
    }

    /// What the server's dry run of creating the pod said.
    pub fn dry_run(&self) -> &DryRun {
        &self.dry_run
    }

    /// The sentence naming what opening does.
    pub fn effect(&self) -> &str {
        &self.effect
    }

    /// Opening a node shell is destructive-grade: root on the node.
    pub fn risk(&self) -> ActionRisk {
        ActionRisk::Destructive
    }

    /// Whether the dialog must ask the user to type the node's name.
    pub fn needs_typed_name(&self) -> bool {
        self.needs_typed_name
    }

    pub(crate) fn refusal(
        &self,
        confirmation: &Confirmation,
        gate: &ContextGate,
    ) -> Option<String> {
        gate_refusal(
            &self.node,
            crate::production::ChangeKind::NodeShell,
            self.epoch,
            self.needs_typed_name,
            confirmation,
            gate,
            || self.dry_run_refusal(),
        )
    }

    /// Fails closed: the dry run must have been accepted. A server that offers no dry run for a
    /// pod create is not expected; if it happens the shell is not opened.
    fn dry_run_refusal(&self) -> Option<String> {
        match &self.dry_run {
            DryRun::Accepted { .. } => None,
            DryRun::Rejected(error) => Some(format!(
                "the server's dry run rejected the debug pod: {}",
                error.message
            )),
            DryRun::NotOffered { reason } => Some(format!(
                "a node shell must be dry-run first and no dry run was offered: {reason}"
            )),
        }
    }

    pub(crate) fn into_spec(self) -> NodeShellSpec {
        self.spec
    }
}

/// Builds the spec for a node, or says why it cannot be built.
pub(crate) fn spec_for(
    context: &ContextId,
    node: &str,
    image: &str,
) -> Result<NodeShellSpec, String> {
    if node.is_empty() {
        return Err("a node shell needs a node name".to_owned());
    }
    if node.len() > MAX_LABEL_VALUE {
        return Err(format!(
            "node name {node} is longer than {MAX_LABEL_VALUE} characters, so it cannot be \
             recorded in the debug pod's label and the pod could not be found again"
        ));
    }
    if image.trim().is_empty() || image.contains(char::is_whitespace) {
        return Err("the node shell image must be a single image reference".to_owned());
    }
    let name = format!("lens-node-shell-{node}");
    if name.len() > 253 {
        return Err("the debug pod's name would be too long".to_owned());
    }
    Ok(NodeShellSpec {
        context: context.clone(),
        node: node.to_owned(),
        name,
        image: image.to_owned(),
    })
}

impl fmt::Display for NodeShellSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} on {}", self.name, self.node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> NodeShellSpec {
        spec_for(
            &ContextId("staging-eu".into()),
            "ip-10-4-3-08",
            DEFAULT_NODE_SHELL_IMAGE,
        )
        .unwrap()
    }

    #[test]
    fn the_pod_is_named_for_the_node_and_pinned_to_it() {
        // provenance: derived from docs/plans/wave-5.md step 0: pod `lens-node-shell-<node>` in
        // kube-system, labelled app.kubernetes.io/managed-by=KubeCortex and
        // kubecortex/node-shell=<node>, privileged with host pid, network and ipc, nodeName set.
        let spec = spec();
        assert_eq!(spec.name, "lens-node-shell-ip-10-4-3-08");
        let m = spec.manifest();
        let at = |path: &[&str]| crate::apply::text(&m, path).map(str::to_owned);
        assert_eq!(
            at(&["metadata", "namespace"]).as_deref(),
            Some("kube-system")
        );
        assert_eq!(at(&["spec", "nodeName"]).as_deref(), Some("ip-10-4-3-08"));
        assert_eq!(
            at(&["metadata", "labels", "kubecortex/node-shell"]).as_deref(),
            Some("ip-10-4-3-08")
        );
        assert_eq!(
            at(&["metadata", "labels", "app.kubernetes.io/managed-by"]).as_deref(),
            Some("kubecortex")
        );
        assert_eq!(m["spec"]["hostPID"], Value::Bool(true));
        assert_eq!(m["spec"]["hostNetwork"], Value::Bool(true));
        assert_eq!(m["spec"]["hostIPC"], Value::Bool(true));
        assert_eq!(
            m["spec"]["containers"][0]["securityContext"]["privileged"],
            Value::Bool(true)
        );
    }

    #[test]
    fn a_node_name_that_cannot_be_a_label_value_is_refused() {
        // provenance: derived from the Kubernetes label rules: a value is at most 63 characters.
        let long = "n".repeat(64);
        assert!(spec_for(&ContextId("c".into()), &long, "busybox:1.36").is_err());
        assert!(spec_for(&ContextId("c".into()), "", "busybox:1.36").is_err());
        assert!(spec_for(&ContextId("c".into()), "n1", "bad image").is_err());
    }
}
