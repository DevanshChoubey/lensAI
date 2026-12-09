//! The keychain items of an External URL and turning a configured auth into credentials
//! (rule D7: tokens, passwords and secret keys live in the OS keychain only).
//!
//! One item per context and kind. The real keychain is never touched by a test (rule E4); the
//! tests use `MemoryItems`, which is the same trait over a map.

use super::aws_profile::{AwsFiles, ProfileError, read_profile};
use super::secret::Secret;
use super::sigv4::Keys;
use kubecortex_core::{AwsCredentials, ExternalAuth};
#[cfg(test)]
use std::collections::BTreeMap;
#[cfg(test)]
use std::sync::{Mutex, PoisonError};

/// The keychain service every item of this feature is under.
const SERVICE: &str = "kubecortex-ai-prometheus";

/// Which secret an auth kind keeps in the keychain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SecretKind {
    /// The bearer token.
    BearerToken,
    /// The basic password.
    BasicPassword,
    /// The AWS secret access key (of an access key pair).
    AwsSecretKey,
}

impl SecretKind {
    const ALL: [Self; 3] = [Self::BearerToken, Self::BasicPassword, Self::AwsSecretKey];

    fn name(self) -> &'static str {
        match self {
            Self::BearerToken => "bearer-token",
            Self::BasicPassword => "basic-password",
            Self::AwsSecretKey => "aws-secret-access-key",
        }
    }

    /// The secret `auth` needs, if any.
    pub(crate) fn of(auth: &ExternalAuth) -> Option<Self> {
        match auth {
            ExternalAuth::None => None,
            ExternalAuth::Bearer => Some(Self::BearerToken),
            ExternalAuth::Basic { .. } => Some(Self::BasicPassword),
            ExternalAuth::SigV4 { credentials, .. } => match credentials {
                AwsCredentials::Profile { .. } => None,
                AwsCredentials::Keys { .. } => Some(Self::AwsSecretKey),
            },
        }
    }
}

/// Why the keychain gave nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum KeyError {
    /// There is no keychain (no secret service, locked, denied).
    #[error("the system keychain is not available: {reason}")]
    Unavailable {
        /// The reason the keychain gave.
        reason: String,
    },
    /// The keychain failed.
    #[error("the system keychain failed: {reason}")]
    Failed {
        /// The reason the keychain gave.
        reason: String,
    },
}

/// A keychain, by account. The OS one in the app, a map in tests.
pub(crate) trait Items: Send + Sync {
    /// The item, `None` when there is none.
    fn get(&self, account: &str) -> Result<Option<Secret>, KeyError>;
    /// Writes the item.
    fn set(&self, account: &str, value: &Secret) -> Result<(), KeyError>;
    /// Deletes the item; none is fine.
    fn delete(&self, account: &str) -> Result<(), KeyError>;
}

fn account(context: &str, kind: SecretKind) -> String {
    format!("{context}|{}", kind.name())
}

/// Reads one secret of `context`.
pub(crate) fn load(
    items: &dyn Items,
    context: &str,
    kind: SecretKind,
) -> Result<Option<Secret>, KeyError> {
    items.get(&account(context, kind))
}

/// Saves one secret of `context`.
pub(crate) fn save(
    items: &dyn Items,
    context: &str,
    kind: SecretKind,
    value: &Secret,
) -> Result<(), KeyError> {
    items.set(&account(context, kind), value)
}

/// Deletes every secret of `context` (a context that no longer uses External URL).
pub(crate) fn forget(items: &dyn Items, context: &str) -> Result<(), KeyError> {
    forget_except(items, context, None)
}

/// Deletes the secrets of `context` other than `keep`'s (the auth kind changed, so the old
/// secret must not stay in the keychain). The first failure is returned after all were tried.
pub(crate) fn forget_except(
    items: &dyn Items,
    context: &str,
    keep: Option<SecretKind>,
) -> Result<(), KeyError> {
    let mut first = None;
    for kind in SecretKind::ALL {
        if Some(kind) == keep {
            continue;
        }
        if let Err(error) = items.delete(&account(context, kind)) {
            first.get_or_insert(error);
        }
    }
    first.map_or(Ok(()), Err)
}

