# Roadmap

The order below is a proposed implementation sequence for approved architecture, not a promise of dates. Each milestone must be independently reviewable.

## M0 — Project foundation

- [x] Review and approve the foundation documentation. See the [ADR index](docs/adr/README.md) for accepted and deferred decisions.
- [x] Verify the BeeCache repository, [GPL-3.0-only license](LICENSE) and [Cargo declaration](Cargo.toml), WSL2 tooling and local GitHub authentication.
- [x] Create and review the [initial documentation commit](https://github.com/mtzorzi/BeeCache/commit/1ebea54d18825797bf60e95697f1eaf521dc94f2).
- [x] Establish GitHub Actions CI and dependency license checks.

## M1 — First end-to-end vertical slice

- [x] Apply Cargo, Rust ownership and error handling in the [server](src/main.rs) and [worker engine](src/engine.rs). Exercise these paths with [tests](src/engine/tests.rs).
- [x] Establish a small Rust workspace and a server binary.
- [x] Worker-owned shards, one Tokio current-thread runtime per worker.
- [x] TCP connection handling, bounded inter-worker routing, local fast path.
- [x] Incremental binary-safe RESP2 parser and encoder.
- [x] Task 007 — Serve PING, GET, SET, DEL and EXISTS and test client-visible behavior.
- [x] Task 007.1 — Engineering harness with quality gates, release smoke tests and a PING measurement rehearsal.
- [x] Task 007.2 — Agent skills, local handoffs and architecture checks.
- [x] Task 007.3 — Execution plans, architecture map, golden principles and agent evaluation fixtures.

Keep the [engineering harness](docs/development/HARNESS.md) available throughout development.

## M2 — Cache semantics and capacity

- [x] Task 008 — TTL & Expiration ([ADR-006](docs/adr/006-expiration.md)).
  - Support SET EX/PX, EXPIRE, TTL, PTTL and PERSIST.
  - Use a monotonic clock. Treat expired keys as absent on access, even before memory is reclaimed.
  - Advance a timing wheel per shard and reclaim expired entries in bounded batches.
  - Test deadline boundaries, immediate and simultaneous expirations, removal, overwrite and TTL changes. Stale events must never delete a replacement or an extended key.
- [x] Task 008.01 — [Agentic Security & Quality Gates](docs/plans/008.01-security-gates.md).
- [x] Task 008.02 — [Containerized Development Environment](docs/plans/008.02-dev-container.md).
- [x] Task 008.03 — [Container Supply Chain Security](docs/plans/008.03-container-security.md).
- [x] Task 009 — [Conditional SET](docs/plans/009-conditional-set.md) with NX and XX, including EX/PX.
- [x] Task 010 — [Memory Accounting](docs/plans/010-memory-accounting.md). Track per-shard usage.
- [x] Task 011 — [Memory Budgets and Noeviction](docs/plans/011-memory-budgets.md). Enforce per-shard budgets.
- [x] Task 011.01 — [Local Security Review & Review Availability Policy](docs/plans/011.01-local-security-review.md).
- [x] Task 012 — [SIEVE Eviction](docs/plans/012-sieve-eviction.md). Opt-in per shard, with bounded victim selection.
- [x] Task 013 — [Exact LRU Eviction per shard](docs/plans/013-exact-lru.md).
- [x] Pipelining baseline — Process RESP2 requests sequentially and preserve effects and reply order on each connection ([server tests](src/server/tests.rs)).
- [x] Task 014 — [Pipelining and multi-key operations](docs/plans/014-multi-key.md). Ordered single-owner batches with explicit rejection of mixed shards ([ADR-008](docs/adr/008-networking.md)).
- [x] Enforce bounded connection and worker queue limits at [startup](src/main.rs) and bound incoming [RESP2 frames](src/server.rs).
- [x] Task 015 — [Resource-aware startup and connection admission](docs/plans/015-resource-aware-startup.md). Size workers, memory, connections, buffers and queues from effective resource limits ([ADR-005](docs/adr/005-autotuning.md)).

## M3 — Operational V0.1

- [x] Task 016 — [Observability](docs/plans/016-observability.md). Prometheus metrics, structured JSON logs, health and readiness endpoints.
- [x] Task 017 — [Password authentication and optional native TLS](docs/plans/017-auth-tls.md).
- [x] Task 018 — [Parser fuzzing, integration tests and CI gates](docs/plans/018-parser-fuzz-ci.md).
- [ ] Test container execution, Linux cgroups and Kubernetes resource detection.
- [ ] Implement standalone Kubernetes deployment and the official Helm chart per [ADR-015](docs/adr/015-kubernetes.md).
- [ ] Validate Kubernetes operations and integration with [resource auto-tuning](docs/adr/005-autotuning.md).

### Measured performance work

- [x] [PERF-001](docs/plans/PERF-001-resp2-batching.md) — Bounded RESP2 reply batching.
- [ ] [PERF-002](docs/plans/PERF-002-regression-review.md) — Verify adaptive reply retention, optional limits and pipeline regressions.

### Final validation and release

- [ ] Run reproducible comparative benchmarks on controlled Linux hardware under equivalent resource budgets ([ADR-011](docs/adr/011-testing.md)). Include single-worker and multi-worker runs.
- [ ] Perform a dedicated optimization pass on measured bottlenecks. Repeat the same workloads and record before-and-after results alongside correctness checks.
- [ ] Finalize release documentation with the methodology, results and known limitations.
- [ ] Implement and validate [Release Engineering & OCI Distribution](docs/adr/014-release-engineering.md) for both target platforms.
- [ ] Validate and publish the [OCI Helm chart](docs/adr/015-kubernetes.md) alongside the official [ADR-014 artifacts](docs/adr/014-release-engineering.md) after approval.
- [ ] Publish V0.1 only after the above acceptance checks, with GPL source and notices.

## Architectural direction

These areas imply no dates, release commitments or fixed sequence.
The standalone milestones above remain the priority.

### BeeCache Core

Deliver the standalone server, review the architecture, benchmark, optimize
measured bottlenecks and release V0.1 subject to the existing gates.

## Future (not part of V0.1)

Each direction needs separate review. Extend the protocol only for real
cache use cases. Require evidence for advanced I/O, memory layout, admission
and dynamic tuning.

### Predictable GET latency

Evaluate [Latency-Aware Cache, Circuit Breaker & Slow Log](docs/adr/018-latency-aware-cache.md)
under deferred ADR-018. Test ordered fail-fast GET replies, per-shard
recovery and bounded slow logging. Measure useful hits, application latency
and extra backend load before enabling synthetic misses.

### Storage Evolution

Evaluate [adaptive memory compression](docs/adr/016-memory-compression.md),
[hybrid RAM/SSD and optional crash-recoverable persistence](docs/adr/012-hybrid-storage.md).

### BeeCache Cluster

Explore gossip and automatic discovery, leaderless Active-Active replication,
conflict resolution and anti-entropy for high availability. Evaluate
distributed partitioning, dynamic topology and controlled rebalancing
under [ADR-013](docs/adr/013-availability.md).

### BeeCache Gateway

Explore intelligent routing with a Partition Routing Table, an optional
hot data microcache and configurable write policies unde
[ADR-017](docs/adr/017-gateway.md). Consider future integrations with
Envoy Gateway and NGINX. See [ADR-015](docs/adr/015-kubernetes.md) fo
future Cluster and Gateway deployment options.
