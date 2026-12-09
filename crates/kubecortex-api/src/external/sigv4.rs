//! AWS Signature Version 4 for a GET with no body, written by hand on `hmac` and `sha2`
//! (design section 8; the spec is AWS's "Signature Version 4 signing process").
//!
//! Only what a Prometheus read needs: a GET, the signed headers `host`, `x-amz-date` and, with
//! temporary credentials, `x-amz-security-token`, and the hash of an empty body. The caller
//! passes the time (from the injected clock) and the service (`aps`, or `service` in AWS's own
//! test vectors).

use super::secret::Secret;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

type HmacSha256 = Hmac<Sha256>;

/// The signing keys of one request.
#[derive(Debug, Clone)]
pub(crate) struct Keys {
    /// The access key id.
    pub access_key_id: String,
    /// The secret access key.
    pub secret_access_key: Secret,
    /// The session token of temporary credentials.
    pub session_token: Option<Secret>,
}

/// Why a request could not be signed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SignError {
    /// The URL has no host.
    #[error("the address has no host to sign for")]
    NoHost,
    /// The time is outside the range a date can show.
    #[error("the time to sign with is out of range")]
    Time,
    /// The key cannot be used by the MAC.
    #[error("the secret access key cannot be used to sign")]
    Key,
}

/// The headers to add to the request.
#[derive(Debug, Clone)]
pub(crate) struct Signed {
    /// `x-amz-date`, `YYYYMMDDTHHMMSSZ`.
    pub amz_date: String,
    /// The `Authorization` header.
    pub authorization: Secret,
    /// `x-amz-security-token`, when the keys are temporary.
    pub security_token: Option<Secret>,
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        // Writing to a String cannot fail.
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hmac(key: &[u8], data: &[u8]) -> Result<Vec<u8>, SignError> {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(key).map_err(|_| SignError::Key)?;
    mac.update(data);
    Ok(mac.finalize().into_bytes().to_vec())
}

/// RFC 3986 unreserved characters stay; everything else is `%XX` in upper case.
fn encode(bytes: &[u8], keep_slash: bool) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &byte in bytes {
        let plain = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~')
            || (keep_slash && byte == b'/');
        if plain {
            out.push(char::from(byte));
        } else {
            // Writing to a String cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Percent-decodes `%XX` only (a `+` stays a plus: AWS does not read it as a space).
fn decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let pair = bytes.get(at + 1..at + 3).and_then(|two| {
            let text = std::str::from_utf8(two).ok()?;
            u8::from_str_radix(text, 16).ok()
        });
        if let (b'%', Some(value)) = (byte, pair) {
            out.push(value);
            at += 3;
        } else {
            out.push(byte);
            at += 1;
        }
    }
    out
}

/// The canonical query: names and values decoded, encoded again, sorted by name then value.
fn canonical_query(raw: Option<&str>) -> String {
    let mut pairs: Vec<(String, String)> = raw
        .unwrap_or_default()
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            (encode(&decode(name), false), encode(&decode(value), false))
        })
        .collect();
    pairs.sort();
    pairs
        .into_iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// The host header as sent: the host, and the port when it is not the scheme's default.
