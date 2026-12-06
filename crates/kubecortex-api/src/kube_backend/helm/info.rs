//! Finding `helm` and its major version (rule A1: a missing or unsupported helm is its own
//! result, not an error and not a guess).

use super::args::Major;
use kubecortex_core::{HelmBlock, HelmInfo};
use kubecortex_kube::helm_cli::version_args;
use kubecortex_kube::path_lookup::find_executable;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
const HINT: &str = "Install Helm 3 or 4";

/// A `helm` that can be run.
pub(super) struct Tool {
    pub(super) path: PathBuf,
    pub(super) major: Major,
}

fn no_helm(detail: &str) -> HelmBlock {
    HelmBlock::NoHelm {
        install_hint: if detail.is_empty() {
            HINT.to_owned()
        } else {
            format!("{HINT}; {detail}")
        },
    }
}

/// Reads `helm version --short` output such as `v3.19.0+g1234567`: the version without its build
/// metadata, and the major.
pub(super) fn parse_version(output: &str) -> Option<(String, u64)> {
    let first = output.lines().next()?.trim();
    let version = first.split('+').next()?;
    let digits = version.strip_prefix('v')?;
    let major = digits.split('.').next()?;
    let number: u64 = major.parse().ok()?;
    digits
        .contains('.')
        .then(|| (version.chars().take(64).collect(), number))
}

/// Looks for `helm` in `path_var` and asks it for its version. Cancelled when dropped.
pub(super) async fn find(path_var: &OsStr) -> Result<(HelmInfo, Tool), HelmBlock> {
    let Some(path) = find_executable("helm", path_var) else {
        return Err(no_helm("no helm program was found on PATH"));
    };
    let output = tokio::time::timeout(
        VERSION_TIMEOUT,
        tokio::process::Command::new(&path)
            .args(version_args())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await;
    let output = match output {
        Ok(Ok(output)) if output.status.success() => output,
        Ok(Ok(_) | Err(_)) | Err(_) => {
            return Err(no_helm(
                "helm was found on PATH but did not report a version",
            ));
        }
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let Some((version, major)) = parse_version(&text) else {
        return Err(no_helm(
            "helm was found on PATH but its version could not be read",
        ));
    };
    let supported = u8::try_from(major).ok().and_then(Major::from_number);
    let Some(supported) = supported else {
        return Err(no_helm(&format!(
            "helm {version} was found on PATH and is not supported"
        )));
    };
    let info = HelmInfo {
        path: path.display().to_string(),
        major: u8::try_from(major).unwrap_or(u8::MAX),
        version,
    };
    Ok((
        info,
        Tool {
            path,
            major: supported,
        },
    ))
}
