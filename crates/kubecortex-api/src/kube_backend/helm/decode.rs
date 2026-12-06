//! Decoding one release Secret (rules A1, D5, D7).
//!
//! Helm stores a release as `base64(gzip(json))` in the Secret's `release` key, and gzip is
//! applied only when the three magic bytes are present (Helm 3 and 4, `pkg/storage/driver/util.go`
//! `decodeRelease`). The Secret's own base64 layer is already gone when the API client hands the
//! bytes over, so [`decode`] starts at Helm's base64.
//!
//! The Secret is untrusted input: the base64 text is bounded, the gunzip output is bounded
//! (`Read::take`), and the JSON parser has its own nesting limit, so no input allocates without
//! limit or overflows the stack. A failure is an [`Unreadable`] with a fixed reason: no text from
//! serde, base64 or flate2 reaches a message, because it can quote part of the content (rule D7).
//! Every buffer that held decoded content is zeroed before it is dropped.

use super::stored::StoredDoc;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::read::GzDecoder;
use kubecortex_core::zero_in_place;
use kubecortex_kube::k8s_openapi::serde_json;
use serde::de::DeserializeOwned;
use std::io::Read;

/// The API server caps a Secret at 1 MiB; this allows base64's overhead on top of it.
pub(super) const MAX_ENCODED_BYTES: usize = 1_572_864;

/// The decompressed release may be this large (32 MiB), however small its Secret.
pub(super) const MAX_DECODED_BYTES: u64 = 33_554_432;

/// Helm's gzip magic: the two gzip identification bytes and the deflate method.
const GZIP_MAGIC: [u8; 3] = [0x1f, 0x8b, 0x08];

/// Why a release Secret could not be read. Each reason is a fixed sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unreadable {
    /// The `release` key is absent.
    NoRelease,
    /// The stored text is larger than [`MAX_ENCODED_BYTES`].
    TooLarge,
    /// The stored text is not standard base64.
    NotBase64,
    /// The gzip stream is damaged.
    NotGzip,
    /// The release is larger than [`MAX_DECODED_BYTES`] once decompressed.
    TooBigDecoded,
    /// The content is not a release document.
    NotJson,
    /// The document names a different release or revision than the Secret does.
    Mismatch,
    /// The document has no status, so nothing true can be said about the revision.
    NoStatus,
    /// The Secret's name is not `sh.helm.release.v1.NAME.vN`.
    BadName,
}

impl Unreadable {
    /// The reason as the screen says it. It names no content.
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::NoRelease => "the Secret has no release data",
            Self::TooLarge => "the stored release is larger than Helm's own size limit",
            Self::NotBase64 => "the stored release is not valid base64",
            Self::NotGzip => "the stored release is not a valid gzip stream",
            Self::TooBigDecoded => "the release is larger than 32 MiB once decompressed",
            Self::NotJson => "the stored release is not a release document",
            Self::Mismatch => "the release document does not match the name of its Secret",
            Self::NoStatus => "the release document records no status",
            Self::BadName => "the Secret's name is not sh.helm.release.v1.NAME.vN",
        }
    }
}

/// Reverses Helm's encoding: base64, then gunzip when the magic bytes are there. The returned
/// buffer holds the release JSON, so the caller zeroes it.
pub(super) fn unpack(stored: &[u8]) -> Result<Vec<u8>, Unreadable> {
    if stored.len() > MAX_ENCODED_BYTES {
        return Err(Unreadable::TooLarge);
    }
    let mut packed = STANDARD.decode(stored).map_err(|_| Unreadable::NotBase64)?;
    if !packed.starts_with(&GZIP_MAGIC) {
        return Ok(packed);
    }
    let result = gunzip(&packed);
    zero_in_place(&mut packed);
    result
}

fn gunzip(packed: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let mut out = Vec::new();
    // One byte past the bound tells "exactly the bound" from "more than the bound".
    let mut reader = GzDecoder::new(packed).take(MAX_DECODED_BYTES.saturating_add(1));
    if reader.read_to_end(&mut out).is_err() {
        zero_in_place(&mut out);
        return Err(Unreadable::NotGzip);
    }
    if u64::try_from(out.len()).map_or(true, |n| n > MAX_DECODED_BYTES) {
        zero_in_place(&mut out);
        return Err(Unreadable::TooBigDecoded);
    }
    Ok(out)
}

/// Decodes the stored text into `D` and zeroes every intermediate buffer.
pub(super) fn decode<D: DeserializeOwned>(stored: &[u8]) -> Result<D, Unreadable> {
    let mut json = unpack(stored)?;
    let parsed = serde_json::from_slice::<D>(&json).map_err(|_| Unreadable::NotJson);
    zero_in_place(&mut json);
    parsed
}

/// Decodes a document and checks it is the release `name` at `revision`: the Secret's name is
/// the authority, and a document that says otherwise is unreadable (rule A5: never act on a
/// revision other than the one named).
pub(super) fn decode_checked<M, N>(
    stored: &[u8],
    name: &str,
    revision: i64,
) -> Result<StoredDoc<M, N>, Unreadable>
where
    M: DeserializeOwned,
    N: DeserializeOwned,
{
    let doc: StoredDoc<M, N> = decode(stored)?;
    if doc.name.as_deref() != Some(name) || doc.version != Some(revision) {
        return Err(Unreadable::Mismatch);
    }
    if doc.status().is_none() {
        return Err(Unreadable::NoStatus);
    }
    Ok(doc)
}

/// Parses `sh.helm.release.v1.NAME.vN`. A name can contain dots, so the revision is split off
/// from the right. `None` when it is not that shape or the revision is not a positive integer.
pub(super) fn parse_secret_name(secret: &str) -> Option<(&str, i64)> {
    let rest = secret.strip_prefix("sh.helm.release.v1.")?;
    let (name, revision) = rest.rsplit_once(".v")?;
    if name.is_empty() || !revision.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let revision: i64 = revision.parse().ok()?;
    (revision >= 1).then_some((name, revision))
}
