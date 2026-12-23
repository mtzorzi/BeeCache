# Roadmap

The order below is a proposed implementation sequence for approved architecture, not a promise of dates. Each milestone must be independently reviewable.

## M0 — Project foundation

- [ ] Review and approve the foundation documentation.
- [ ] Confirm repository name, license notices, WSL2 tooling and local GitHub authentication.
- [ ] Create and review the initial documentation commit.
- [ ] Establish minimal CI and dependency license policy as the Rust workspace is introduced.

## M1 — First end-to-end vertical slice

- [ ] Learn Cargo, Rust ownership, error handling and tests.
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
- [ ] Support conditional SET options NX and XX.
- [ ] Memory accounting, per-shard budgets, SIEVE, exact per-shard LRU and noeviction.
- [ ] Pipelining; multi-key commands only after cross-shard semantics are specified and tested.
- [ ] Resource-aware startup and connection admission with bounded buffers and queues.

## M3 — Operational V0.1

- [ ] Prometheus metrics, structured logs, health and readiness endpoints.
- [ ] Password authentication and optional native TLS.
- [ ] Parser fuzzing, integration tests and CI gates.
- [ ] Test container execution, Linux cgroups and Kubernetes resource detection.

### Final validation and release

- [ ] Run reproducible comparative benchmarks on controlled Linux hardware under equivalent resource budgets ([ADR-011](docs/adr/011-testing.md)). Include single-worker and multi-worker runs.
- [ ] Perform a dedicated optimization pass on measured bottlenecks. Repeat the same workloads and record before-and-after results alongside correctness checks.
- [ ] Finalize release documentation with the methodology, results and known limitations.
- [ ] Publish V0.1 only after the above acceptance checks, with GPL source and notices.

## Future (not part of V0.1)

- Hybrid memory/SSD storage and optional crash-recoverable durability.
- Replication and high availability.
- More protocol capabilities only when justified by real cache use cases.
- Advanced I/O, memory layout, admission and dynamic tuning only with evidence.
