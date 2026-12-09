//! The update check (Wave 36, rule F7; mock Settings > Updates): once a week, when the user
//! chose Weekly, and once when they turn it on, KubeCortex AI asks its release feed whether a newer
//! version exists. The request is a plain GET: it carries no version, no machine or cluster
//! detail, and nothing is downloaded; a newer version is shown with a link (the mock's words).

use super::{WebAnswer, WebClient, WebError};
use serde_json::Value;

/// Where the latest release is read: the repository's releases (`repository` in `Cargo.toml`,
/// and the README's releases page).
pub const RELEASE_FEED_URL: &str =
    "https://api.github.com/repos/DevanshChoubey/lensAI/releases/latest";

/// The releases page, shown as the link when the feed's own link is not a page of this
/// repository.
pub const RELEASES_PAGE: &str = "https://github.com/DevanshChoubey/lensAI/releases";

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// The feed's latest version is not newer than this one.
    UpToDate {
        /// The feed's latest version, as it wrote it.
        latest: String,
    },
    /// A newer version exists.
    Newer {
        /// The version, as the feed wrote it.
        version: String,
        /// Where to read about it and get it: a page of this repository's releases.
        url: String,
    },
    /// The check did not give an answer. It is never shown as "up to date".
    Failed(UpdateFailure),
}

/// Why a check gave no answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateFailure {
    /// The Offline switch is on.
    #[error("Offline is on, so nothing was sent")]
    Offline,
    /// The feed could not be reached.
    #[error("the release feed could not be reached: {detail}")]
    CannotConnect {
        /// What went wrong.
        detail: String,
    },
    /// The feed answered with a status other than 200.
    #[error("the release feed answered HTTP {status}")]
    Status {
        /// The status.
        status: u16,
    },
    /// The feed answered 200 with something that is not a release.
    #[error("the release feed's answer could not be read: {detail}")]
    Unreadable {
        /// What was missing or wrong.
        detail: String,
    },
}

/// A version as `major.minor.patch` with an optional pre-release part.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Version {
    numbers: [u64; 3],
    pre: Option<String>,
}

/// Reads `v1.2.3`, `1.2.3` and `1.2.3-rc.1` (build metadata after `+` is ignored).
fn parse_version(text: &str) -> Option<Version> {
    let text = text.trim();
    let text = text.strip_prefix('v').unwrap_or(text);
    let text = text.split('+').next()?;
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_owned())),
        None => (text, None),
    };
    let mut parts = core.split('.');
    let mut numbers = [0_u64; 3];
    for slot in &mut numbers {
        *slot = parts.next()?.parse().ok()?;
    }
    if parts.next().is_some() || pre.as_deref() == Some("") {
        return None;
    }
    Some(Version { numbers, pre })
}

/// Whether `latest` is newer than `current`. A pre-release is older than its release
/// (semver 2.0.0, section 11); two pre-releases of one version compare as text.
fn is_newer(current: &Version, latest: &Version) -> bool {
    match current.numbers.cmp(&latest.numbers) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Greater => false,
        std::cmp::Ordering::Equal => match (&current.pre, &latest.pre) {
            (Some(_), None) => true,
            (None, Some(_) | None) => false,
            (Some(a), Some(b)) => a < b,
        },
    }
}

/// What the check says of the feed's answer, given the version that is running.
fn read_release(answer: &WebAnswer, current: &str) -> UpdateOutcome {
    let unreadable = |detail: &str| {
        UpdateOutcome::Failed(UpdateFailure::Unreadable {
            detail: detail.to_owned(),
        })
    };
    if answer.status != 200 {
        return UpdateOutcome::Failed(UpdateFailure::Status {
            status: answer.status,
        });
    }
    let Some(body) = answer.body.as_ref() else {
        return unreadable("it is not JSON");
    };
    if body.get("draft").and_then(Value::as_bool) == Some(true)
        || body.get("prerelease").and_then(Value::as_bool) == Some(true)
    {
        return unreadable("the latest entry is a draft or a pre-release");
    }
    let Some(tag) = body.get("tag_name").and_then(Value::as_str) else {
        return unreadable("it has no tag_name");
    };
    let Some(latest) = parse_version(tag) else {
        return unreadable("its tag is not a version");
    };
    let Some(running) = parse_version(current) else {
        return unreadable("this build's own version is not a version");
    };
    if !is_newer(&running, &latest) {
        return UpdateOutcome::UpToDate {
            latest: tag.to_owned(),
        };
    }
    // The link comes from the feed, which is data: only a page of this repository's releases is
    // kept, anything else becomes the releases page.
    let url = body
        .get("html_url")
        .and_then(Value::as_str)
        .filter(|u| u.starts_with(&format!("{RELEASES_PAGE}/")))
        .map_or_else(|| RELEASES_PAGE.to_owned(), str::to_owned);
    UpdateOutcome::Newer {
        version: tag.to_owned(),
        url,
    }
}

/// Asks `feed` (through `web`) whether a version newer than `current` exists.
pub(crate) async fn check(web: &dyn WebClient, feed: &str, current: &str) -> UpdateOutcome {
    match web.get_json(feed.to_owned(), None).await {
        Ok(answer) => read_release(&answer, current),
        Err(WebError::Offline) => UpdateOutcome::Failed(UpdateFailure::Offline),
        Err(error) => UpdateOutcome::Failed(UpdateFailure::CannotConnect {
            detail: error.to_string(),
        }),
    }
}
