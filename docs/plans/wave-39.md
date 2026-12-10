# Wave 39: Upgrade check, Certificates, Best practice, Helm Hooks (survey features 7 to 10)

> Written against `b27defe` (Waves 31 to 33 and 35 to 38 merged). Contract: `design/mock/index.html` blocks
> "7. Upgrade check", "8. Certificates", "9. Best practice", "10. Helm hooks" and `design/mock/NOTES.md`
> "Feature gaps" rows 7 to 10. Mock states: `gupg` (1.35, 1.36, 1.37), `gupgst` (partial), `gsec`, `gcert`,
> `gskip` (comma list), `ghook` (failing, failed, gone). Deep links `#screen=upgrade&gupg=...`,
> `#screen=checks&gskip=...`, `#ghook=...`. This wave does not touch the SRE agent screens or Settings > SRE
> agent (Wave 34).

## Feature 8 (Certificates) was stopped here; built in Wave 39b (see "As built: Certificates" at the end)

The lock file has no X.509 parser: `pem`, `rustls-pki-types`, `rustls-webpki`, `const-oid` and `ring` do not give
subject, issuer, SANs and dates, and DER of a Secret is untrusted input (D5), so we do not hand-write it. No
Certificates toggle or pane section is drawn (F7). Options (facts gathered in a throw-away project, `cargo tree`
and `cargo metadata`, 2026-12-10; neither is in `Cargo.lock`):

| Crate | Licence | New packages it pulls in (not yet in the lock) |
|---|---|---|
| `x509-parser` 0.18.1 | MIT OR Apache-2.0 | asn1-rs 0.7.2, asn1-rs-derive, asn1-rs-impl, der-parser 10.0.0, deranged, minimal-lexical, nom 7.1.3, num-conv, oid-registry 0.8.1, powerfmt, rusticata-macros, time 0.3.55, time-core, time-macros (14) |
| `x509-cert` 0.3.1 (plus `pem-rfc7468` via its `pem` feature) | Apache-2.0 OR MIT | base64ct, der 0.8.3, der_derive, flagset (Apache-2.0), pem-rfc7468 1.0.0, spki 0.8.1, tls_codec 0.4.2, tls_codec_derive, zeroize_derive (9) |

All licences are on `deny.toml`'s allow list. `x509-parser` parses names, SANs, validity and key type in one call;
`x509-cert` is RustCrypto and needs more code on our side (names and SAN extension decoding) but pulls fewer
crates. Owner decision needed; nothing is added until then. Everything the feature needs besides the parser
(PEM read of `tls.crt` only through a `get` that never keeps `tls.key`, the D7 line, sorting by expiry) waits.

## What the code is today

1. `ClusterBackend` has `budgets` (IR-8, `BudgetState`), `api_services`, `object_snapshots` (full objects of
   Deployments, StatefulSets, DaemonSets, ...), `server_version`, `watch_nodes` (`NodeRow::kubelet_version`) and
   the Helm reads in `kube_backend/helm` (the manifest of a revision is read by `values::manifest_at`).
2. Helm stores a release as JSON with a `hooks` array next to `manifest`. Each hook has `name`, `kind`, `path`,
   `events`, `weight`, `delete_policies`, and `last_run {started_at, completed_at, phase}` with phase one of
   Unknown, Running, Succeeded, Failed (observed: Helm `pkg/release/hook.go` v3.19.0 and `pkg/release/v1/hook.go`
   v4.0.0, fetched from raw.githubusercontent.com 2026-12-10). In Helm 3 the rendered hooks are **not** part of
   `manifest`, so parsing `helm.sh/hook` annotations from the manifest finds nothing: hooks come from `hooks`.
   `kube_backend/helm/stored.rs` declares neither.
3. Screens are `Screen` / `NavItem` variants drawn in `app/content.rs`; Wave 37 keeps a per-context table in
   `settings.toml` (`[problems_seen]`).

## Calls made (each is an owner question at the end)

