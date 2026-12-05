//! Everything an object's pane shows beyond its row (Wave 25): folding sections of facts, labels,
//! containers and settings. Worked out in `kubecortex-api` from the whole object, so a field the app
//! has no words for is still listed; the UI only draws it (rule C5). Holds no Secret value
//! (rule D7): a value that comes from a Secret is a reference.

use crate::{ContextId, ObjectRef, PodPhase, PodRow, Tone};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// One object of a kind a custom resource definition adds. The kind's version and plural are the
/// server's to say, so a pane needs only what is on screen.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CustomRef {
    /// The context.
    pub context: ContextId,
    /// The API group, for example `argoproj.io`.
    pub group: String,
    /// The kind, for example `Application`.
    pub kind: String,
    /// The namespace; `None` for a cluster-scoped kind.
    pub namespace: Option<String>,
    /// The object's name.
    pub name: String,
}

/// The object a pane shows in full.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DetailsTarget {
    /// An object of a built-in kind.
    Object(ObjectRef),
    /// An object of a custom kind: what every object has, never its `spec` (rule D7).
    Custom(CustomRef),
}

impl DetailsTarget {
    /// The context the object is in.
    pub fn context(&self) -> &ContextId {
        match self {
            Self::Object(of) => &of.context,
            Self::Custom(of) => &of.context,
        }
    }
}

impl From<&ObjectRef> for DetailsTarget {
    fn from(of: &ObjectRef) -> Self {
        Self::Object(of.clone())
    }
}

/// An object in full, as sections.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ObjectDetails {
    /// The sections, what people need first on top.
    pub sections: Vec<DetailsSection>,
    /// What the object could set and does not (labels, finalizers), said in one line instead of
    /// one empty section each.
    pub not_set: Vec<String>,
}

/// A folding section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailsSection {
    /// The heading.
    pub title: String,
    /// A word at the right of the heading that also says what a closed section holds: a count,
    /// "4, all good", "partial". Empty when there is nothing to add.
    pub gist: String,
    /// The gist's colour, when it is not plain.
    pub tone: Option<Tone>,
    /// Whether it starts open.
    pub open: bool,
    /// What it holds, in order.
    pub parts: Vec<DetailsPart>,
}

/// One part of a section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DetailsPart {
    /// Labelled values in two columns.
    Facts(Vec<DetailsFact>),
    /// Keys and values the user wrote (labels, annotations, environment): either can be long.
    Pairs(Vec<DetailsFact>),
    /// How much of a node is requested.
    Share(ResourceShare),
    /// A small table, its first column the name.
    Table {
        /// The column headings.
        columns: Vec<String>,
        /// The rows, in column order.
        rows: Vec<Vec<DetailsValue>>,
    },
    /// Pods, as the Pods screen lists them.
    Pods(DetailsPods),
    /// One container.
    Container(ContainerSpec),
    /// Something could not be read, and what that leaves unknown. Never drawn as empty (rule A1).
    Missing(String),
    /// A sentence of prose.
    Note(String),
    /// A folding section inside this one.
    Section(DetailsSection),
}

/// The pods an object runs, owns or sends traffic to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailsPods {
    /// The pods, failing ones first, then by name.
    pub pods: Vec<DetailsPod>,
    /// Whether they can be in several namespaces.
    pub by_namespace: bool,
    /// Why no pod has CPU and memory figures; `None` when they were read.
    pub no_usage: Option<String>,
}

/// One pod of a [`DetailsPods`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailsPod {
    /// The pod, as the Pods screen has it.
    pub row: PodRow,
    /// Its status colour.
    pub tone: Tone,
    /// CPU in millicores and memory in bytes, when there is a sample of this pod.
    pub usage: Option<(u64, u64)>,
    /// For a Service: whether it gets traffic, and its address.
    pub endpoint: Option<(bool, String)>,
}

