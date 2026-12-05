//! Copying files out of and into a container, with `tar` run in it over exec (Wave 24).
//!
//! The container is not trusted (rule D5): [`extract`] decides by itself where a file may go and
//! never asks the `tar` crate to unpack. Nothing already on this computer is replaced without an
//! answer from the user, and memory stays bounded whatever the container sends (rule D3).

mod download;
mod extract;
mod pipe;
mod upload;

pub use download::{CopyEnd, CopyRequest, CopyView, Transfer};
pub(crate) use download::{download, finish};
pub use extract::{Clash, ClashAnswer, Skipped};
pub use upload::UploadRequest;
pub use upload::size_words;
pub(crate) use upload::{Upload, amount, scan, send};

/// What the dialogs say when a container has no `tar`.
pub(crate) const NO_TAR: &str =
    "This container has no tar, which copying needs. Pick another container of this pod.";

/// Splits an absolute path in a container into its folder and last name, or says what is wrong.
pub(crate) fn split_remote(path: &str) -> Result<(String, String), String> {
    let trimmed = path.trim_end_matches('/');
    if !path.starts_with('/') {
        return Err("Write the full path in the container, starting with /".to_owned());
    }
    if trimmed.is_empty() {
        return Err("Choose a file or folder inside the container, not all of /".to_owned());
    }
    if path.contains('\0') || trimmed.split('/').any(|part| part == "..") {
        return Err("Write the path without ..".to_owned());
    }
    let (folder, name) = trimmed.rsplit_once('/').unwrap_or(("", trimmed));
    let folder = if folder.is_empty() { "/" } else { folder };
    Ok((folder.to_owned(), name.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_container_path_is_split_into_folder_and_name() {
        // derived: POSIX paths; `tar -C folder ./name` never sees a name that starts with `-`.
        let ok = |p: &str| split_remote(p).expect("splits");
        assert_eq!(ok("/var/log/app"), ("/var/log".into(), "app".into()));
        assert_eq!(ok("/var/log/app/"), ("/var/log".into(), "app".into()));
        assert_eq!(ok("/tmp"), ("/".into(), "tmp".into()));
        assert_eq!(ok("/tmp/-rf"), ("/tmp".into(), "-rf".into()));
        for bad in ["", "/", "//", "var/log", "/var/../etc", "/var/..", "/a\0b"] {
            assert!(split_remote(bad).is_err(), "{bad:?}");
        }
    }
}
