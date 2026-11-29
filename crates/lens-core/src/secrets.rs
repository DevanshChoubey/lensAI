//! Secrets: the row the list shows, and the value wrapper a reveal returns (rule D7). A row
//! carries key names and sizes only; no value ever appears in a row, a detail, a log line, an
//! error, a `Debug` or a `Display`.

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// One key of a secret: its name and the size of its value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SecretKey {
    /// The key, for example `password`.
    pub name: String,
    /// The size of the decoded value in bytes.
    pub bytes: u64,
}

/// One row of the Secrets list. Holds no value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretRow {
    /// The secret's name.
    pub name: String,
    /// The secret's namespace.
    pub namespace: String,
    /// `type`, for example `Opaque` or `kubernetes.io/tls`.
    pub type_: String,
    /// The keys, sorted by name (rule A7).
    pub keys: Vec<SecretKey>,
    /// `metadata.creationTimestamp`, when the server sent one.
    pub created: Option<SystemTime>,
}

/// A revealed secret value. Deliberately has no `Debug`, `Display`, `Serialize`, `Clone`,
/// `PartialEq` or `Hash`, so it cannot reach a log, a trace field, an error or a copy by
/// accident. Its bytes are overwritten with zeros when it is dropped.
///
/// Zeroing is best effort: safe Rust cannot stop the compiler from copying a buffer before it
/// is written (the `unsafe` code that could is forbidden here, rule B1), so the buffer is never
/// grown or moved by this type, and the write is hidden from the optimiser with
/// [`std::hint::black_box`].
pub struct SecretValue {
    bytes: Vec<u8>,
}

impl SecretValue {
    /// Wraps the decoded bytes of a value. The vector is taken as it is, so the caller should
    /// not keep a copy.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    /// The value's bytes. The caller must not copy them anywhere but the screen.
    pub fn expose(&self) -> &[u8] {
        &self.bytes
    }

    /// How many bytes the value has (zero after [`SecretValue::wipe`]).
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether the value has no bytes.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Overwrites every byte with zero and empties the value, as dropping it does. The app calls
    /// it on Hide, expiry, context or namespace switch and lock.
    pub fn wipe(&mut self) {
        zero_in_place(&mut self.bytes);
        self.bytes.clear();
    }
}

/// Overwrites `buffer` with zeros. `black_box` makes it unlikely that the optimiser removes the
/// writes, but that is not guaranteed: this is best effort (no `unsafe`, no extra crate).
pub fn zero_in_place(buffer: &mut [u8]) {
    for byte in buffer.iter_mut() {
        *byte = 0;
    }
    std::hint::black_box(buffer);
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        self.wipe();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeroing_overwrites_every_byte() {
        // provenance: derived from the spec (zeroed on drop): after zero_in_place, a buffer of
        // arbitrary bytes holds only zeros and keeps its length.
        let mut buffer = *b"fictional-value-0123";
        zero_in_place(&mut buffer);
        assert_eq!(buffer, [0_u8; 20]);
    }

    #[test]
    fn wipe_empties_the_value() {
        // provenance: derived from the doc of wipe: the bytes are zeroed, then removed.
        let mut value = SecretValue::new(b"fictional".to_vec());
        assert_eq!(value.expose(), b"fictional");
        assert_eq!(value.len(), 9);
        value.wipe();
        assert!(value.is_empty());
        assert_eq!(value.expose(), b"");
    }

    #[test]
    fn a_row_prints_names_and_sizes_only() {
        // provenance: derived from rule D7: the row type has no field for a value, so its Debug
        // form holds names and sizes only.
        let row = SecretRow {
            name: "db".to_owned(),
            namespace: "payments".to_owned(),
            type_: "Opaque".to_owned(),
            keys: vec![SecretKey {
                name: "password".to_owned(),
                bytes: 12,
            }],
            created: None,
        };
        let text = format!("{row:?}");
        assert!(text.contains("password"));
        assert!(text.contains("12"));
    }
}