- **Removal table covers releases up to v1.32 only.** Source: the "Deprecated API Migration Guide", fetched raw
  with curl 2026-12-09 UTC, `https://kubernetes.io/docs/reference/using-api/deprecation-guide/`, saved and read
  line by line. Its "Removed APIs by release" lists v1.16, v1.22, v1.25, v1.26, v1.27, v1.29 and v1.32 and no
  section for v1.33 to v1.37. The page does not say "nothing was removed in v1.33", so a missing section is
  **not** a zero. For a target of v1.33 or later the screen lists the removals up to v1.32 that apply
  and marks "Removals in v1.33 to v1.NN: Unsupported, the guide has no entry for those releases", so "nothing
  found" is never drawn for them. This differs from the mock ("known up to v1.36", rows for 1.35 and 1.36
  that are placeholders). The mock's two placeholder rows are not data and are not built. A removal at release R
  is a break for every target >= R (the API version is still gone), so v1.32's FlowSchema removal shows for
  v1.35.
- **"In use" is read from the stored manifest of each Helm release's newest revision** (apiVersion and kind of
  every object). Live objects are converted by the API server and cannot be asked in their old version; the
  deprecated-API metric (`apiserver_requested_deprecated_apis`) is not read. The panel says so in one line:
  "Stored Helm manifests were checked. Clients that still ask for a removed version are not seen." A release
  whose manifest cannot be read is named in a compact line (`Partial`), never skipped.
- **Kubelet skew** follows the version skew policy page (observed 2026-12-10,
  `https://kubernetes.io/releases/version-skew-policy/`): "kubelet must not be newer than kube-apiserver";
  "may be up to three minor versions older (kubelet < 1.25 may only be up to two minor versions older)". The
  mock marks only a gap above 3; this wave also marks a kubelet **newer** than the target ("Blocks: newer than
  v1.NN") and uses 2 for kubelets below v1.25. A kubelet version that does not parse (`v1.31.6+k3s1` parses:
  the part after `+` is build metadata) is Unsupported with the text.
- **Webhooks are not read.** No `ClusterBackend` read of webhook configurations exists; adding it is an
  interface request (IR-11, `docs/interface-requests.md`) and is left out. The panel is "Aggregated APIs"
  (`api_services`, the same read as Problems) with a muted line "Webhook configurations are not read." Mock
  difference.
- **Disruption budgets** use `budgets` (the Problems read). "Drains it would hold up" (needs pod-to-node
  placement) is not built. The count on the upgrade screen and on Problems come from the same read and are
  tested equal.
- **Best practice reads specs only.** "Runs as root" cannot be known from the spec, so the check is
  "Not required to run as non-root" (Pod Security restricted: `runAsNonRoot` must be true on the pod or the
  container). The mock's ten checks are kept in their groups with spec-truthful words; the list below is
  closed (an enum, no wildcard arms). Skips are keyed by **context, check id, kind, namespace, name**, not name
  alone (two namespaces can share a name). Skips live in `settings.toml` `[check_skips]`, nothing is written to
  the cluster. An unknown check id in the file is a `SettingsIssue` and is dropped.
- **Hooks come from the release's `hooks` array**; result is `last_run.phase`; "Failing" is Running with
  attempts we cannot know, so the app says only Running. The mock's Job, last pod, events, masked log and
  "Most likely cause" need object reads and a log mask; they are **not built** (listed difference). A failed hook
  is named in the line above the table from `last_run.phase == Failed` and the release status.

## Checks (feature 9), closed list, derived from the pages observed 2026-12-10

| Id | Group | Rule (spec only) | Provenance |
|---|---|---|---|
| `replica` | Reliability | Deployment/StatefulSet `spec.replicas` is 1 (unset means 1) | derived: `replicas` default 1 (API reference Deployment) |
| `pdb` | Reliability | no PodDisruptionBudget in the namespace whose `selector` matches the pod template labels (matchLabels and matchExpressions; empty selector selects all pods in policy/v1: guide v1.25 PDB note) | observed: deprecation guide v1.25, PDB tasks page |
| `probe` | Reliability | a container with no `readinessProbe` | observed: probes task page |
| `limits` | Resources | a container with no `resources.limits.memory` | observed: pod QoS page (memory limit and request) |
| `requests` | Resources | a container with neither `requests.cpu` nor `requests.memory` | derived: scheduler uses requests (QoS page) |
| `tag` | Images | image has no tag and no digest, or tag `latest`; `@sha256:` pins and `host:5000/img` (colon in the registry part) are not "no tag" | observed: images page (no tag means latest; digests are immutable) |
| `root` | Pod Security, restricted | `runAsNonRoot` is not true for a container (container value, else pod value), or `runAsUser` is 0 | observed: Pod Security Standards |
| `esc` | Pod Security, restricted | `allowPrivilegeEscalation` is not false | observed: PSS |
| `host` | Pod Security, baseline | `hostNetwork`, `hostPID`, `hostIPC` true, or a `hostPath` volume | observed: PSS baseline |
| `priv` | Pod Security, baseline | a container with `privileged: true` | observed: PSS baseline |

