# ADR-017 - BeeCache Gateway: Intelligent Routing & Multi-Level Caching
Status: Deferred

## Role and boundaries

Evaluate a separate, optional RESP2 endpoint for the binary-safe
[command subset](002-protocol.md). Clients can still access Server directly.
Scale Gateway and Server independently. Keep standalone V0.1 free of Gateway
hooks, workspace changes and speculative abstractions.

Evaluate safe Rust, Tokio current-thread routing workers with worker-local
state and a Sync Worker for topology and invalidations. At startup apply
[ADR-005](005-autotuning.md) to size bounded connection pools, queues,
buffers and workers. Bound waiting requests and bytes, apply backpressure
and configure connection, request and drain timeouts. Evaluate shared
crates only during implementation. Retain independent binary and OCI
distribution options under [ADR-000](000-open-source.md) and the local-first,
CI-minimal, release-authoritative [release policy](014-release-engineering.md).
See [future Kubernetes deployment](015-kubernetes.md).

## Partition Routing Table

Discover backends automatically via DNS or seeds and obtain versioned
topology from the [cluster](013-availability.md). Evaluate immutable
in-memory snapshots published to routing workers without a global lock
on each request. Bound retained generations and reject version regressions.

- Record partition ID, responsible node IDs, replica endpoints, partition
  state, topology version and migration state. Keep no global key index.
- Track node identity, health checks, available capacity, memory pressure,
  replication lag, observed latency, readiness and draining separately.
  These signals rank eligible nodes. Only the cluster can change ownership.
- Agree on a deterministic mapping from binary key to partition to owne
  set across implementations and restarts. A randomized local hashbrown
  table hash cannot define that contract.

| Mode | Route |
| --- | --- |
| Standalone | Forward directly to the configured server. |
| Replicated Active-Active | Balance across eligible members by health, latency and lag, optionally with key affinity. |
| Distributed Active-Active | Resolve the partition and select an available responsible member allowed by the current migration phase. |

Affinity and health cannot guarantee strong consistency. Evaluate backend
validation of the request's topology version before execution. On stale
maps or concurrent migration, refresh within a bounded deadline and reroute
only when safe. Fail if no eligible owner or verified route exists. Neve
automatically retry a write whose outcome is unknown.

Preserve [per-connection effects and RESP2 reply order](008-networking.md)
under pipelining. Start by serializing dependent commands, bounding in-flight
work and buffered replies. Reject cross-partition multi-key commands before
dispatch until ordering, failure and atomicity semantics are approved.
Even single-partition commands require backend support.

## L1 admission and coherence

L2 is Server or Cluster. An optional Gateway-local L1 microcache would admit
frequently accessed hot data. Evaluate reuse of the shared-nothing
[storage engine](004-storage.md), hashbrown, TTL, memory accounting,
auto-tuning and [adaptive compression](016-memory-compression.md).
Compare TinyLFU frequency admission against simpler pollution controls and
[SIEVE or LRU eviction](007-eviction.md). Reserve an independent memory
budget within the process limit. Cap eligible value size, metadata and TTL.
Select policies, limits and defaults through benchmarks.

1. Evaluate versioned invalidations from L2 for SET, DEL and TTL changes,
   including direct writes and writes through other Gateways. Avoid full
   replication of L1 contents between Gateways.
2. Fence in-flight fills by generation. If a GET starts before DEL and its
   response arrives after invalidation, discard the fill. Detect sequence
   gaps, bypass and clear affected entries, then resume only after a verified
   synchronization point. Reject older versions even after reconnection.
3. Limit L1 lifetime to the lesser of its configured cap and known remaining
   L2 lifetime after subtracting transit and timing uncertainty. Skip fills
   without a safe bound. Invalidate on uncertain deadline changes.
4. Evaluate bounded request coalescing for concurrent misses to prevent
   stampedes. Apply the same generation and authorization checks to waiters.

Short TTLs and asynchronous invalidations reduce stale reads but cannot
eliminate them. Measure stale fills and reads separately from hit rates.

## Configurable write policies

| Policy | Acknowledgment and local state |
| --- | --- |
| Write-through (initial default candidate) | Send to L2, await backend acknowledgment, then update or invalidate L1 before replying. |
| Write-around | Bypass L1 storage, invalidate the entry and forward directly to L2. Return the backend outcome without filling L1. |
| Write-behind (future, explicit opt-in only) | Reserve pending capacity, retain the mutation in L1, acknowledge locally and propagate asynchronously to L2. |

Fence stale fills across writes and invalidate on uncertain outcomes.
Backend acknowledgment implies neither complete replication nor durability.
Write-behind permits temporary inconsistency and loss of acknowledged
writes on crash, shutdown or autoscaling. Restrict operations requiring a
backend result, including conditional writes, until semantics are defined.

Bound pending queues by bytes and operation count. Apply backpressure o
reject before acknowledgment. Preserve per-key order, set deadlines and
surface stalled or ambiguous outcomes for reconciliation. Never silently
evict pending writes or drop them on timeout. Define drain, transfer and
failure handling before enabling this mode. Graceful shutdown cannot
guarantee delivery after crashes.

## Security and observability

Follow [ADR-010](010-security.md) for AUTH, TLS and explicit exposure.
Authenticate Gateway to backends and protect both network hops. Isolate
credentials, pooled connections, cache entries and coalesced requests by
authorization context. Check authorization before hits and discard sessions
with uncertain authentication state. Test identical keys across contexts.

Under [ADR-009](009-observability.md), report L1 and L2 hit rates separately,
backend and routing latency, topology version as a gauge, invalidation lag,
pending synchronization bytes and replication and synchronization failures.
Bound Prometheus labels and exclude keys, payloads and credentials from logs.

## Evidence required

Use [ADR-011](011-testing.md) with matched total resource budgets including
Gateway costs. Compare standalone with distributed features disabled against
the original baseline and replicated mode. Compare direct access against
Gateway with L1 off and on, then write-through against write-behind.
Separate client acknowledgment latency from time to L2 visibility.

Run read-heavy, write-heavy and mixed workloads with uniform popularity,
skew, hot keys and eviction pressure. Measure CPU, RSS, throughput, P95/P99,
L1/L2 hit rates, network overhead and replication lag. Inject conflicting
writes, network partitions, member failures, stale topology during migration,
delayed or missing invalidations, Gateway restarts and scaling with pending
writes. Record lost acknowledgments, lost writes, stale reads, recovery time
and convergence after healing. No performance benefit is established.
