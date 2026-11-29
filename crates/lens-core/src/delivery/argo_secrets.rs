//! Argo CD repositories and clusters, which live in Secrets labelled
//! `argocd.argoproj.io/secret-type`. Only the keys in [`ALLOWED_SECRET_KEYS`] are ever taken
//! from such a Secret; every other key, whatever it holds (passwords, SSH keys, bearer tokens,
//! the cluster `config`), is never read into memory by this module (rule D7). A URL that carries
//! credentials is not shown at all: it is `Unsupported { "secret field" }`.

use super::reported::Reported;
use crate::operators::UnknownStatus;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The label that marks an Argo CD repository, credential-template or cluster Secret.
pub const ARGO_SECRET_TYPE_LABEL: &str = "argocd.argoproj.io/secret-type";

/// The only keys of the Secret's `data` this app takes: `name`, `url` and `type` of a
/// repository; `name` and `server` of a cluster. Everything else stays in the cluster.
pub const ALLOWED_SECRET_KEYS: [&str; 4] = ["name", "url", "type", "server"];

/// The reason shown for a field that is a secret value or carries one.
const SECRET_FIELD: &str = "secret field";

/// What was taken from one Argo CD Secret: its identity, the type label, and the allowed keys
/// that held clean text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawArgoSecret {
    /// The Secret's namespace.
    pub namespace: String,
    /// The Secret's name.
    pub name: String,
    /// The value of the `argocd.argoproj.io/secret-type` label.
    pub secret_type: String,
    /// The allowed keys that were present and clean, by key.
    pub fields: BTreeMap<String, String>,
    /// Allowed keys that were present but not clean (not UTF-8, or a URL with credentials in it).
    /// Their content is dropped; only the key is kept.
    pub withheld: Vec<String>,
}

/// Whether `text` is a URL with credentials in its authority (`scheme://user:pw@host`).
fn url_has_credentials(text: &str) -> bool {
    let Some((_, rest)) = text.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

impl RawArgoSecret {
    /// Takes the allowed keys from a Secret's decoded `data`. `None` when the Secret has no
    /// `secret-type` label (it is not an Argo CD one). Other keys of `data` are not touched.
    pub fn project(
        namespace: &str,
        name: &str,
        labels: &BTreeMap<String, String>,
        data: &BTreeMap<String, Vec<u8>>,
    ) -> Option<Self> {
        let secret_type = labels.get(ARGO_SECRET_TYPE_LABEL)?.clone();
        let mut fields = BTreeMap::new();
        let mut withheld = Vec::new();
        for key in ALLOWED_SECRET_KEYS {
            let Some(bytes) = data.get(key) else {
                continue;
            };
            match std::str::from_utf8(bytes) {
                Ok(text) if !(key == "url" || key == "server") || !url_has_credentials(text) => {
                    fields.insert(key.to_owned(), text.to_owned());
                }
                Ok(_) | Err(_) => withheld.push(key.to_owned()),
            }
        }
        Some(Self {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
            secret_type,
            fields,
            withheld,
        })
    }

    fn text(&self, key: &str) -> Reported<String> {
        if self.withheld.iter().any(|k| k == key) {
            return Reported::Unsupported {
                reason: SECRET_FIELD.to_owned(),
            };
        }
        self.fields
            .get(key)
            .filter(|v| !v.is_empty())
            .map_or(Reported::Absent, |v| Reported::Value(v.clone()))
    }
}

/// Whether a repository entry is a repository or a credential template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RepoKind {
    /// `secret-type: repository`.
    Repository,
    /// `secret-type: repo-creds`: credentials shared by every repository under the URL.
    Credentials,
}

/// The repository's `type` key. Argo CD treats a missing one as Git.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RepoType {
    /// `git`, or no `type` key.
    Git,
    /// `helm`.
    Helm,
}

impl RepoType {
    fn parse(text: &str) -> Result<Self, UnknownStatus> {
        match text {
            "git" => Ok(Self::Git),
            "helm" => Ok(Self::Helm),
            other => Err(UnknownStatus::new("argo cd repository type", other)),
        }
    }
}