Each check covers init and regular containers (ephemeral containers are not in a template). A DaemonSet is
checked like the others; `replica` does not apply to it (it is "not applicable", not a pass).

## Slices (commit and push each; the cut line is after slice 4)

| # | Slice | Result |
|---|---|---|
| 0 | This plan | pushed |
| 1 | Upgrade check, headless | core `upgrade` types, api `upgrade` (table, skew, report), `ClusterBackend::helm_manifests` (default `Unsupported`), `Api::upgrade_check` |
| 2 | Best practice, headless | core `checks` types, api `checks` (the ten rules), `ClusterBackend::check_inputs`, `[check_skips]` setting, `Api::best_practice` |
| 3 | Hooks, headless | `ReleaseHooks` from the `hooks` array, `Api::release_hooks` |
| 4 | Screens | Upgrade check and Best practice under Cluster, Best practice section on workload panes, Hooks tab on the Helm page |
| 5 | Renders | `examples/w39_checks.rs`, `mock_*.png` pairs, fixes |

## Tests and provenance

- **observed R** (deprecation guide, curl 2026-12-09 UTC): each row of the table, in the test beside the row.
- **observed S** (version skew policy, 2026-12-10): skew limits; the arithmetic is written in each test.
- **observed H** (Helm source 2026-12-10): hook JSON field names, phases and delete policy names; the
  fixture is hand-written JSON of that shape, never produced by our code.
- **observed P** (Pod Security Standards, images, QoS, probes and PDB pages, 2026-12-10): the check rules.
- **derived**: counts agree across screens (Upgrade check vs Problems budgets, Best practice list vs pane
  section), skip keys, and every number a test asserts is worked by hand in the test.
- Anything not found on those pages stays `pending` in its test.

## Render and compare (rule F6)

`crates/kubecortex-app/examples/w39_checks.rs` over `FixtureBackend` (no network), to
`/tmp/claude-1000/s/868911555718/scratchpad/w39/`, matching `mock_*.png` from headless Chrome on the deep links.

## As built (2026-12-10)

- Interface requests: IR-11 `helm_manifests`, IR-12 `kubelet_versions`, IR-13 `check_inputs`,
  IR-14 `release_hooks`. Webhook configurations are not read (no IR filed for them yet).
- Feature 8, Certificates: not built. No X.509 parser is in the lock; stopped for an owner decision
  (options: `x509-parser` 0.18.1 with 14 new packages, or `x509-cert` 0.3.1 plus `pem-rfc7468`
  with 9; all licences are on the `deny.toml` list).
- Screens: Upgrade check and Best practice (Cluster group), a Hooks tab on the Helm release page
  with a failed badge, and a Best practice section on Deployment, StatefulSet and DaemonSet panes.
  Skips live in `[check_skips]` of the settings file, one array per context.
- Removed APIs: the guide covers v1.16 to v1.32. A later target lists removals up to v1.32 and says
  Unsupported for the rest; it never says nothing.
- Known differences from the mock (render pairs in the report): no webhooks panel rows, no
  "drains it would hold up" column, no deprecated-API metric row, no "Most likely cause", no
  Job or log reads in the hooks tab, no "gone" state, "Failing: attempt N of M" shows as Running,
  the "Runs as root" check reads "Not required to run as non-root", the fixture has 10 workloads
  where the mock shows 14, and the fixture node `ip-10-4-3-08` stays at kubelet v1.34.1 (the mock
  has v1.31.6, which feeds its skew row).
- Renders: `crates/kubecortex-app/examples/w39_checks.rs`.

## As built: Certificates (Wave 39b)

