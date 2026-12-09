//! A named AWS profile, read from the shared credentials and config files by a small hand-written
//! parser (design section 8). Read each time a request is signed and kept nowhere.
//!
//! Only static keys are used. A profile that needs a role, SSO, a credential process or a web
//! identity token is [`ProfileError::Unsupported`] and nothing is ever executed or fetched.

use super::secret::Secret;
use super::sigv4::Keys;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Where the AWS files are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AwsFiles {
    /// The credentials file (`~/.aws/credentials`).
    pub credentials: PathBuf,
    /// The config file (`~/.aws/config`).
    pub config: PathBuf,
}

impl AwsFiles {
    /// The files as the AWS tools find them: `AWS_SHARED_CREDENTIALS_FILE` and `AWS_CONFIG_FILE`,
    /// else `.aws/credentials` and `.aws/config` in the home directory. `None` without a home.
    pub(crate) fn from_env() -> Option<Self> {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = || {
            var("HOME")
                .or_else(|| var("USERPROFILE"))
                .map(|home| home.join(".aws"))
        };
        let credentials = match var("AWS_SHARED_CREDENTIALS_FILE") {
            Some(path) => path,
            None => home()?.join("credentials"),
        };
        let config = match var("AWS_CONFIG_FILE") {
            Some(path) => path,
            None => home()?.join("config"),
        };
        Some(Self {
            credentials,
            config,
        })
    }
}

/// Why a profile gave no keys. Never carries file contents.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ProfileError {
    /// Neither file has the profile.
    #[error("the AWS profile `{name}` is in neither the credentials nor the config file")]
    NotFound {
        /// The profile asked for.
        name: String,
    },
    /// The profile is there but not made of static keys.
    #[error(
        "the AWS profile `{name}` uses `{setting}`, which KubeCortex AI does not support; use a profile with an access key pair"
    )]
    Unsupported {
        /// The profile.
        name: String,
        /// The setting that makes it unsupported.
        setting: String,
    },
    /// The profile lacks a key.
    #[error("the AWS profile `{name}` has no `{key}`")]
    Incomplete {
        /// The profile.
        name: String,
        /// The missing key.
        key: &'static str,
    },
    /// A file exists and cannot be read.
    #[error("the AWS file {path} cannot be read: {reason}")]
    Unreadable {
        /// The file.
        path: String,
        /// The operating system's reason.
        reason: String,
    },
}

/// Settings that make a profile something other than a static key pair.
const UNSUPPORTED: [&str; 8] = [
    "role_arn",
    "source_profile",
    "credential_source",
    "credential_process",
    "web_identity_token_file",
    "sso_session",
    "sso_start_url",
    "sso_account_id",
];

/// The `key = value` pairs of every section of an INI text, by section name. A later duplicate
/// section merges into the earlier one.
fn sections(text: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = inner.trim().to_owned();
            out.entry(name.clone()).or_default();
            current = Some(name);
        } else if let (Some(section), Some((key, value))) = (&current, line.split_once('=')) {
            out.entry(section.clone())
                .or_default()
                .insert(key.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    out
}

fn read(path: &PathBuf) -> Result<String, ProfileError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(ProfileError::Unreadable {
            path: path.display().to_string(),
            reason: error.kind().to_string(),
        }),
    }
}