/// What a request is signed or authorised with.
#[derive(Debug, Clone)]
pub(crate) enum Credentials {
    /// Nothing.
    None,
    /// A bearer token.
    Bearer(Secret),
    /// A user and password.
    Basic {
        /// The user.
        user: String,
        /// The password.
        password: Secret,
    },
    /// `SigV4` keys for a region.
    SigV4 {
        /// The region.
        region: String,
        /// The keys.
        keys: Keys,
    },
}

/// Why credentials could not be gathered; nothing was sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum CredentialError {
    /// The keychain has no item for this auth.
    #[error("no {what} is saved in the system keychain for this context; enter it and save")]
    Missing {
        /// What is missing (`bearer token`, `password`, `secret access key`).
        what: &'static str,
    },
    /// The keychain could not be read.
    #[error(transparent)]
    Keychain(#[from] KeyError),
    /// The AWS profile gave no keys.
    #[error(transparent)]
    Profile(#[from] ProfileError),
    /// The AWS files cannot be located (no home directory).
    #[error("the AWS credentials files cannot be located: no home directory")]
    NoAwsFiles,
}

/// The credentials for `auth` on `context`: `typed` (what the user just entered, for the Test
/// button) wins over the keychain item.
///
/// # Errors
///
/// [`CredentialError`] naming what is missing or unreadable.
pub(crate) fn resolve(
    auth: &ExternalAuth,
    context: &str,
    typed: Option<Secret>,
    items: &dyn Items,
    aws: Option<&AwsFiles>,
) -> Result<Credentials, CredentialError> {
    let secret = |kind: SecretKind, what: &'static str| -> Result<Secret, CredentialError> {
        match typed {
            Some(value) => Ok(value),
            None => load(items, context, kind)?.ok_or(CredentialError::Missing { what }),
        }
    };
    Ok(match auth {
        ExternalAuth::None => Credentials::None,
        ExternalAuth::Bearer => {
            Credentials::Bearer(secret(SecretKind::BearerToken, "bearer token")?)
        }
        ExternalAuth::Basic { user } => Credentials::Basic {
            user: user.clone(),
            password: secret(SecretKind::BasicPassword, "password")?,
        },
        ExternalAuth::SigV4 {
            region,
            credentials,
        } => Credentials::SigV4 {
            region: region.clone(),
            keys: match credentials {
                AwsCredentials::Profile { name } => {
                    read_profile(aws.ok_or(CredentialError::NoAwsFiles)?, name)?
                }
                AwsCredentials::Keys { access_key_id } => Keys {
                    access_key_id: access_key_id.clone(),
                    secret_access_key: secret(SecretKind::AwsSecretKey, "secret access key")?,
                    session_token: None,
                },
            },
        },
    })
}

/// An in-memory keychain, for tests.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct MemoryItems {
    items: Mutex<BTreeMap<String, String>>,
}

#[cfg(test)]
impl MemoryItems {
    /// The accounts held, sorted (tests look for what was kept and what was not).
    #[cfg(test)]
    pub(crate) fn accounts(&self) -> Vec<String> {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }
}

#[cfg(test)]
impl Items for MemoryItems {
    fn get(&self, account: &str) -> Result<Option<Secret>, KeyError> {
        Ok(self
            .items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(account)
            .map(|v| Secret::new(v.clone())))
    }

    fn set(&self, account: &str, value: &Secret) -> Result<(), KeyError> {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(account.to_owned(), value.expose().to_owned());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), KeyError> {
        self.items
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(account);
        Ok(())
    }
}

/// The real keychain, through `keyring`. Never called by a test (rule E4).
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct OsItems;

impl OsItems {
    fn entry(account: &str) -> Result<keyring::Entry, KeyError> {
        if let Err(error) = keyring::Entry::store_status() {
            return Err(KeyError::Unavailable {
                reason: error.to_string(),
            });
        }
        keyring::Entry::new(SERVICE, account).map_err(|error| KeyError::Failed {
            reason: error.to_string(),
        })
    }

    /// keyring marks its error enum non-exhaustive, so a variant added later falls to `Failed`,
    /// a failure that names itself and never a silent success.
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "keyring's Error is non_exhaustive, so a wildcard is required (rule A3 is for our enums)"
    )]
    fn failed(error: &keyring::Error) -> KeyError {
        let reason = error.to_string();
        match error {
            keyring::Error::NoStorageAccess(_) | keyring::Error::NoDefaultStore => {
                KeyError::Unavailable { reason }
            }
            _ => KeyError::Failed { reason },
        }
    }
}