/// The colour of a pod's status: the phase gives the base, and the status word `kubectl get pods`
/// prints can turn a running or pending pod red (`CrashLoopBackOff`). A phase with no word is
/// neutral.
pub fn pod_tone(phase: &PodPhase, status: &str) -> Tone {
    match phase {
        PodPhase::Running if status == "Running" => Tone::Ok,
        PodPhase::Running | PodPhase::Pending if pod_status_is_failing(status) => Tone::Bad,
        // Terminating, ContainerCreating: not simply running.
        PodPhase::Running | PodPhase::Pending | PodPhase::Unknown => Tone::Warn,
        PodPhase::Failed => Tone::Bad,
        PodPhase::Succeeded | PodPhase::Other(_) => Tone::Idle,
    }
}

/// Whether a status word names a failure: one of the waiting and terminated reasons `kubectl get
/// pods` prints.
pub fn pod_status_is_failing(status: &str) -> bool {
    let word = status.strip_prefix("Init:").unwrap_or(status);
    word.starts_with("Err")
        || [
            "BackOff",
            "Error",
            "OOMKilled",
            "Evicted",
            "Invalid",
            "Unknown",
        ]
        .iter()
        .any(|w| word.contains(w))
}

/// One container of a pod or pod template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerSpec {
    /// Its name.
    pub name: String,
    /// Its image as written; empty when the template leaves it to a controller.
    pub image: String,
    /// Its state, for a container of a running pod.
    pub state: Option<(Tone, String)>,
    /// Resources, ports, environment, mounts, probes and the rest.
    pub parts: Vec<DetailsPart>,
}

/// A label and its value, one line per value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailsFact {
    /// The label, or the key the user wrote.
    pub label: String,
    /// The value's lines. Never empty.
    pub lines: Vec<DetailsValue>,
}

/// One line of a value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DetailsValue {
    /// Text as the API has it, whole. The UI may fold it and says so.
    Text(String),
    /// A status word with its colour.
    Status {
        /// The colour.
        tone: Tone,
        /// The word.
        label: String,
    },
    /// A point in time.
    Time(SystemTime),
    /// Another object, with the words around it: `from Secret <checkout-db>, key password`.
    Ref {
        /// The words before the name.
        before: String,
        /// The object's name.
        name: String,
        /// Where the name leads, when the app has a screen for the kind.
        target: Option<ObjectRef>,
        /// The words after the name.
        after: String,
    },
    /// A value that is there and is not shown, with its size and why.
    Withheld {
        /// Its size in bytes.
        bytes: u64,
        /// Why it is not shown.
        reason: String,
    },
    /// Nothing is set, in words ("none set").
    Unset(String),
    /// The value could not be worked out, and why.
    Unknown {
        /// Why.
        reason: String,
    },
}

/// What a [`ResourceShare`] counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShareUnit {
    /// CPU, in millicores.
    Millicores,
    /// Memory, in bytes.
    Bytes,
}

/// What the pods of a node ask for, out of what the node can give to pods.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceShare {
    /// "CPU" or "Memory".
    pub label: String,
    /// What the figures count.
    pub unit: ShareUnit,
    /// The sum of the requests that could be read.
    pub requested: u64,
    /// The sum of the limits that are set and could be read.
    pub limits: u64,
    /// `status.allocatable`, when the node reports it.
    pub allocatable: Option<u64>,
    /// Some pods could not be read: the sums are lower bounds and must be shown as such.
    pub at_least: bool,
}

impl ResourceShare {
    /// The requested share of allocatable in whole percent, rounded down. `None` when the sum is
    /// only a lower bound or allocatable is unknown or zero: a percentage would be a guess.
    pub fn percent(&self) -> Option<u64> {
        let total = self.allocatable.filter(|t| *t > 0 && !self.at_least)?;
        u64::try_from(u128::from(self.requested) * 100 / u128::from(total)).ok()
    }

