# Wave 12: security findings, access review and spend

Builds on Wave 10 step 0. Capability list from a private research catalogue of public release notes (kept outside the repo);
design only from the mock.

Done when:

- **Vulnerability and config reports are read, not produced.** The app does not scan images (that needs a
  scanner and a database download). It reads Trivy Operator reports when present
  (`aquasecurity.github.io/v1alpha1`: VulnerabilityReport, ConfigAuditReport, RbacAssessmentReport,
  ClusterRbacAssessmentReport, ExposedSecretReport with the secret's location only, never its value).
  Severity is a closed enum (`Critical`, `High`, `Medium`, `Low`, `Unknown` as the report states it); a
  value the app does not know is `Unsupported`. Each report shows its own scan time; the app never
  implies a fresh scan.
- **Built-in checks need no operator.** A closed list in kubecortex-core, each with its source: the Pod Security
  Standards Baseline and Restricted controls (privileged, hostPath, host namespaces, capabilities, runAsNonRoot,
  seccomp, allowPrivilegeEscalation), plus no resource limits and an image without a digest or with
  `:latest`. Each finding names the field path it read. Derived tests cite the PSS page and its read date.
- **Access review is computed in kubecortex-core**, from Roles, ClusterRoles and their bindings: who (user,
  group, ServiceAccount) can read Secrets, exec into pods, create pods, escalate, bind, impersonate, or
  holds a wildcard; aggregated ClusterRoles resolved from their labels. It is a reading of RBAC objects,
  not an authorisation decision: the screen says so, and offers "Check with the API server" (an existing
  SelfSubjectAccessReview for the current user only).
- **Findings appear in object details** (Pods, workloads, Services, Jobs, CronJobs, Roles) and on one
  Security screen with counts by severity and source.
- **CSV export** writes a file the user picks (user action), with the columns drawn in the mock and the
  report time per row.
- **Spend** is shown only from a source the app can name:
  1. OpenCost, if its Service is found and the user enables it: the allocation API through the API server's
     service proxy. The screen names the source and the window.
  2. Otherwise prices the user typed (per vCPU-hour, per GiB-hour, per node-hour, a currency code), times
     requests or allocatable observed while the app was open. Idle is allocatable minus requests.
  3. Otherwise `Unsupported { "no price source" }`. There is no built-in price table.
  Money is integer minor units with an ISO currency code; no floats. Day, week and month views; gaps while
  the app was closed are unknown, not zero.

## Tasks

| Task | Crate | What |
|---|---|---|
| 12a reports | kubecortex-api, kubecortex-core | Trivy Operator kinds, severity enum, per-object join. |
| 12b checks | kubecortex-core | PSS controls and the extra checks, each with provenance. |
| 12c access review | kubecortex-core, kubecortex-api | RBAC resolution, the six questions, aggregation. |
| 12d spend | kubecortex-api, kubecortex-core | OpenCost read, typed prices, idle, the time windows. |
| 12e screens | kubecortex-app | Security screen, detail sections, access review, spend, CSV. After M12. |
| 12f live tests | e2e | PSS checks against real pods on kind (a privileged pod and a restricted one); RBAC review against real Roles; hand-written report CRDs; OpenCost absent state. |

## Mock first (M12)

Security screen with reports, without the operator (built-in checks only), a report older than a week;
a finding in Pod details; access review for a ServiceAccount that can read Secrets through an aggregated
role; spend with OpenCost, with typed prices, with no source; CSV export done.

## Downloads

None (no scanner, no vulnerability database, no price list).
