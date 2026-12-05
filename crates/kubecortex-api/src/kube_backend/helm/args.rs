//! The arguments `helm` is started with (rules A4, A5).
//!
//! Flags come from the Helm documentation, read 2026-11-29:
//! - Helm 3, `https://helm.sh/docs/v3/helm/helm_rollback/`: `--dry-run` is a switch ("simulate a
//!   rollback"); `helm_uninstall` likewise ("simulate an uninstall").
//! - Helm 4, `https://helm.sh/docs/helm/helm_rollback/`: `--dry-run string[="unset"]` taking
//!   `none`, `client` or `server`; `helm_uninstall`'s `--dry-run` is a switch.
//!
//! No other flag is passed: no `--wait`, no `--keep-history`, no `--force`, no `--timeout`, so
//! Helm's defaults apply and a run is never forced or retried (rules A1, A4, A5). The release
//! name, namespace and revision are validated here, so none can be read by Helm as a flag.

use kubecortex_core::{HelmOp, ReleaseRef};
use kubecortex_kube::helm_cli::{rollback_args, uninstall_args};

/// The Helm major versions that are supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Major {
    Three,
    Four,
}

impl Major {
    pub(super) fn from_number(major: u8) -> Option<Self> {
        match major {
            3 => Some(Self::Three),
            4 => Some(Self::Four),
            _ => None,
        }
    }
}

/// Helm refuses a release name longer than this (`pkg/chartutil/validate_name.go`,
/// `maxReleaseNameLen`).
const MAX_RELEASE_NAME: usize = 53;

fn label_ok(text: &str, max: usize) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= max
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'.')
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
}

/// Whether the release can be named on a command line and in a label selector: a release name is
/// a DNS-1123 name of at most 53 characters (Helm's limit), a namespace a DNS-1123 label of at
/// most 63. Neither can start with `-`.
pub(super) fn validate(release: &ReleaseRef, op: HelmOp) -> Result<(), String> {
    if !label_ok(&release.name, MAX_RELEASE_NAME) {
        return Err("the release name is not a valid Kubernetes name".to_owned());
    }
    if !label_ok(&release.namespace, 63) || release.namespace.contains('.') {
        return Err("the release namespace is not a valid Kubernetes namespace name".to_owned());
    }
    if let HelmOp::Rollback { to } = op
        && to < 1
    {
        return Err("a rollback needs a revision of 1 or more".to_owned());
    }
    Ok(())
}

/// The arguments for `op`, with the dry-run flag for `major` when `dry_run` is set.
pub(super) fn build(release: &ReleaseRef, op: HelmOp, major: Major, dry_run: bool) -> Vec<String> {
    let namespace = Some(release.namespace.as_str());
    let mut args = match op {
        HelmOp::Rollback { to } => rollback_args(&release.name, to, namespace),
        HelmOp::Uninstall => uninstall_args(&release.name, namespace),
    };
    if dry_run {
        args.push(dry_run_flag(op, major).to_owned());
    }
    args
}

/// Helm 4's rollback takes the mode in one argument (`--dry-run=server`, never a bare
/// `--dry-run`, whose value would be `unset`); everything else is the switch.
pub(super) fn dry_run_flag(op: HelmOp, major: Major) -> &'static str {
    match (op, major) {
        (HelmOp::Rollback { .. }, Major::Four) => "--dry-run=server",
        (HelmOp::Rollback { .. }, Major::Three)
        | (HelmOp::Uninstall, Major::Three | Major::Four) => "--dry-run",
    }
}

/// What the accepted dry run says about itself. It names the flag, because that is what the
/// user can check, and claims nothing about what Helm printed (rule D7).
pub(super) fn dry_run_summary(release: &ReleaseRef, op: HelmOp, major: Major) -> String {
    let (helm, what) = match major {
        Major::Three => ("Helm 3", "dry run"),
        Major::Four => ("Helm 4", "dry run"),
    };
    let flag = dry_run_flag(op, major);
    let mode = if flag == "--dry-run=server" {
        "a server-side"
    } else {
        "a"
    };
    match op {
        HelmOp::Rollback { to } => format!(
            "{helm} accepted {mode} {what} (helm rollback {} {to} {flag}) and changed nothing",
            release.name
        ),
        HelmOp::Uninstall => format!(
            "{helm} accepted {mode} {what} (helm uninstall {} {flag}) and changed nothing",
            release.name
        ),
    }
}
