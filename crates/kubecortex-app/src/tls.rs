//! The process-wide TLS crypto provider. `kubecortex-api`'s HTTP client is built without one (a library
//! never picks it), so the application installs the `ring` provider once at start, before any TLS
//! use. Without it a provider that needs TLS reports a typed error instead of connecting.

/// Installs the `ring` crypto provider as the process default if none is installed yet. Safe to
/// call any number of times, and from any thread: a provider that is already installed (by an
/// earlier call or by anything else) is left as it is.
pub fn install_crypto_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_some() {
        return;
    }
    // `install_default` fails only when another thread installed one first; either way a default
    // exists afterwards, which is all that is needed.
    let _ = rustls::crypto::ring::default_provider().install_default();
}

#[cfg(test)]
mod tests {
    use super::install_crypto_provider;

    #[test]
    fn install_is_idempotent_and_leaves_a_default() {
        // provenance: derived from rustls 0.23's `CryptoProvider` docs: `get_default` is `None`
        // until a provider is installed, and `install_default` errors on a second install; the
        // close-out item 3 asks for a call that is safe to repeat and leaves one installed.
        install_crypto_provider();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
        install_crypto_provider();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }
}
