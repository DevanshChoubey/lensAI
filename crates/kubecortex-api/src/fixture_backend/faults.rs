//! What a context's watches do in one namespace (Wave 23), for the states a scope of several
//! namespaces can be in. A watch of the whole cluster ignores these.

use super::{Gate, Scenario, Step};
use kubecortex_core::QueryErrorKind;

/// How one namespace answers, whatever the script of the watch says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamespaceFault {
    /// RBAC refuses every list there.
    Refused,
    /// The lists arrive, then the watches lose their connection.
    Dropped,
    /// No answer comes until a test opens the gate; then it is as scripted.
    Silent(Gate),
}

impl Scenario {
    /// The script of a watch of `namespace`, or of the whole cluster without one.
    pub(super) fn script<T: Clone>(
        &self,
        steps: &[Step<T>],
        namespace: Option<&String>,
    ) -> Vec<Step<T>> {
        let fault = namespace.and_then(|ns| self.namespace_faults.get(ns));
        let mut out = steps.to_vec();
        match fault {
            None => {}
            Some(NamespaceFault::Refused) => {
                out = vec![Step::Failed(
                    QueryErrorKind::Forbidden,
                    "the account may not list this namespace".to_owned(),
                )];
            }
            Some(NamespaceFault::Dropped) => out.push(Step::Dropped),
            Some(NamespaceFault::Silent(gate)) => out.insert(0, Step::Until(gate.clone())),
        }
        out
    }
}
