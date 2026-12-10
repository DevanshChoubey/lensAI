//! The Certificates inputs of the staging-eu demo (Wave 39b): the `tls.crt` of its three TLS
//! Secrets, from the PEM fixtures in `testdata/certs/` (fictional, made locally with openssl; see
//! `generate.sh` there). The dates are chosen against `fixture_epoch()`, so against the demo
//! clock `payments-gateway-tls` has 6 days left (inside the 30-day window), `edge-proxy-tls` 31
//! and `checkout-api-tls` 83, as the mock shows them. Only the certificate is here, never a key.

use kubecortex_core::{TlsSecretCrt, TlsSecrets};

/// A fixture PEM file's text, as bytes.
macro_rules! pem {
    ($file:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../testdata/certs/",
            $file
        ))
        .to_vec()
    };
}

/// A TLS Secret that holds a PEM bundle.
pub(crate) fn secret(namespace: &str, name: &str, crt: Option<Vec<u8>>) -> TlsSecretCrt {
    TlsSecretCrt {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        crt,
    }
}

/// The three TLS Secrets of the demo, sorted by namespace and name.
pub(super) fn staging_eu() -> TlsSecrets {
    TlsSecrets {
        secrets: vec![
            secret(
                "checkout",
                "checkout-api-tls",
                Some(pem!("checkout-leaf.pem")),
            ),
            secret("ingress", "edge-proxy-tls", Some(pem!("shop-chain.pem"))),
            secret(
                "payments",
                "payments-gateway-tls",
                Some(pem!("pay-chain.pem")),
            ),
        ],
    }
}

/// Further fixture bundles for tests and renders: an expired certificate, a certificate with only
/// SAN names, and bytes that are not a certificate.
pub(crate) fn extra() -> Vec<TlsSecretCrt> {
    vec![
        secret("batch", "legacy-batch-tls", Some(pem!("old-chain.pem"))),
        secret(
            "staging",
            "wildcard-staging-tls",
            Some(pem!("wild-chain.pem")),
        ),
        secret(
            "monitoring",
            "dash-tls",
            Some(b"this is not a certificate".to_vec()),
        ),
    ]
}
