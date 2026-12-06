//! The status mapping: what an HTTP answer from a provider means, as a closed
//! [`AssistantError`] (rules A1, A3, D7). A pure function of the status, the `Retry-After` value
//! and the body, so the table in the tests is the whole contract.
//!
//! Provenance: the status codes' meanings are `derived` from RFC 9110 (401 Unauthorized, 403
//! Forbidden, `Retry-After`) and RFC 6585 (429 Too Many Requests), recalled on 2026-11-29 without
//! browsing (the build had no network): the section numbers are not re-read. Provider-specific
//! error bodies (where each vendor puts its message) are `pending` until read from the vendor's
//! documentation.

use kubecortex_core::AssistantError;
use std::time::{Duration, SystemTime};

/// Maps a non-success answer. `message` is the provider's own text, already stripped of the key;
/// it is cut to the cap by [`AssistantError::provider_failed`] and never logged.
pub(crate) fn classify(
    status: u16,
    retry_after: Option<&str>,
    now: SystemTime,
    message: &str,
) -> AssistantError {
    match status {
        // RFC 9110: 401 means the credentials are missing or wrong, 403 that they are understood
        // and refused. Either way the user's next step is the key.
        401 | 403 => AssistantError::KeyRejected { status },
        // RFC 6585: 429 asks the client to slow down and may say how long.
        429 => AssistantError::RateLimited {
            retry_after: retry_after.and_then(|value| retry_wait(value, now)),
        },
        other => AssistantError::provider_failed(Some(other), message),
    }
}

/// The wait a `Retry-After` value asks for. RFC 9110 gives two forms: a count of seconds, or an
/// HTTP-date. `None` when the value is neither, so the UI says the provider did not say. An
/// HTTP-date in the past is no wait. The obsolete HTTP-date forms (RFC 850, asctime) are not
/// read, so they too are `None`.
pub(super) fn retry_wait(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        return value.parse::<u64>().ok().map(Duration::from_secs);
    }
    let date = jiff::fmt::rfc2822::DateTimeParser::new()
        .parse_timestamp(value)
        .ok()?;
    let now = jiff::Timestamp::try_from(now).ok()?;
    let wait = date.duration_since(now);
    Some(Duration::try_from(wait).unwrap_or(Duration::ZERO))
}

/// The error text in a provider's JSON body (`error.message`, the shape the three named vendors
/// and the compatible endpoints use, `pending` until read from their documentation), or the body
/// itself when it is not that shape. Empty bodies give a fixed sentence.
pub(super) fn message_of(body: &str) -> String {
    let from_json = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.get("message"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
    match from_json {
        Some(text) => text,
        None if body.trim().is_empty() => "the provider gave no details".to_owned(),
        None => body.trim().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn the_status_table() {
        // provenance: derived from RFC 9110 (401, 403) and RFC 6585 (429), recalled 2026-11-29
        // without browsing; other codes are the catch-all "the provider failed" with its status.
        let now = at(0);
        let cases: [(u16, Option<&str>, AssistantError); 6] = [
            (401, None, AssistantError::KeyRejected { status: 401 }),
            (403, None, AssistantError::KeyRejected { status: 403 }),
            (429, None, AssistantError::RateLimited { retry_after: None }),
            (
                429,
                Some("40"),
                AssistantError::RateLimited {
                    retry_after: Some(Duration::from_secs(40)),
                },
            ),
            (
                500,
                None,
                AssistantError::provider_failed(Some(500), "boom"),
            ),
            (
                404,
                None,
                AssistantError::provider_failed(Some(404), "boom"),
            ),
        ];
        for (status, retry, expected) in cases {
            assert_eq!(classify(status, retry, now, "boom"), expected, "{status}");
        }
    }

    #[test]
    fn retry_after_in_seconds_and_as_a_date() {
        // provenance: derived from RFC 9110 section "Retry-After": delay-seconds is a
        // non-negative integer; the date form's example is `Fri, 31 Dec 1999 23:59:59 GMT`.
        // Hand derivation: 2000-01-01T00:00:00Z is Unix time 946684800, so the example date is
        // 946684799; with now = 946684740 (one minute earlier) the wait is 59 s, and from a
        // `now` after the date the wait is zero.
        let date = "Fri, 31 Dec 1999 23:59:59 GMT";
        assert_eq!(
            retry_wait(date, at(946_684_740)),
            Some(Duration::from_secs(59))
        );
        assert_eq!(retry_wait(date, at(946_684_900)), Some(Duration::ZERO));
        assert_eq!(retry_wait(" 120 ", at(0)), Some(Duration::from_secs(120)));
        assert_eq!(retry_wait("0", at(0)), Some(Duration::ZERO));
    }

    #[test]
    fn a_retry_after_that_cannot_be_read_is_no_wait_given() {
        // provenance: derived from rule A1 (never a guessed number): a value that is neither
        // form, a negative number, a fraction and an obsolete date form are all `None`.
        for value in [
            "",
            "soon",
            "-5",
            "1.5",
            "99999999999999999999999",
            "Friday, 31-Dec-99 23:59:59 GMT",
            "Fri Dec 31 23:59:59 1999",
        ] {
            assert_eq!(retry_wait(value, at(0)), None, "{value:?}");
        }
    }

    #[test]
    fn the_message_is_read_from_error_message_or_is_the_body() {
        // provenance: pending for each vendor's real body (written from memory of the common
        // `{"error":{"message":..}}` shape); the fallbacks are derived from rule A1.
        assert_eq!(
            message_of(r#"{"error":{"message":"bad model"}}"#),
            "bad model"
        );
        assert_eq!(message_of("plain text\n"), "plain text");
        assert_eq!(message_of("  "), "the provider gave no details");
        assert_eq!(message_of(r#"{"error":"flat"}"#), r#"{"error":"flat"}"#);
    }
}
