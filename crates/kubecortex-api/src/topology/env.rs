//! Environment values reduced to the host and port they name (rules D5, D7).
//!
//! A plain `env[].value` can be a URL with credentials (`postgres://user:secret@db/x`). This
//! module reads the value once and keeps only the host and the port. The userinfo, the path and
//! the query are dropped here and never stored, so nothing downstream (the graph, a `Debug`
//! print, the assistant) can leak them. A `valueFrom` reference is never passed in: the caller
//! skips it before it gets here.
//!
//! The parser answers `None` whenever it is not sure the value names a host. A missing edge is
//! shown as "no edge"; a wrong one would be a guess (rule A1).

use kubecortex_core::EnvHostRef;

/// A longer value is not read (rule D5: parsers never allocate without bound).
const MAX_VALUE_LEN: usize = 2048;

/// A DNS name is at most 253 characters, a label at most 63 (RFC 1035 section 2.3.4).
const MAX_HOST_LEN: usize = 253;
const MAX_LABEL_LEN: usize = 63;

/// A bare `host[:port]` counts only when the variable's name ends in one of these (the plan's
/// list), compared in upper case.
const BARE_SUFFIXES: [&str; 7] = [
    "HOST", "URL", "URI", "ADDR", "ADDRESS", "ENDPOINT", "SERVER",
];

/// The host and port environment variable `var` names with `value`, or `None`.
///
/// - `scheme://[userinfo@]host[:port][/path][?query][#fragment]`: any variable name. Only the
///   host and the port are kept.
/// - A bare `host[:port]`: only when `var` ends in `HOST`, `URL`, `URI`, `ADDR`, `ADDRESS`,
///   `ENDPOINT` or `SERVER` (any case).
///
/// The host is lower-cased and loses one trailing dot. It must be made of DNS labels (letters,
/// digits and hyphens). Anything else, including a bracketed IPv6 address, a `$(VAR)` reference,
/// a port that is not 1 to 65535, or an `@` where it cannot be userinfo, is `None`.
pub(crate) fn host_of_env(var: &str, value: &str) -> Option<EnvHostRef> {
    let value = value.trim();
    if value.is_empty() || value.len() > MAX_VALUE_LEN {
        return None;
    }
    let host_port = if let Some((scheme, rest)) = value.split_once("://") {
        if !is_scheme(scheme) {
            return None;
        }
        authority_host_port(rest)?
    } else {
        if !has_bare_suffix(var) || value.contains(['/', '@', '?', '#']) {
            return None;
        }
        value
    };
    let (host, port) = split_port(host_port)?;
    let host = clean_host(host)?;
    Some(EnvHostRef {
        var: var.to_owned(),
        host,
        port,
    })
}

/// RFC 3986 section 3.1: a letter, then letters, digits, `+`, `-` or `.`.
fn is_scheme(scheme: &str) -> bool {
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn has_bare_suffix(var: &str) -> bool {
    let upper = var.to_ascii_uppercase();
    BARE_SUFFIXES.iter().any(|suffix| upper.ends_with(suffix))
}

/// The `host[:port]` of the part after `scheme://`: the authority up to the first `/`, `?` or
/// `#`, without its userinfo (everything up to the last `@`). An `@` after the authority makes
/// the value ambiguous (a password containing `/` would split it in the wrong place), so it is
/// refused rather than guessed.
fn authority_host_port(rest: &str) -> Option<&str> {
    let mut parts = rest.splitn(2, ['/', '?', '#']);
    let authority = parts.next()?;
    if parts.next().is_some_and(|tail| tail.contains('@')) {
        return None;
    }
    Some(
        authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host),
    )
}

/// Splits `host[:port]`. A bracketed IPv6 address, a second colon, an empty or non-numeric port
/// and port 0 or above 65535 are `None`.
fn split_port(host_port: &str) -> Option<(&str, Option<u16>)> {
    if host_port.starts_with('[') {
        return None;
    }
    let Some((host, port)) = host_port.rsplit_once(':') else {
        return Some((host_port, None));
    };
    if host.contains(':') || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match port.parse::<u16>() {
        Ok(0) | Err(_) => None,
        Ok(n) => Some((host, Some(n))),
    }
}

/// The lower-case host without one trailing dot, if every label is a valid DNS label.
fn clean_host(host: &str) -> Option<String> {
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    if host.is_empty() || host.len() > MAX_HOST_LEN || !host.split('.').all(is_label) {
        return None;
    }
    Some(host)
}