fn host_header(url: &reqwest::Url) -> Result<String, SignError> {
    let host = url.host_str().ok_or(SignError::NoHost)?;
    Ok(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

/// Signs a GET of `url` at `now_unix` (seconds) for `service` in `region`.
///
/// # Errors
///
/// [`SignError`] when the URL has no host, the time is out of range or the key is unusable.
pub(crate) fn sign_get(
    url: &reqwest::Url,
    now_unix: i64,
    region: &str,
    service: &str,
    keys: &Keys,
) -> Result<Signed, SignError> {
    let moment = jiff::Timestamp::from_second(now_unix).map_err(|_| SignError::Time)?;
    let amz_date = moment.strftime("%Y%m%dT%H%M%SZ").to_string();
    let day = moment.strftime("%Y%m%d").to_string();
    let host = host_header(url)?;
    let path = if url.path().is_empty() {
        "/"
    } else {
        url.path()
    };
    // Not S3: the path as sent is encoded once more.
    let canonical_path = encode(path.as_bytes(), true);

    let mut headers = vec![
        ("host".to_owned(), host),
        ("x-amz-date".to_owned(), amz_date.clone()),
    ];
    if let Some(token) = &keys.session_token {
        headers.push(("x-amz-security-token".to_owned(), token.expose().to_owned()));
    }
    headers.sort();
    let canonical_headers = headers.iter().fold(String::new(), |mut text, (n, v)| {
        text.push_str(n);
        text.push(':');
        text.push_str(v);
        text.push('\n');
        text
    });
    let signed_headers = headers
        .iter()
        .map(|(n, _)| n.as_str())
        .collect::<Vec<_>>()
        .join(";");

    let canonical_request = format!(
        "GET\n{canonical_path}\n{}\n{canonical_headers}\n{signed_headers}\n{}",
        canonical_query(url.query()),
        sha256_hex(b"")
    );
    let scope = format!("{day}/{region}/{service}/aws4_request");
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );
    let k_date = hmac(
        format!("AWS4{}", keys.secret_access_key.expose()).as_bytes(),
        day.as_bytes(),
    )?;
    let k_region = hmac(&k_date, region.as_bytes())?;
    let k_service = hmac(&k_region, service.as_bytes())?;
    let k_signing = hmac(&k_service, b"aws4_request")?;
    let signature = hex(&hmac(&k_signing, to_sign.as_bytes())?);
    Ok(Signed {
        amz_date,
        authorization: Secret::new(format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, \
             Signature={signature}",
            keys.access_key_id
        )),
        security_token: keys.session_token.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key pair of AWS's published `SigV4` test suite.
    fn suite_keys() -> Keys {
        Keys {
            access_key_id: "AKIDEXAMPLE".to_owned(),
            secret_access_key: Secret::new("wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY"),
            session_token: None,
        }
    }

    fn at(text: &str) -> i64 {
        text.parse::<jiff::Timestamp>().unwrap().as_second()
    }

    fn url(text: &str) -> reqwest::Url {
        reqwest::Url::parse(text).unwrap()
    }

    #[test]
    fn get_vanilla_from_the_aws_test_suite() {
        // provenance: observed. AWS Signature V4 test suite, case `get-vanilla`, read on
        // 2026-12-09 from
        // https://raw.githubusercontent.com/boto/botocore/develop/tests/unit/auth/aws4_testsuite/get-vanilla/
        // (a copy of the suite AWS publishes). Request: GET / on example.amazonaws.com, region
        // us-east-1, service "service", 20150830T123600Z. get-vanilla.creq (canonical request)
        // and get-vanilla.sts (string to sign, hash line bb579772...7e63) and get-vanilla.authz:
        //   AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request,
        //   SignedHeaders=host;x-amz-date,
        //   Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31
        let signed = sign_get(
            &url("https://example.amazonaws.com/"),
            at("2015-08-30T12:36:00Z"),
            "us-east-1",
            "service",
            &suite_keys(),
        )
        .unwrap();
        assert_eq!(signed.amz_date, "20150830T123600Z");
        assert_eq!(
            signed.authorization.expose(),
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, \
             SignedHeaders=host;x-amz-date, \
             Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31"
        );
    }

    #[test]
    fn get_vanilla_query_order_key_case_from_the_aws_test_suite() {
        // provenance: observed. Same suite, case `get-vanilla-query-order-key-case`, read on
        // 2026-12-09 from the same place. Request: GET /?Param2=value2&Param1=value1; its
        // canonical query is `Param1=value1&Param2=value2` (sorted by name) and
        // .authz ends in
        // Signature=b97d918cfa904a5beff61c982a1b6f458b799221646efd99d3219ec94cdf2500
        let signed = sign_get(
            &url("https://example.amazonaws.com/?Param2=value2&Param1=value1"),
            at("2015-08-30T12:36:00Z"),
            "us-east-1",
            "service",
            &suite_keys(),
        )
        .unwrap();
        assert!(
            signed.authorization.expose().ends_with(
                "Signature=b97d918cfa904a5beff61c982a1b6f458b799221646efd99d3219ec94cdf2500"
            ),
            "{:?}",
            signed.authorization.expose().len()
        );
    }

    #[test]
    fn a_promql_query_is_canonicalised_decoded_then_encoded_and_sorted() {
        // provenance: derived from the AWS SigV4 documentation ("Create a canonical request"):
        // each query name and value is URI-encoded (unreserved characters only, `%XX` in upper
        // case, a space is %20), then pairs are sorted by name. The query below is the one the
        // instant query path builds for `up{job="a b"}`; `{` is %7B, `"` is %22, `=` inside a
        // value is %3D, a space is %20 (a `+` on the wire is a plus, not a space).
        let canonical = canonical_query(Some("query=up%7Bjob%3D%22a%20b%22%7D&time=1+2&a="));
        assert_eq!(canonical, "a=&query=up%7Bjob%3D%22a%20b%22%7D&time=1%2B2");
    }

    #[test]
    fn the_path_is_encoded_a_second_time() {
        // provenance: derived from the AWS SigV4 documentation: "each path segment must be URI-
        // encoded twice (except for Amazon S3 which only gets URI-encoded once)". The URL path
        // `/a%20b/c` is sent as is, so the canonical path is `/a%2520b/c`.
        let u = url("https://example.amazonaws.com/a%20b/c");
        assert_eq!(encode(u.path().as_bytes(), true), "/a%2520b/c");
    }

    #[test]
    fn a_session_token_is_signed_and_returned() {
        // provenance: derived from the AWS documentation for temporary credentials: the token
        // goes in `x-amz-security-token`, which joins the signed headers, sorted after
        // x-amz-date.
        let mut keys = suite_keys();
        keys.session_token = Some(Secret::new("example-session-token"));
        let signed = sign_get(
            &url("https://example.amazonaws.com/"),
            at("2015-08-30T12:36:00Z"),
            "us-east-1",
            "service",
            &keys,
        )
        .unwrap();
        assert!(
            signed
                .authorization
                .expose()
                .contains("SignedHeaders=host;x-amz-date;x-amz-security-token,")
        );
        assert_eq!(
            signed.security_token.as_ref().map(Secret::expose),
            Some("example-session-token")
        );
    }

    #[test]
    fn a_non_default_port_is_part_of_the_signed_host() {
        // provenance: derived from RFC 9110: the Host header carries the port when it is not the
        // scheme's default, and the signed host must equal the header sent.
        assert_eq!(
            host_header(&url("https://example.amazonaws.com:8443/")).unwrap(),
            "example.amazonaws.com:8443"
        );
        assert_eq!(
            host_header(&url("https://example.amazonaws.com:443/")).unwrap(),
            "example.amazonaws.com"
        );
    }
}