Owner decision 2026-12-10: `x509-cert` (RustCrypto) with its `pem` feature, in `kubecortex-core`
(headless; `jiff` was already there). `cargo deny check` passes. New packages in `Cargo.lock`
(10): base64ct, der, der_derive, flagset, pem-rfc7468, spki, tls_codec, tls_codec_derive,
x509-cert, zeroize_derive. `pem-rfc7468` comes in through `x509-cert`'s `pem` feature
(`Certificate::load_pem_chain`); it is not a direct dependency.

- Where the mock puts it: not a sidebar entry. It is an "All Secrets / Certificates" toggle on the
  Secrets screen plus a Certificate section on TLS Secret panes (`SCREENS.secrets` with `gsec`,
  `gCertList`, `gCertSec`, mock lines 7007 to 7048; `NAV` has no Certificates item). So no `Screen`
  or `NavItem` was added and the sidebar tests are unchanged.
- IR-15 `ClusterBackend::tls_certificates` (default `Unsupported`). The list asks for
  `fieldSelector=type=kubernetes.io/tls` (Secret supports the `type` field selector: Kubernetes
  "Field selectors" page, read 2026-12-10), so Opaque Secrets are not transferred. The API server
  cannot return one key, so `tls.key` does cross the wire in the same object; the decoder keeps the
  text of `tls.crt` and skips every other value unread (`kube_backend/tls_reads.rs`), and
  `TlsSecretCrt` has no field for a key. A decode failure is reported without the server's text.
  Tests: a sentinel `tls.key` and an Opaque sentinel never appear in the value or its `Debug`,
  a 403 is `Forbidden` (not an empty list), the request carries the field selector.
- Core `certs`: `parse_pem` (first certificate of the bundle is the leaf; subject CN, RFC 4514
  subject, SANs, issuer, validity as `jiff::Timestamp` via `to_unix_duration`, key type, RSA
  modulus bits read with `der`, chain length), `certificate_report` (sorted by `notAfter`, then the
  unreadable by name). PEM only: raw DER is an Unsupported line. A certificate with no CN is a
  value (SAN-only), not a failure. Years before 1970 cannot be read by `der` and are Unsupported.
- Window: `Thresholds::certificate_window` (30 days) from the SRE `CertificateExpiry` detector,
  with its inclusive boundary (`left > window` skips). Tint: expired is bad, inside the window is
  warn. The detector's 3-day High line (`certificate_high`) is not used on this screen.
- Used by: Ingresses from the IR-5 references read (`spec.tls[].secretName`); `Unknown` when that
  read fails, never "none". A reference to a missing Secret is not counted.
- Api: `Api::certificate_reads` (one ticket: IR-15 and IR-5) and `Api::certificate_report`. The
  Secrets screen and the Secret pane share one read and one report (`screens/secrets/certs.rs`).
- Tests (provenance `derived`, from `openssl x509` output saved in `testdata/certs/expected.txt`,
  made by `testdata/certs/generate.sh`, run locally 2026-12-10): parse, expiry sort, threshold
  boundary to the second, unparseable input, key never kept, proptest that arbitrary and damaged
  bytes never panic.
- Known differences from the mock (render pairs in the report): the toggle sits left, below the
  tab bar, not in the header's right corner; no red chip at 7 days or less (the mock's 7 is not a
  threshold the SRE detector has; expired is red, inside 30 days is amber); the Used by column
  names Ingresses only (the mock also lists Deployments and others); the refused state says the
  list was refused, where the mock assumes list is allowed and get is not; the unreadable state is
  drawn from a Secret that holds text, where the mock marks `edge-proxy-tls`; the key note is a
  line under the table, not in the summary line; the whole row of an expired or expiring
  certificate is tinted; the IP SAN `10.0.0.7` is listed; the pane section shows the chain as "leaf
  and N more in the bundle" and does not claim the later certificates are intermediates; the
  fixture dates are against the fixture clock 2027-01-15, so the mock's 2026 dates differ.
- Left for the owner: the text of rule D7 ("Secret values stay hidden until an explicit reveal")
  does not yet name the public certificate as an exception; `docs/engineering-rules.md` was not
  changed.
- Renders: `crates/kubecortex-app/examples/w39b_certs.rs`.