/// One repository or credential template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoRepoRow {
    /// The Secret's namespace.
    pub namespace: String,
    /// The Secret's name.
    pub secret: String,
    /// Repository or credential template.
    pub kind: RepoKind,
    /// The `name` key.
    pub name: Reported<String>,
    /// The `url` key.
    pub url: Reported<String>,
    /// The `type` key; Git when it is absent.
    pub repo_type: Reported<RepoType>,
}

/// One cluster Secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoClusterRow {
    /// The Secret's namespace.
    pub namespace: String,
    /// The Secret's name.
    pub secret: String,
    /// The `name` key.
    pub name: Reported<String>,
    /// The `server` key.
    pub server: Reported<String>,
}

/// A labelled Secret the app does not show, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsupportedSecret {
    /// The Secret's namespace.
    pub namespace: String,
    /// The Secret's name.
    pub secret: String,
    /// Why.
    pub reason: String,
}

/// Every Argo CD repository, credential template and cluster of a context.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgoSecrets {
    /// Repositories and credential templates, by namespace then name.
    pub repositories: Vec<ArgoRepoRow>,
    /// Clusters, by namespace then name.
    pub clusters: Vec<ArgoClusterRow>,
    /// Secrets with a `secret-type` value this app does not know.
    pub unsupported: Vec<UnsupportedSecret>,
}

impl ArgoSecrets {
    /// Builds the rows from what the backend took.
    pub fn from_raw(mut raw: Vec<RawArgoSecret>) -> Self {
        raw.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
        let mut out = Self::default();
        for secret in raw {
            match secret.secret_type.as_str() {
                "repository" => out
                    .repositories
                    .push(repo_row(&secret, RepoKind::Repository)),
                "repo-creds" => out
                    .repositories
                    .push(repo_row(&secret, RepoKind::Credentials)),
                "cluster" => out.clusters.push(ArgoClusterRow {
                    namespace: secret.namespace.clone(),
                    secret: secret.name.clone(),
                    name: secret.text("name"),
                    server: secret.text("server"),
                }),
                other => out.unsupported.push(UnsupportedSecret {
                    namespace: secret.namespace.clone(),
                    secret: secret.name.clone(),
                    reason: UnknownStatus::new("argo cd secret type", other).reason(),
                }),
            }
        }
        out
    }
}

