//! Certificates (Wave 39b, feature 8): the one-shot read of the TLS Secrets' `tls.crt` and of
//! the Ingresses that name them, and the report over both. The Secrets screen and the Secret
//! pane take their rows from the same [`CertificateReport`], so a count on one cannot differ
//! from the other.

use super::reads::stamp_snapshot;
use super::{Api, Ticket};
use kubecortex_core::sre::{Presence, ReferenceKind};
use kubecortex_core::{
    CertificateReport, ContextId, IngressUse, IngressUses, QueryResult, ReadScope, ResourceKind,
    TlsSecrets, certificate_report,
};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// What the Certificates view reads: the certificates, and which Ingresses use the Secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateReads {
    /// The `tls.crt` of each TLS Secret (IR-15).
    pub secrets: QueryResult<TlsSecrets>,
    /// The Ingresses that name a Secret (IR-5); `Unknown` when that read failed.
    pub uses: IngressUses,
}

fn uses_of(result: &QueryResult<Vec<kubecortex_core::sre::ReferenceCheck>>) -> IngressUses {
    match result {
        QueryResult::Value(found) => {
            let mut map: BTreeMap<(String, String), Vec<IngressUse>> = BTreeMap::new();
            for r in &found.value {
                let (ResourceKind::Ingress, ReferenceKind::Secret, Some(namespace)) =
                    (r.from.kind, r.to_kind, r.to_namespace.as_ref())
                else {
                    continue;
                };
                // A reference to a Secret that is not there is not a use of any certificate.
                if matches!(r.presence, Presence::Missing) {
                    continue;
                }
                let from = IngressUse {
                    namespace: r.from.namespace.clone().unwrap_or_default(),
                    name: r.from.name.clone(),
                };
                let list = map
                    .entry((namespace.clone(), r.to_name.clone()))
                    .or_default();
                if !list.contains(&from) {
                    list.push(from);
                }
            }
            for list in map.values_mut() {
                list.sort();
            }
            IngressUses::Known(map)
        }
        QueryResult::Unsupported { reason } => IngressUses::Unknown {
            reason: format!("Ingresses were not read: {reason}"),
        },
        QueryResult::Error(e) => IngressUses::Unknown {
            reason: format!("Ingresses were not read: {}", e.message),
        },
    }
}

impl Api {
    /// Reads the TLS Secrets' certificates and the Ingress references, once.
    pub fn certificate_reads(
        &self,
        context: &ContextId,
        scope: &ReadScope,
    ) -> Ticket<CertificateReads> {
        let span = tracing::info_span!("certificate_reads", context = %context);
        let secrets = self.backend.tls_certificates(context, scope.clone());
        let references = self.backend.references(context, scope.clone());
        let clock = std::sync::Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            let (secrets, references) = futures::join!(secrets, references);
            CertificateReads {
                secrets: stamp_snapshot(secrets, clock.as_ref()),
                uses: uses_of(&references),
            }
        })
    }

    /// The report over what was read: expiry against `now`, the window of the SRE detector
    /// `CertificateExpiry` (30 days), soonest first. Pure: no call is made. `None` when the
    /// Secrets could not be read (the caller shows that read's own answer).
    pub fn certificate_report(
        &self,
        reads: &CertificateReads,
        now: SystemTime,
    ) -> Option<CertificateReport> {
        let QueryResult::Value(secrets) = &reads.secrets else {
            return None;
        };
        // A clock outside jiff's range is no time at all: nothing is reported against it.
        let now = jiff::Timestamp::try_from(now).ok()?;
        let window = crate::sre::Thresholds::default().certificate_window;
        Some(certificate_report(&secrets.value, &reads.uses, now, window))
    }
}
