# ADR-015 — Kubernetes Deployment & Helm Distribution
Status: Accepted

## Context

[ADR-001](001-scope.md) scopes V0.1 to a single memory-only cache.
Load balancing independent copies could send a GET to a different cache
from the one that accepted SET. This decision defines a future installation
contract. It ships no chart and depends on the planned runtime features below.

## Standalone installation

Maintain the official Helm chart alongside the source. Render a Deployment
with exactly one replica and reject any other count during values validation.
Expose no autoscaler or cluster mode. Use Recreate to avoid planned rollout
overlap. [Deployment replacement](https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#recreate-deployment)
can still overlap a terminating Pod after manual deletion. Recreate provides
no fencing or absolute singleton guarantee. Restarts, upgrades and rollbacks
can interrupt service and lose the entire cache. Clients must tolerate cold
starts and rebuild from their source of truth.

Use separate ClusterIP Services for RESP2 and HTTP management. Allow resources,
nodeSelector, affinity, tolerations, labels and annotations. Keep selectors
release-specific and stable across upgrades. Use a ConfigMap for non-sensitive
settings and existing Secrets for sensitive inputs. Support Linux AMD64 and
ARM64 through the same OCI image index.

## Resource discovery

Pass container CPU and memory requests and limits via the
[Downward API](https://kubernetes.io/docs/concepts/workloads/pods/downward-api/)
using resourceFieldRef with explicit units (millicores and bytes). No
Kubernetes API client or RBAC grant is required. Keep all sizing logic in
Rust under [ADR-005](005-autotuning.md). Helm only supplies inputs.

- At startup inspect CPU affinity, cpuset, quota and effective hierarchical
  cgroup v1/v2 limits for CPU and memory. Account for current usage and OS
  limits. Never infer a container cap from a projected limit alone. Missing
  limits can yield node allocatable values. Respect tighter native bounds.
  Use requests as hints in the absence of limits and conservative defaults
  when capacity is unknown.
- Size workers at startup and keep their shard assignments fixed. Target
  75% of effective memory for the whole process by default, configurable
  per ADR-005. Reserve runtime, allocator, metadata and buffer costs before
  dividing storage among workers. This target cannot guarantee an RSS ceiling.
- Bound connections by memory and available file descriptors with headroom.
  Size buffers and queues within budget and apply backpressure. Validate
  explicit overrides against hard limits and report effective settings
  and sources without secrets.

## Security and lifecycle

Follow [ADR-010](010-security.md) and the Kubernetes
[restricted security profile](https://kubernetes.io/docs/concepts/security/pod-security-standards/).
Require non-root execution, a read-only root filesystem,
allowPrivilegeEscalation=false, all Linux capabilities dropped, seccomp
RuntimeDefault and automountServiceAccountToken=false. Require neither
privileged execution nor administrative permissions.

Keep loopback defaults. Require explicit listener configuration for Pod
network access, including probes and scraping. Validate these prerequisites
before enabling network consumers. Provide no external exposure by default.
Offer configurable NetworkPolicy with separate client and management rules.

Configure RESP2 AUTH and native TLS independently. Reference an existing
Secret when AUTH is enabled. Provide no default password or credentials in
values.yaml. Only require and mount a certificate and private key for native
TLS when enabled. Reject incomplete TLS configuration without downgrading.

Under [ADR-010](010-security.md), administrators may choose plaintext RESP2
on private production networks, including AUTH without a service mesh or
other encryption. The chart must allow this combination without requiring
certificates or proof of encrypted transport. Document the administrator's
responsibility for network isolation and the risk of exposing passwords,
keys and values. Recommend encryption. ClusterIP and NetworkPolicy do not
encrypt traffic. Require encrypted transport on public or untrusted paths.
This choice does not relax the separate rules for future peer traffic.

Use [ADR-009](009-observability.md) endpoints and structured JSON logs on
stdout. Expose Prometheus metrics at /metrics. Make ServiceMonitor opt-in,
disabled by default. A normal install requires no Prometheus Operator or
other add-on.

- Gate other probes on startup via /healthz. Allow initialization time.
- Route traffic only when /readyz indicates admission is possible. Withdraw
  readiness during shutdown or sustained overload.
- Keep liveness on /healthz cheap and independent of queue depth. Require
  sustained failure with thresholds tested under load before restarting.
- On SIGTERM withdraw readiness, stop admission and drain accepted work
  within the termination grace period. Bound shutdown even for slow clients.

## Distribution and validation

Apply [ADR-014](014-release-engineering.md) to the chart. Set an explicit
SemVer chart version and separate quoted appVersion identifying BeeCache.
Support immutable image index digests. Only the authorized release pipeline
may publish the validated OCI chart to oci://ghcr.io/mtzorzi/charts/beecache.
Sign its digest and verify integrity and expected signer before promotion.
Link chart version and digest, image index and platform digests, tag and
full Git revision in provenance. Preserve verification evidence in mirrors.
Support alternate registries, local packages and locally available images
so local builds, rendering and installation can run without GitHub.
Apply [ADR-000](000-open-source.md) to tooling and dependencies.

Extend the [engineering harness](../development/HARNESS.md) during
implementation. Reuse local checks and release evidence, keeping integration
CI minimal and human authorization mandatory.

1. Run helm lint, validate values.schema.json and test rendering defaults,
   overrides and invalid inputs including two replicas. Run Kubeconform,
   KubeLinter and manifest security tests for privileges, Secret references,
   listener exposure and optional resources. Render all four combinations
   of AUTH and TLS. Check that AUTH alone needs no TLS Secret, TLS alone
   needs no password Secret and incomplete enabled TLS fails validation.
2. In kind test installation, upgrade and rollback. Check startup, probe
   behavior under saturation, graceful shutdown and cold restart recovery.
3. Compare observed sizing against varied requests and limits, including
   omitted limits, fractional CPU, tighter parent cgroups and invalid overrides.
   Validate both target platforms before release.

Clustered deployment requires future decisions under
[ADR-013](013-availability.md). The initial chart contains no cluster settings.

## Future deployment options

The v2 revision preserves the standalone chart contract. It remains
unchanged. Neither option requires a Kubernetes Operator or custom CRDs.

- **[BeeCache Cluster](013-availability.md)**. Evaluate a StatefulSet with
  headless Service DNS discovery, separate authenticated and encrypted
  internal communication and a client Service for ready endpoints. Assess
  a PodDisruptionBudget and topology spread constraints. Coordinate scaling
  and rolling upgrades with version compatibility checks, replica health,
  catch-up and draining. Verify ownership transfer before removal and pause
  on insufficient coverage.
- **[BeeCache Gateway](017-gateway.md)**. Evaluate an independent Helm chart
  with a Deployment, multiple replicas, ClusterIP, per-Pod resource
  auto-tuning and independent horizontal scaling. Local state is disposable
  after draining requests only when no writes are pending. With write-behind,
  stop admission and verify delivery or safe handoff before planned removal.
  Block planned scale-down if pending work cannot be secured. A termination
  grace period cannot prevent loss on a crash.
