//! An External URL for the metrics source (Wave 36, design section 8): the address checks,
//! `SigV4` signing, the AWS profile reader, the keychain items and the HTTP client. Configuration
//! lives in `kubecortex-core` (`ExternalPrometheus`); secrets only here and in the OS keychain.

pub(crate) mod aws_profile;
pub(crate) mod client;
pub(crate) mod secret;
pub(crate) mod secrets;
pub(crate) mod sigv4;
#[cfg(test)]
pub(crate) mod test_server;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The Offline switch as the External URL client sees it (design section 8, rule D6): while it is
/// on, nothing is sent to a typed address. Clones share one flag. The app has no Offline switch
/// yet; the one built later holds this gate and calls [`OfflineGate::set`].
#[derive(Debug, Clone, Default)]
pub struct OfflineGate(Arc<AtomicBool>);

impl OfflineGate {
    /// A gate that is off.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Turns Offline on or off.
    pub fn set(&self, on: bool) {
        self.0.store(on, Ordering::SeqCst);
    }

    /// Whether Offline is on.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Why an address cannot be used.
///
/// A URL with a user name or password is refused because it would put the password in
/// `settings.toml` (rule D7); use the Basic or Bearer choice, which keeps it in the keychain.
///
/// # Errors
///
/// The reason, in words for the user.
pub(crate) fn validate_url(text: &str) -> Result<(), String> {
    let url = reqwest::Url::parse(text).map_err(|e| format!("not a URL ({e})"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("the address must start with http:// or https://".to_owned());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("the address has no host".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(
            "the address carries a user name or password; choose Basic authentication, which \
             keeps the password in the keychain"
                .to_owned(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_url;

    #[test]
    fn addresses_are_http_with_a_host_and_no_credentials() {
        // provenance: derived from the design (section 8, rule D7): a password in the URL would
        // reach settings.toml.
        assert!(validate_url("https://metrics.example.com/prometheus").is_ok());
        assert!(validate_url("http://10.0.0.5:9090").is_ok());
        assert!(validate_url("https://reader:hunter2@metrics.example.com").is_err());
        assert!(validate_url("https://reader@metrics.example.com").is_err());
        assert!(validate_url("ftp://metrics.example.com").is_err());
        assert!(validate_url("metrics.example.com").is_err());
        assert!(validate_url("").is_err());
    }
}

pub use secret::Secret as ExternalSecret;

/// What every External URL request needs: the sender (with the Offline gate), the keychain and
/// where the AWS files are.
#[derive(Clone)]
pub(crate) struct ExternalEnv {
    /// Sends requests.
    pub sender: client::Sender,
    /// The keychain.
    pub items: Arc<dyn secrets::Items>,
    /// The AWS files; `None` finds them from the environment when a profile is read.
    pub aws: Option<aws_profile::AwsFiles>,
}

impl ExternalEnv {
    /// The app's: the OS keychain and the AWS files where the AWS tools look.
    pub(crate) fn new(gate: OfflineGate, clock: Arc<dyn kubecortex_core::Clock>) -> Self {
        Self {
            sender: client::Sender::new(gate, clock, true),
            items: Arc::new(secrets::OsItems),
            aws: None,
        }
    }

    /// The credentials for `auth` on `context`, read off the calling thread (the keychain and the
    /// AWS files block).
    pub(crate) async fn credentials(
        &self,
        auth: &kubecortex_core::ExternalAuth,
        context: &str,
        typed: Option<secret::Secret>,
    ) -> Result<secrets::Credentials, secrets::CredentialError> {
        let (items, aws) = (Arc::clone(&self.items), self.aws.clone());
        let (auth, context) = (auth.clone(), context.to_owned());
        tokio::task::spawn_blocking(move || {
            let files = aws.or_else(aws_profile::AwsFiles::from_env);
            secrets::resolve(&auth, &context, typed, items.as_ref(), files.as_ref())
        })
        .await
        .unwrap_or_else(|_| {
            Err(secrets::CredentialError::Keychain(
                secrets::KeyError::Failed {
                    reason: "the credential read was cancelled".to_owned(),
                },
            ))
        })
    }
}
