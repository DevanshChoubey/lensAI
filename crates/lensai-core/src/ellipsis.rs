//! Shortening a name for a narrow place by cutting its middle (UXR-C1, UXR-L1, UXR-O2 in
//! `docs/plans/ux-recheck.md`).
//!
//! Machine names keep what tells them apart at both ends: a context's ARN ends in the cluster
//! name, a pod's name ends in the hash that differs between pods of one `ReplicaSet`. Cutting the
//! end (the usual ellipsis) loses that part, so names are cut in the middle instead. The full
//! name is always kept for a tooltip; this module only decides which characters stay.

/// The ellipsis character put where characters were cut.
pub const ELLIPSIS: char = '\u{2026}';

/// `text` cut to at most `max_chars` characters by replacing its middle with `…`.
///
/// The mock's `mid(s, n)`: a text of `n` characters or fewer is returned as is; otherwise the
/// first `ceil((n - 1) / 2)` and the last `floor((n - 1) / 2)` characters are kept around one
/// `…`, so the result is exactly `n` characters. Counts are in characters, never bytes, so a
/// multi-byte character is never split. `max_chars` of 0 gives an empty string and 1 gives `…`.
pub fn middle_ellipsis(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let Some(kept) = max_chars.checked_sub(1) else {
        return String::new();
    };
    let head = kept.div_ceil(2);
    let tail = kept / 2;
    let mut out: String = text.chars().take(head).collect();
    out.push(ELLIPSIS);
    out.extend(text.chars().skip(count.saturating_sub(tail)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // derived: design/mock/index.html, `const mid = (s, n) => s.length <= n ? s :
    // s.slice(0, Math.ceil((n-1)/2)) + "…" + s.slice(s.length - Math.floor((n-1)/2))`.
    // For n = 32 the head is ceil(31/2) = 16 and the tail floor(31/2) = 15 characters.
    // The name is the mock's unrecognised context (LONG_CTX[7]), 58 characters:
    // "team-a-shared-se" (16) + "…" + "xample.internal" (15).
    #[test]
    fn a_long_name_keeps_both_ends_like_the_mocks_mid() {
        let name = "team-a-shared-services-admin@corp-k8s-07.example.internal";
        let cut = middle_ellipsis(name, 32);
        assert_eq!(cut, "team-a-shared-se\u{2026}xample.internal");
        assert_eq!(cut.chars().count(), 32);
    }

    // derived: same formula; for an even n = 10 the head is ceil(9/2) = 5, the tail 4.
    // "checkout-api-canary-7d9f8c6b5-2xkqp" keeps "check" and "xkqp".
    #[test]
    fn an_even_limit_gives_the_extra_character_to_the_head() {
        assert_eq!(
            middle_ellipsis("checkout-api-canary-7d9f8c6b5-2xkqp", 10),
            "check\u{2026}xkqp"
        );
    }

    // derived: `s.length <= n ? s`: a name that fits is never changed.
    #[test]
    fn a_name_that_fits_is_returned_unchanged() {
        assert_eq!(middle_ellipsis("staging-eu", 10), "staging-eu");
        assert_eq!(middle_ellipsis("staging-eu", 40), "staging-eu");
        assert_eq!(middle_ellipsis("", 3), "");
    }

    // derived: counting characters, not bytes: "é" is two bytes in UTF-8 and must not be split.
    // "ééééé" (5 chars) to 3: head ceil(2/2) = 1, tail 1.
    #[test]
    fn multi_byte_characters_are_never_split() {
        assert_eq!(middle_ellipsis("ééééé", 3), "é\u{2026}é");
    }

    // derived: n = 1 keeps nothing but the mark; n = 0 has no room even for it.
    #[test]
    fn tiny_limits_give_the_mark_or_nothing() {
        assert_eq!(middle_ellipsis("abcdef", 1), "\u{2026}");
        assert_eq!(middle_ellipsis("abcdef", 0), "");
    }
}