fn repo_row(secret: &RawArgoSecret, kind: RepoKind) -> ArgoRepoRow {
    let repo_type = match secret.text("type") {
        Reported::Absent => Reported::Value(RepoType::Git),
        Reported::Unsupported { reason } => Reported::Unsupported { reason },
        Reported::Value(text) => Reported::parse(Some(&text), RepoType::parse),
    };
    ArgoRepoRow {
        namespace: secret.namespace.clone(),
        secret: secret.name.clone(),
        kind,
        name: secret.text("name"),
        url: secret.text("url"),
        repo_type,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(kind: &str) -> BTreeMap<String, String> {
        BTreeMap::from([(ARGO_SECRET_TYPE_LABEL.to_owned(), kind.to_owned())])
    }

    fn data(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.as_bytes().to_vec()))
            .collect()
    }

    // provenance: `pending` for the Secret layout, recalled from the Argo CD operator manual
    // ("Declarative Setup": repositories are Secrets labelled
    // `argocd.argoproj.io/secret-type: repository` with keys `type`, `url`, `name`, `username`,
    // `password`, `sshPrivateKey`; clusters are labelled `cluster` with `name`, `server`,
    // `config`; `repo-creds` shares credentials by URL prefix). Not re-read this session. The
    // rule it tests is derived: wave-10.md "Done when" ("name, URL and type only ... anything
    // else is Unsupported { secret field }") and rule D7.

    #[test]
    fn only_the_allowed_keys_are_taken_and_secret_values_never_appear() {
        let raw = RawArgoSecret::project(
            "argocd",
            "repo-1",
            &labels("repository"),
            &data(&[
                ("name", "deploy"),
                ("url", "https://git.example.com/payments/deploy.git"),
                ("type", "git"),
                ("password", "hunter2-not-a-real-password"),
                ("sshPrivateKey", "-----BEGIN FAKE KEY-----"),
                ("bearerToken", "tok-fictional"),
            ]),
        )
        .unwrap();
        assert_eq!(raw.fields.len(), 3);
        let shown = format!("{raw:?}");
        for secret in [
            "hunter2",
            "BEGIN FAKE",
            "tok-fictional",
            "password",
            "sshPrivateKey",
        ] {
            assert!(!shown.contains(secret), "{secret} leaked into {shown}");
        }
        let rows = ArgoSecrets::from_raw(vec![raw]);
        assert_eq!(rows.repositories.len(), 1);
        assert_eq!(
            rows.repositories[0].url,
            Reported::Value("https://git.example.com/payments/deploy.git".to_owned())
        );
        assert_eq!(
            rows.repositories[0].repo_type,
            Reported::Value(RepoType::Git)
        );
    }

    #[test]
    fn a_url_with_credentials_is_withheld_whole() {
        for url in [
            "https://user:pw@git.example.com/x.git",
            "https://token@git.example.com/x.git",
        ] {
            let raw = RawArgoSecret::project(
                "argocd",
                "r",
                &labels("repository"),
                &data(&[("url", url), ("name", "n")]),
            )
            .unwrap();
            assert!(!format!("{raw:?}").contains("git.example.com"), "{url}");
            let rows = ArgoSecrets::from_raw(vec![raw]);
            assert_eq!(
                rows.repositories[0].url,
                Reported::Unsupported {
                    reason: "secret field".to_owned()
                }
            );
            assert_eq!(rows.repositories[0].name, Reported::Value("n".to_owned()));
        }
        // An at-sign in the path is not credentials.
        let ok = RawArgoSecret::project(
            "argocd",
            "r",
            &labels("repository"),
            &data(&[("url", "https://git.example.com/a@b.git")]),
        )
        .unwrap();
        assert_eq!(ok.withheld.len(), 0);
    }

    #[test]
    fn clusters_show_name_and_server_and_never_the_config() {
        let raw = RawArgoSecret::project(
            "argocd",
            "cluster-1",
            &labels("cluster"),
            &data(&[
                ("name", "staging-eu"),
                ("server", "https://10.0.0.1:6443"),
                ("config", "{\"bearerToken\":\"tok-fictional\"}"),
            ]),
        )
        .unwrap();
        assert!(!format!("{raw:?}").contains("tok-fictional"));
        let rows = ArgoSecrets::from_raw(vec![raw]);
        assert_eq!(
            rows.clusters[0].server,
            Reported::Value("https://10.0.0.1:6443".to_owned())
        );
        assert_eq!(rows.repositories.len(), 0);
    }

    #[test]
    fn types_templates_and_unknown_secret_types() {
        let helm = RawArgoSecret::project(
            "argocd",
            "h",
            &labels("repository"),
            &data(&[("type", "helm"), ("url", "https://charts.example.com")]),
        )
        .unwrap();
        let odd = RawArgoSecret::project(
            "argocd",
            "o",
            &labels("repository"),
            &data(&[("type", "svn")]),
        )
        .unwrap();
        let creds = RawArgoSecret::project(
            "argocd",
            "c",
            &labels("repo-creds"),
            &data(&[("url", "https://git.example.com/payments")]),
        )
        .unwrap();
        let weird =
            RawArgoSecret::project("argocd", "w", &labels("something-new"), &data(&[])).unwrap();
        let rows = ArgoSecrets::from_raw(vec![weird, odd, helm, creds]);
        let by_name = |n: &str| rows.repositories.iter().find(|r| r.secret == n).unwrap();
        assert_eq!(by_name("h").repo_type, Reported::Value(RepoType::Helm));
        assert_eq!(by_name("c").kind, RepoKind::Credentials);
        assert_eq!(
            by_name("c").repo_type,
            Reported::Value(RepoType::Git),
            "a missing type is git"
        );
        assert_eq!(
            by_name("o").repo_type,
            Reported::Unsupported {
                reason: "unknown argo cd repository type 'svn'".to_owned()
            }
        );
        assert_eq!(
            rows.unsupported[0].reason,
            "unknown argo cd secret type 'something-new'"
        );
    }

    #[test]
    fn a_secret_without_the_label_is_not_ours() {
        assert!(
            RawArgoSecret::project("ns", "x", &BTreeMap::new(), &data(&[("url", "u")])).is_none()
        );
    }
}