    /// `3.10 of 3.92 cores, 79%`, or `at least 1.85 of 3.92 cores` for a lower bound.
    pub fn text(&self) -> String {
        let least = if self.at_least { "at least " } else { "" };
        let (used, unit) = self.unit.words(self.requested);
        let Some(total) = self.allocatable else {
            return format!("{least}{used} {unit}; what the node can give is not reported");
        };
        let (all, all_unit) = self.unit.words(total);
        let used = if unit == all_unit {
            used
        } else {
            format!("{used} {unit}")
        };
        match self.percent() {
            Some(percent) => format!("{least}{used} of {all} {all_unit}, {percent}%"),
            None => format!("{least}{used} of {all} {all_unit}"),
        }
    }

    /// The limits in words, for example `6.2 cores`.
    pub fn limits_text(&self) -> String {
        self.unit.text(self.limits)
    }
}

impl ShareUnit {
    /// A figure with its unit, for example `512.0 MiB`.
    pub fn text(self, n: u64) -> String {
        let (n, unit) = self.words(n);
        format!("{n} {unit}")
    }

    /// A figure and its unit. Cores are exact (three decimals at most). Bytes take the largest
    /// binary unit that keeps the number at least 1, with one decimal, cut and not rounded up.
    fn words(self, n: u64) -> (String, &'static str) {
        match self {
            Self::Millicores => {
                let (whole, rest) = (n / 1000, n % 1000);
                let text = if rest == 0 {
                    whole.to_string()
                } else {
                    format!("{whole}.{rest:03}")
                        .trim_end_matches('0')
                        .to_owned()
                };
                (text, "cores")
            }
            Self::Bytes => {
                const UNITS: [(&str, u64); 4] = [
                    ("TiB", 1 << 40),
                    ("GiB", 1 << 30),
                    ("MiB", 1 << 20),
                    ("KiB", 1 << 10),
                ];
                for (name, size) in UNITS {
                    if n >= size {
                        let tenths = u128::from(n) * 10 / u128::from(size);
                        return (format!("{}.{}", tenths / 10, tenths % 10), name);
                    }
                }
                (n.to_string(), "B")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpu(requested: u64, allocatable: Option<u64>, at_least: bool) -> ResourceShare {
        ResourceShare {
            label: "CPU".to_owned(),
            unit: ShareUnit::Millicores,
            requested,
            limits: 6200,
            allocatable,
            at_least,
        }
    }

    // provenance for this module: derived by hand from the doc comments (3100 * 100 / 3920 is
    // 79.08; 1 core is 1000 millicores; 9.5 GiB is 9.5 * 2^30 bytes = 10200547328).
    #[test]
    fn a_complete_sum_has_a_percentage() {
        assert_eq!(
            cpu(3100, Some(3920), false).text(),
            "3.1 of 3.92 cores, 79%"
        );
        assert_eq!(cpu(0, Some(4000), false).text(), "0 of 4 cores, 0%");
        assert_eq!(cpu(3100, Some(3920), false).limits_text(), "6.2 cores");
    }

    #[test]
    fn a_partial_sum_is_a_lower_bound_with_no_percentage() {
        let share = cpu(1850, Some(3920), true);
        assert_eq!(share.percent(), None);
        assert_eq!(share.text(), "at least 1.85 of 3.92 cores");
    }

    #[test]
    fn an_unreported_allocatable_is_said_not_guessed() {
        assert_eq!(
            cpu(5, None, false).text(),
            "0.005 cores; what the node can give is not reported"
        );
        assert_eq!(cpu(5, Some(0), false).percent(), None);
    }

    #[test]
    fn bytes_keep_their_unit() {
        let share = ResourceShare {
            label: "Memory".to_owned(),
            unit: ShareUnit::Bytes,
            requested: 512 << 20,
            limits: 10_200_547_328,
            allocatable: Some(16 << 30),
            at_least: false,
        };
        assert_eq!(share.text(), "512.0 MiB of 16.0 GiB, 3%");
        assert_eq!(share.limits_text(), "9.5 GiB");
    }
}