/// A DNS label: 1 to 63 letters, digits or hyphens, not starting or ending with a hyphen.
fn is_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_LABEL_LEN
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(var: &str, value: &str) -> Option<(String, Option<u16>)> {
        host_of_env(var, value).map(|r| (r.host, r.port))
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "reads as the expected side of the table"
    )]
    fn some(host: &str, port: Option<u16>) -> Option<(String, Option<u16>)> {
        Some((host.to_owned(), port))
    }

    #[test]
    fn the_table_of_env_values() {
        // provenance: derived from the plan's edge rules (docs/plans/wave-6.md, "Topology",
        // Workload to Service or external host) and RFC 3986 section 3 (URI syntax: userinfo is
        // everything before the last `@` of the authority, which ends at `/`, `?` or `#`) and
        // RFC 1035 section 2.3.4 (labels of letters, digits and hyphens, at most 63 characters).
        // Every row is worked out by hand from those; none comes from running the parser.
        let table = [
            // URL with credentials: only host and port survive.
            (
                "DATABASE_URL",
                "postgres://admin:s3cr3t@ledger-db.example.com:5432/app?sslmode=require",
                some("ledger-db.example.com", Some(5432)),
            ),
            // A scheme-form URL needs no special variable name.
            (
                "X",
                "https://fraud-score.payments.svc",
                some("fraud-score.payments.svc", None),
            ),
            // The scheme is case-insensitive; the host is lower-cased.
            (
                "API",
                "HTTPS://API.Example.COM/v1",
                some("api.example.com", None),
            ),
            // userinfo is up to the LAST `@` of the authority.
            (
                "API",
                "http://a:b@c@host.example.com",
                some("host.example.com", None),
            ),
            // Bare host:port with a qualifying variable name.
            (
                "LEDGER_DB_HOST",
                "ledger-db.example.com:5432",
                some("ledger-db.example.com", Some(5432)),
            ),
            (
                "cache_addr",
                "cache.example.com:6379",
                some("cache.example.com", Some(6379)),
            ),
            (
                "PAYMENT_ENDPOINT",
                "pay.example.com",
                some("pay.example.com", None),
            ),
            // A bare name with a qualifying variable name (a Service in the same namespace).
            ("CHECKOUT_HOST", "checkout-api", some("checkout-api", None)),
            // The same value under a variable name that does not qualify is not a host.
            ("TIMEOUT", "ledger-db.example.com:5432", None),
            ("CHECKOUT", "checkout-api", None),
            // One trailing dot (an absolute name) is dropped.
            (
                "UP_SERVER",
                "api.example.com.",
                some("api.example.com", None),
            ),
            // Not hosts at all.
            ("X", "", None),
            ("X_URL", "   ", None),
            ("X_URL", "http://", None),
            ("X_URL", "http://$(HOST):80", None),
            ("X_URL", "redis://[::1]:6379", None),
            ("X_URL", "mailto:someone", None),
            ("X_URL", "1http://host.example.com", None),
            // Bad ports: 0, above 65535, empty, not a number, a second colon.
            ("X_HOST", "host.example.com:0", None),
            ("X_HOST", "host.example.com:65536", None),
            ("X_HOST", "host.example.com:", None),
            ("X_HOST", "host.example.com:http", None),
            ("X_HOST", "a:80:90", None),
            // A bare value with `@` could be `user:pass@host`: refused, never kept.
            ("DB_HOST", "user:pw@db.example.com", None),
            // A password with a `/` splits the authority wrongly, so the value is refused.
            ("X_URL", "https://u:123/ss@host.example.com/", None),
        ];
        for (var, value, expected) in table {
            assert_eq!(parsed(var, value), expected, "{var}={value}");
        }
    }

    #[test]
    fn hosts_are_dns_labels_only() {
        // provenance: derived from RFC 1035 section 2.3.4: a label is 1 to 63 characters of
        // letters, digits and hyphens, not starting or ending with a hyphen; a name is at most
        // 253 characters.
        let long_label = "a".repeat(64);
        let long_host = format!("{}.example.com", vec!["a".repeat(60); 4].join("."));
        assert_eq!(long_host.len(), 4 * 60 + 3 + ".example.com".len());
        for host in [
            "-bad.example.com",
            "bad-.example.com",
            "bad_name.example.com",
            "a..b",
            ".a",
            long_label.as_str(),
            long_host.as_str(),
        ] {
            assert_eq!(parsed("X_HOST", host), None, "{host}");
        }
        let longest_label = "a".repeat(63);
        assert_eq!(parsed("X_HOST", &longest_label), some(&longest_label, None));
    }

    #[test]
    fn a_value_past_the_bound_is_not_read() {
        // provenance: derived from rule D5 (bounded parsing) and `MAX_VALUE_LEN` = 2048.
        let long = format!("https://{}.example.com", "a".repeat(MAX_VALUE_LEN));
        assert_eq!(parsed("X_URL", &long), None);
    }

    #[test]
    fn what_is_kept_is_the_variable_the_host_and_the_port_only() {
        // provenance: derived from rule D7 and the plan ("the original string is dropped"):
        // the result has no field a credential could sit in.
        let r = host_of_env(
            "DB_URL",
            "postgres://admin:s3cr3t@db.example.com:5432/app?password=hunter2#frag",
        )
        .expect("a host");
        let shown = format!("{r:?}");
        for secret in ["admin", "s3cr3t", "hunter2", "frag", "app", "postgres"] {
            assert!(!shown.contains(secret), "{secret} leaked into {shown}");
        }
        assert_eq!(r.var, "DB_URL");
    }
}