/// The keys of profile `name`.
///
/// The credentials file names a profile `[name]`; the config file names it `[profile name]`
/// (`[default]` in both). Keys in the credentials file win over the config file's.
///
/// # Errors
///
/// [`ProfileError`] naming why there are no keys.
pub(crate) fn read_profile(files: &AwsFiles, name: &str) -> Result<Keys, ProfileError> {
    let credentials = sections(&read(&files.credentials)?);
    let config = sections(&read(&files.config)?);
    let config_name = if name == "default" {
        "default".to_owned()
    } else {
        format!("profile {name}")
    };
    let from_config = config.get(&config_name);
    let from_credentials = credentials.get(name);
    if from_config.is_none() && from_credentials.is_none() {
        return Err(ProfileError::NotFound {
            name: name.to_owned(),
        });
    }
    let get = |key: &str| {
        from_credentials
            .and_then(|s| s.get(key))
            .or_else(|| from_config.and_then(|s| s.get(key)))
            .filter(|v| !v.is_empty())
    };
    for setting in UNSUPPORTED {
        if get(setting).is_some() {
            return Err(ProfileError::Unsupported {
                name: name.to_owned(),
                setting: setting.to_owned(),
            });
        }
    }
    let missing = |key: &'static str| ProfileError::Incomplete {
        name: name.to_owned(),
        key,
    };
    Ok(Keys {
        access_key_id: get("aws_access_key_id")
            .ok_or_else(|| missing("aws_access_key_id"))?
            .clone(),
        secret_access_key: Secret::new(
            get("aws_secret_access_key")
                .ok_or_else(|| missing("aws_secret_access_key"))?
                .clone(),
        ),
        session_token: get("aws_session_token").map(|t| Secret::new(t.clone())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(credentials: &str, config: &str) -> (tempfile::TempDir, AwsFiles) {
        let dir = tempfile::tempdir().unwrap();
        let files = AwsFiles {
            credentials: dir.path().join("credentials"),
            config: dir.path().join("config"),
        };
        std::fs::write(&files.credentials, credentials).unwrap();
        std::fs::write(&files.config, config).unwrap();
        (dir, files)
    }

    const CREDENTIALS: &str = "# comment\n[default]\naws_access_key_id = EXAMPLEDEFAULT0000\naws_secret_access_key = example-default-secret\n\n[metrics-reader]\naws_access_key_id=EXAMPLEKEYID000000\naws_secret_access_key = example-secret\naws_session_token = example-session\n";

    #[test]
    fn a_profile_in_the_credentials_file_gives_its_keys() {
        // provenance: derived from the AWS CLI configuration file documentation
        // (https://docs.aws.amazon.com/cli/v1/userguide/cli-configure-files.html): the
        // credentials file has `[name]` sections with `aws_access_key_id`,
        // `aws_secret_access_key` and, for temporary credentials, `aws_session_token`.
        let (_dir, files) = files(CREDENTIALS, "");
        let keys = read_profile(&files, "metrics-reader").unwrap();
        assert_eq!(keys.access_key_id, "EXAMPLEKEYID000000");
        assert_eq!(keys.secret_access_key.expose(), "example-secret");
        assert_eq!(
            keys.session_token.as_ref().map(Secret::expose),
            Some("example-session")
        );
        let default = read_profile(&files, "default").unwrap();
        assert_eq!(default.access_key_id, "EXAMPLEDEFAULT0000");
        assert!(default.session_token.is_none());
    }

    #[test]
    fn the_config_file_names_a_profile_with_the_profile_prefix() {
        // provenance: derived from the same AWS CLI page: in `~/.aws/config` a named profile is
        // `[profile name]` and the default is `[default]`; keys may live there.
        let (_dir, files) = files(
            "",
            "[profile ci]\naws_access_key_id = EXAMPLECI00000000\naws_secret_access_key = example-ci\nregion = eu-west-1\n",
        );
        assert_eq!(
            read_profile(&files, "ci").unwrap().access_key_id,
            "EXAMPLECI00000000"
        );
        // `[ci]` in the config file is not a profile's section there.
        let (_dir2, other) = files_with(
            "",
            "[ci]\naws_access_key_id = X\naws_secret_access_key = Y\n",
        );
        assert!(matches!(
            read_profile(&other, "ci"),
            Err(ProfileError::NotFound { .. })
        ));
    }

    fn files_with(credentials: &str, config: &str) -> (tempfile::TempDir, AwsFiles) {
        files(credentials, config)
    }

    #[test]
    fn an_unknown_profile_and_missing_files_are_not_found() {
        let (_dir, files) = files(CREDENTIALS, "");
        assert_eq!(
            read_profile(&files, "nope").unwrap_err(),
            ProfileError::NotFound {
                name: "nope".to_owned()
            }
        );
        let none = AwsFiles {
            credentials: files.credentials.with_file_name("absent-credentials"),
            config: files.config.with_file_name("absent-config"),
        };
        assert!(matches!(
            read_profile(&none, "default"),
            Err(ProfileError::NotFound { .. })
        ));
    }

    #[test]
    fn profiles_that_need_a_role_sso_or_a_process_are_unsupported_not_run() {
        // provenance: derived from the AWS CLI documentation of `role_arn`/`source_profile`,
        // `sso_*`, `credential_process` and `web_identity_token_file`: each makes the CLI fetch
        // or run something. KubeCortex AI reads static keys only (rule A1: an explicit
        // Unsupported, never a guess).
        for setting in [
            "role_arn = arn:aws:iam::000000000000:role/example",
            "sso_session = example",
            "credential_process = /bin/false",
            "web_identity_token_file = /tmp/token",
        ] {
            let text = format!(
                "[profile p]\naws_access_key_id = X\naws_secret_access_key = Y\n{setting}\n"
            );
            let (_dir, files) = files("", &text);
            assert!(
                matches!(
                    read_profile(&files, "p"),
                    Err(ProfileError::Unsupported { .. })
                ),
                "{setting}"
            );
        }
    }

    #[test]
    fn a_profile_without_a_secret_key_names_what_is_missing_and_never_prints_a_value() {
        let (_dir, files) = files("[p]\naws_access_key_id = EXAMPLEKEYID000000\n", "");
        let error = read_profile(&files, "p").unwrap_err();
        assert_eq!(
            error,
            ProfileError::Incomplete {
                name: "p".to_owned(),
                key: "aws_secret_access_key"
            }
        );
        assert!(!error.to_string().contains("EXAMPLEKEYID"));
    }
}
