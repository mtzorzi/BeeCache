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
- [ ] Task 014 — Pipelining and multi-key operations. Specify and test cross-shard semantics and reply ordering before enabling multi-key commands ([ADR-008](docs/adr/008-networking.md)).
- [x] Enforce fixed connection and worker queue limits at [startup](src/main.rs) and bound incoming [RESP2 frames](src/server.rs).
- [ ] Implement resource-aware startup and connection admission. Size workers, memory, connections, buffers and queues from effective resource limits ([ADR-005](docs/adr/005-autotuning.md)).

## M3 — Operational V0.1

- [ ] Prometheus metrics, structured logs, health and readiness endpoints.
- [ ] Password authentication and optional native TLS.
- [ ] Parser fuzzing, integration tests and CI gates.
- [ ] Test container execution, Linux cgroups and Kubernetes resource detection.
- [ ] Implement standalone Kubernetes deployment and the official Helm chart per [ADR-015](docs/adr/015-kubernetes.md).
- [ ] Validate Kubernetes operations and integration with [resource auto-tuning](docs/adr/005-autotuning.md).

### Final validation and release

- [ ] Run reproducible comparative benchmarks on controlled Linux hardware under equivalent resource budgets ([ADR-011](docs/adr/011-testing.md)). Include single-worker and multi-worker runs.
- [ ] Perform a dedicated optimization pass on measured bottlenecks. Repeat the same workloads and record before-and-after results alongside correctness checks.
- [ ] Finalize release documentation with the methodology, results and known limitations.
- [ ] Implement and validate [Release Engineering & OCI Distribution](docs/adr/014-release-engineering.md) for both target platforms.
- [ ] Validate and publish the [OCI Helm chart](docs/adr/015-kubernetes.md) alongside the official [ADR-014 artifacts](docs/adr/014-release-engineering.md) after approval.
- [ ] Publish V0.1 only after the above acceptance checks, with GPL source and notices.

## Future (not part of V0.1)

- Hybrid memory/SSD storage and optional crash-recoverable durability.
- [Adaptive Memory Compression](docs/adr/016-memory-compression.md) for cache values, deferred pending safety and performance evidence.
- [Replication and high availability](#future--distributed-beecache).
- More protocol capabilities only when justified by real cache use cases.
- Advanced I/O, memory layout, admission and dynamic tuning only with evidence.

### Future — Distributed BeeCache

Deferred under [ADR-013](docs/adr/013-availability.md). Each area needs
separate design approval.

- Cluster membership, automatic discovery and gossip protocol.
- Replication, high availability and automatic failover.
- Distributed sharding, dynamic topology and rebalancing.
- Clustered Kubernetes deployment.
