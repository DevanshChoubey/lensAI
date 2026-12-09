# Wave 36 (part): Prometheus External URL

Design: `docs/plans/2026-12-09-sre-agent-design.md` section 8. Mock: `design/mock/index.html`
(`w16ExtCard`, `#screen=settings&setPane=context&promext=set`). Rules: `docs/engineering-rules.md`.

## What it does

Settings > Context > Metrics source gets **External URL**: a URL, authentication (none, bearer token,
basic, AWS SigV4), a Test button, Save. Every metrics read (source check, exporter probe, range
queries, the cache) works over it as over an in-cluster Service.

## Decisions made while planning (facts read from the repo)

- **No Offline switch exists** (no setting, no UI, not in the mock outside this card; Wave 13 `13g`
  was never built). Not invented here. The gate is an `OfflineGate` (shared flag) checked in the one
  function that sends (`external::client::send`); with the gate set nothing is sent. Nothing sets it
  yet; when the switch is built it holds the same gate. Reported as not done.
- **No new crate in Cargo.lock.** `kubecortex-api` gains direct dependencies `hmac 0.13` and
  `sha2 0.11` (both already in the lock, on `digest 0.11`); hex is written by hand. Proven with
  `git diff Cargo.lock` (only the `kubecortex-api` dependency list may change).
- **Keychain.** `assistant/vault.rs` is the only keyring user and Wave 31 deletes it; the new module
  copies its pattern (`Items`-style trait with an in-memory test impl; the real keychain is never
  called in tests) and does not import it. Wave 31 must keep `keyring` in `kubecortex-api`.
- **Amazon Managed Prometheus and `/api/v1/status/buildinfo`**: could not be confirmed from AWS's
  docs (pages render without text here). The check asks buildinfo first; when that answer is not a
  Prometheus envelope (404 and the like) it asks `query=vector(1)` once, reports version `None`, and
  the card names the path asked. Whether AMP serves buildinfo is `pending`.
- **HTTP lives in `kubecortex-api`** (reqwest; `kubecortex-kube` is frozen, C8). Reuses its public
  `classify_response`, `parse_buildinfo`, `parse_instant`, `parse_range`, `BODY_LIMIT`,
  `QUERY_TIMEOUT`. Redirects are off, the URL may not carry userinfo.
- `PrometheusEndpoint` gets `external: Option<ExternalPrometheus>` and `MetricsTransport::External`.
  For an external endpoint `namespace`, `service` are empty and `port` 0; every reader has an explicit
  external arm (target, cache key, words).

## Tasks (TDD: failing test first, one commit each)

1. **Core types** (`kubecortex-core/src/metrics/external.rs`): `ExternalPrometheus {url, auth}`,
   `ExternalAuth {None, Bearer, Basic{user}, SigV4{region, credentials}}`, `AwsCredentials
   {Profile{name}, Keys{access_key_id}}`, `ExternalFailure {Refused{status}, CannotConnect{detail},
   NotPrometheus{path, detail}, Offline, CredentialsUnavailable{detail}}`, `ExternalTest
   {Reachable{version, path, elapsed_ms, missing}, Failed(ExternalFailure)}`,
   `MetricsSource::External`, `MetricsSourceStatus::ExternalFailed(ExternalFailure)`.
   Settings table `mode = "external"` with url/auth/user/region/aws_profile/aws_access_key_id.
   Tests: round trip; userinfo URL, non-http URL, missing field are `SettingsIssue`s.
2. **SigV4** (`kubecortex-api/src/external/sigv4.rs`): `sign_get(url, now, region, service, keys)`
   returns the headers. Tests against the AWS test suite (`get-vanilla`, `get-vanilla-query-order-
   key-case`, source and date in the test), session token header, canonical query from a real
   PromQL string (hand derived), double-encoded path.
3. **AWS profile reader** (`external/aws_profile.rs`): `[name]` in credentials, `[profile name]` in
   config, paths passed in, temp-dir tests; `role_arn`, `sso_*`, `credential_process`,
   `web_identity_token_file` give `Unsupported`; nothing cached.
4. **Secrets** (`external/secrets.rs`): `SecretStore` (get/set/delete) over the OS keychain and a map;
   account names per context and kind; redacted `Secret`; resolution of `ExternalAuth` into
   `Credentials`. Test: no secret string in settings TOML, `Debug` or error text for every auth kind.
5. **Client** (`external/client.rs`): GET with timeout, body cap, no redirects, auth headers,
   offline gate, failure classification. Tests against a local tokio TCP server: 200, 401/403,
   404 HTML, non-JSON, connection refused, timeout, redirect not followed, gate set sends nothing,
   headers per auth kind.
6. **Backend wiring**: `Reach::fetch` gets an external arm (no kube client needed); `check`,
   `probe`, `query_range` work; cache key includes URL and auth kind; `ClusterBackend::
   prometheus_test_external` (typed, unsaved credentials, writes nothing); Fixture default.
7. **Api**: `metrics_save_external`, `metrics_test_external` (ticket), `metrics_clear_external_secrets`;
   saves write the keychain off the UI thread, the setting last.
8. **App**: first a separate commit that changes the old "later" copy expectations (provenance: the
   approved mock, 2026-12-09), then the External card in `settings/context_pane_external.rs`, words
   for the new status, backend-auth-refused card gets "Use an External URL".
9. **Render**: `examples/external_url.rs` (kittest over FixtureBackend), mock render, PNGs in the
   scratchpad.

## Gates

`cargo fmt --check`, `cargo clippy -p kubecortex-core -p kubecortex-api -p kubecortex-app --all-targets
--all-features -- -D warnings`, targeted `cargo test -p ...`, shared target dir; CI runs the workspace.