impl Items for OsItems {
    fn get(&self, account: &str) -> Result<Option<Secret>, KeyError> {
        match Self::entry(account)?.get_password() {
            Ok(text) => Ok(Some(Secret::new(text))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(Self::failed(&error)),
        }
    }

    fn set(&self, account: &str, value: &Secret) -> Result<(), KeyError> {
        Self::entry(account)?
            .set_password(value.expose())
            .map_err(|e| Self::failed(&e))
    }

    fn delete(&self, account: &str) -> Result<(), KeyError> {
        match Self::entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(Self::failed(&error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bearer() -> ExternalAuth {
        ExternalAuth::Bearer
    }

    #[test]
    fn a_saved_secret_is_read_back_per_context_and_kind() {
        // provenance: derived from rule D7 and the design (one keychain item per context and kind).
        let items = MemoryItems::default();
        save(
            &items,
            "prod-eu",
            SecretKind::BearerToken,
            &Secret::new("t1"),
        )
        .unwrap();
        save(&items, "dev", SecretKind::BearerToken, &Secret::new("t2")).unwrap();
        let got = resolve(&bearer(), "prod-eu", None, &items, None).unwrap();
        assert!(matches!(got, Credentials::Bearer(s) if s.expose() == "t1"));
        assert!(matches!(
            resolve(&bearer(), "other", None, &items, None),
            Err(CredentialError::Missing {
                what: "bearer token"
            })
        ));
    }

    #[test]
    fn what_the_user_typed_wins_over_the_keychain_and_writes_nothing() {
        // provenance: derived from the design: Test works on typed, unsaved credentials.
        let items = MemoryItems::default();
        save(
            &items,
            "c",
            SecretKind::BasicPassword,
            &Secret::new("saved"),
        )
        .unwrap();
        let auth = ExternalAuth::Basic {
            user: "reader".to_owned(),
        };
        let got = resolve(&auth, "c", Some(Secret::new("typed")), &items, None).unwrap();
        assert!(matches!(got, Credentials::Basic { password, .. } if password.expose() == "typed"));
        assert_eq!(items.accounts(), vec!["c|basic-password".to_owned()]);
    }

    #[test]
    fn forgetting_a_context_removes_every_kind() {
        let items = MemoryItems::default();
        for kind in SecretKind::ALL {
            save(&items, "c", kind, &Secret::new("x")).unwrap();
        }
        save(&items, "other", SecretKind::BearerToken, &Secret::new("y")).unwrap();
        forget(&items, "c").unwrap();
        assert_eq!(items.accounts(), vec!["other|bearer-token".to_owned()]);
    }

    #[test]
    fn sigv4_keys_take_the_secret_from_the_keychain_and_the_id_from_the_setting() {
        let items = MemoryItems::default();
        save(
            &items,
            "c",
            SecretKind::AwsSecretKey,
            &Secret::new("example-secret"),
        )
        .unwrap();
        let auth = ExternalAuth::SigV4 {
            region: "eu-west-1".to_owned(),
            credentials: AwsCredentials::Keys {
                access_key_id: "EXAMPLEKEYID000000".to_owned(),
            },
        };
        let Credentials::SigV4 { region, keys } = resolve(&auth, "c", None, &items, None).unwrap()
        else {
            panic!("expected SigV4");
        };
        assert_eq!(region, "eu-west-1");
        assert_eq!(keys.access_key_id, "EXAMPLEKEYID000000");
        assert_eq!(keys.secret_access_key.expose(), "example-secret");
    }

    #[test]
    fn no_error_or_debug_text_carries_a_secret() {
        // provenance: derived from rule D7: errors and Debug output name what is wrong, never the
        // value.
        let items = MemoryItems::default();
        let creds = Credentials::Basic {
            user: "reader".to_owned(),
            password: Secret::new("example-password"),
        };
        assert!(!format!("{creds:?}").contains("example-password"));
        let error = resolve(&ExternalAuth::Bearer, "c", None, &items, None).unwrap_err();
        assert!(!error.to_string().contains("example"));
    }
}
