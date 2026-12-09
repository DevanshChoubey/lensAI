//! KubeletSkew: a node's kubelet against the API server's version, under the Kubernetes version
//! skew policy: a kubelet is never newer than the API server and at most three minors older
//! (two for kubelets below 1.25). Read 2026-12-09 at
//! <https://kubernetes.io/releases/version-skew-policy/>.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::{Cx, Draft, Sink, object, rows, text};
use crate::sre::inputs::Inputs;
use kubecortex_core::ResourceKind;
use kubecortex_core::sre::DetectorKind as D;

/// `(major, minor)` of a version text such as `v1.35.2` or `v1.35.2-eks-abc`.
pub(crate) fn parse_minor(version: &str) -> Option<(u32, u32)> {
    let rest = version.strip_prefix('v').unwrap_or(version);
    let mut parts = rest.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor_text = parts.next()?;
    let digits: String = minor_text
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    Some((major, digits.parse::<u32>().ok()?))
}

pub(super) fn detect(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (nodes, freshness) = match rows(&inputs.nodes) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::KubeletSkew, &format!("nodes: {reason}")),
    };
    let server = match rows(&inputs.server_version) {
        Ok(([v, ..], _)) => v.clone(),
        Ok(([], _)) => {
            return sink.unsupported(D::KubeletSkew, "the API server's version was not given");
        }
        Err(reason) => {
            return sink.unsupported(D::KubeletSkew, &format!("server version: {reason}"));
        }
    };
    let Some((s_major, s_minor)) = parse_minor(&server) else {
        return sink.unsupported(D::KubeletSkew, "the API server's version could not be read");
    };
    let mut unchecked = Vec::new();
    for n in nodes {
        let Some(version) = &n.kubelet_version else {
            unchecked.push(format!(
                "{}: the kubelet has not reported its version",
                n.name
            ));
            continue;
        };
        let Some((k_major, k_minor)) = parse_minor(version) else {
            unchecked.push(format!(
                "{}: kubelet version {version} could not be read",
                n.name
            ));
            continue;
        };
        if k_major != s_major {
            unchecked.push(format!(
                "{}: major version differs from the API server",
                n.name
            ));
            continue;
        }
        let allowed_behind = if k_minor < 25 { 2 } else { 3 };
        let problem = if k_minor > s_minor {
            Some("newer than the API server")
        } else if s_minor - k_minor > allowed_behind {
            Some("too far behind the API server")
        } else {
            None
        };
        if let Some(what) = problem {
            sink.findings.push(
                Draft::open(
                    D::KubeletSkew,
                    object(cx.context, ResourceKind::Node, None, &n.name),
                    freshness,
                )
                .reading(text("Kubelet", version))
                .reading(text("API server", &server))
                .reading(text("Skew", what))
                .build(cx),
            );
        }
    }
    sink.ran(D::KubeletSkew, unchecked);
}
