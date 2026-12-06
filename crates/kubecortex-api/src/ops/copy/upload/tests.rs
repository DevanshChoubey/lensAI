//! provenance: derived from the approved Wave 24 mock (row F3) and the ustar format.
use super::*;
use std::collections::BTreeMap;
use tempfile::TempDir;

fn unpacked(bytes: &[u8]) -> BTreeMap<String, String> {
    let mut archive = tar::Archive::new(bytes);
    archive
        .entries()
        .unwrap()
        .map(|entry| {
            let mut entry = entry.unwrap();
            let name = entry.path().unwrap().to_str().unwrap().to_owned();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            (name, text)
        })
        .collect()
}

#[test]
fn a_folder_is_packed_under_its_own_name_without_links() {
    let root = TempDir::new().unwrap();
    let from = root.path().join("fixtures");
    fs::create_dir_all(from.join("deep")).unwrap();
    fs::write(from.join("prices.json"), "{}").unwrap();
    fs::write(from.join("deep/more"), "more").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", from.join("link")).unwrap();
    let found = scan(&from).unwrap();
    assert_eq!((found.files, found.bytes), (2, 6));
    assert_eq!(found.left_out, u64::from(cfg!(unix)));
    let mut bytes = Vec::new();
    pack(&found, &mut bytes).unwrap();
    let files = unpacked(&bytes);
    assert_eq!(files["fixtures/prices.json"], "{}");
    assert_eq!(files["fixtures/deep/more"], "more");
    assert_eq!(files.len(), 4, "{files:?}");
    // `tar` reads whole records of 10,240 bytes from a pipe (GNU tar manual, "Blocking").
    assert_eq!(bytes.len() % 10_240, 0);
}

#[test]
fn a_file_that_changed_after_it_was_shown_is_not_sent() {
    let root = TempDir::new().unwrap();
    let from = root.path().join("prices.json");
    fs::write(&from, "{}").unwrap();
    let found = scan(&from).unwrap();
    fs::write(&from, "{\"more\":1}").unwrap();
    let error = pack(&found, Vec::new()).unwrap_err();
    assert!(error.to_string().contains("changed after it was shown"));
}

#[test]
fn a_path_that_holds_nothing_to_copy_is_refused() {
    let root = TempDir::new().unwrap();
    assert!(scan(&root.path().join("none")).is_err());
    assert!(scan(Path::new("/")).is_err());
    #[cfg(unix)]
    {
        let link = root.path().join("link");
        std::os::unix::fs::symlink(root.path(), &link).unwrap();
        assert!(scan(&link).is_err());
    }
}

#[test]
fn a_size_is_rounded_down_to_a_tenth() {
    // derived: 1 KiB is 1024 bytes; 12.4 MiB is 13,002,342.4 bytes, so 13,002,343 is the first
    // whole number of bytes that reaches it.
    assert_eq!(size_words(1023), "1023 bytes");
    assert_eq!(size_words(48 * 1024), "48 KiB");
    assert_eq!(size_words(13_002_342), "12.3 MiB");
    assert_eq!(size_words(13_002_343), "12.4 MiB");
    assert_eq!(size_words(u64::MAX), "17179869183.9 GiB");
}
